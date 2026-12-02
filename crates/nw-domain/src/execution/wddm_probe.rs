//! Private worker framing for owner-preflight Windows local video-memory observations.
use crate::{DomainError, Result, avc_export::NvidiaDeviceId};
use serde::{Deserialize, Serialize};

pub const WORKER_MODE: &str = "--wddm-local-memory-child-v1";
pub const OUTPUT_LIMIT: usize = 4096;
const VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeIdentity {
    pub creation_filetime: u64,
    pub gpu_uuid: NvidiaDeviceId,
    pub nonce: String,
}

impl ProbeIdentity {
    pub fn new(creation_filetime: u64, gpu_uuid: NvidiaDeviceId, nonce: String) -> Result<Self> {
        let identity = Self {
            creation_filetime,
            gpu_uuid,
            nonce,
        };
        identity.validate()?;
        Ok(identity)
    }

    fn validate(&self) -> Result<()> {
        if self.creation_filetime == 0
            || !nonzero_hex(&self.nonce, 32)
            || NvidiaDeviceId::parse(self.gpu_uuid.as_str()).is_err()
        {
            return Err(invalid_frame());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStage {
    InheritedProcess,
    CudaLibrary,
    CudaSymbol,
    CudaInitialization,
    CudaDeviceCount,
    CudaDeviceIdentity,
    CudaLuid,
    AdapterOpen,
    AdapterTopology,
    LocalUsage,
    AdapterClose,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeObservation {
    Measured {
        // CUDA's eight LUID bytes in their original order, encoded as lowercase hex.
        adapter_luid: String,
        current_usage_bytes: u64,
    },
    Failed {
        stage: ProbeStage,
        native_status: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeReply {
    pub schema_version: u8,
    pub identity: ProbeIdentity,
    pub observation: ProbeObservation,
}

fn nonzero_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

fn invalid_frame() -> DomainError {
    DomainError::new(
        "INVALID_WDDM_OBSERVATION",
        "The private WDDM worker frame is invalid or differs from the retained observation",
    )
}

fn encode(reply: &ProbeReply) -> Result<Vec<u8>> {
    reply.identity.validate()?;
    let valid = match &reply.observation {
        ProbeObservation::Measured { adapter_luid, .. } => nonzero_hex(adapter_luid, 16),
        ProbeObservation::Failed { native_status, .. } => *native_status != Some(0),
    };
    if reply.schema_version != VERSION || !valid {
        return Err(invalid_frame());
    }
    let mut bytes = serde_json::to_vec(reply).map_err(|_| invalid_frame())?;
    bytes.push(b'\n');
    if bytes.len() > OUTPUT_LIMIT {
        return Err(invalid_frame());
    }
    Ok(bytes)
}

pub fn encode_reply(identity: ProbeIdentity, observation: ProbeObservation) -> Result<Vec<u8>> {
    encode(&ProbeReply {
        schema_version: VERSION,
        identity,
        observation,
    })
}

pub fn decode_reply(bytes: &[u8], expected: &ProbeIdentity) -> Result<ProbeReply> {
    if bytes.len() > OUTPUT_LIMIT {
        return Err(invalid_frame());
    }
    let body = bytes.strip_suffix(b"\n").ok_or_else(invalid_frame)?;
    let reply: ProbeReply = serde_json::from_slice(body).map_err(|_| invalid_frame())?;
    if reply.identity != *expected || encode(&reply)? != bytes {
        return Err(invalid_frame());
    }
    Ok(reply)
}

#[cfg(test)]
pub(super) fn framing_cases() {
    let gpu = NvidiaDeviceId::parse("GPU-8932f937-d72c-4106-c12f-20bd9faed9f6").unwrap();
    let identity = ProbeIdentity::new(133_000_000_000_000_000, gpu, "3".repeat(32)).unwrap();
    let observation = ProbeObservation::Measured {
        adapter_luid: "0123456789abcdef".into(),
        current_usage_bytes: 0,
    };
    let frame = encode_reply(identity.clone(), observation.clone()).unwrap();
    assert_eq!(
        decode_reply(&frame, &identity).unwrap().observation,
        observation
    );
    let failed = ProbeObservation::Failed {
        stage: ProbeStage::LocalUsage,
        native_status: Some(0xc0000022),
    };
    let failure_frame = encode_reply(identity.clone(), failed.clone()).unwrap();
    assert_eq!(
        decode_reply(&failure_frame, &identity).unwrap().observation,
        failed
    );
    let mut stale = identity.clone();
    stale.creation_filetime += 1;
    assert!(decode_reply(&frame, &stale).is_err());
    let mut trailing = frame.clone();
    trailing.extend_from_slice(&frame);
    for invalid in [
        frame[..frame.len() - 1].to_vec(),
        trailing,
        vec![b' '; OUTPUT_LIMIT + 1],
        String::from_utf8(frame.clone())
            .unwrap()
            .replace("schema_version", "extra")
            .into_bytes(),
        String::from_utf8(frame)
            .unwrap()
            .replace("0123456789abcdef", "0123456789ABCDEF")
            .into_bytes(),
    ] {
        assert!(decode_reply(&invalid, &identity).is_err());
    }
}
