//! Bind small renderer metadata to the exact private GUI launch.
use super::{error, launch_text};
use crate::{
    files::{DirectoryStamp, io_error, open_regular_read},
    security::write_private,
};
use nw_domain::Result;
use std::{io::Read, path::Path};

const REQUEST: &str = "native-renderer-readback-request";
const RESPONSE: &str = "native-renderer-readback-response.txt";
const OWNER_SPAWN: &str = "native-owner-spawn-response.txt";
const RECORD_LIMIT: u64 = 1024;

/// Metadata for one verified root viewport readback.
pub struct NativeFrameReadback {
    pub width: u32,
    pub height: u32,
    pub rgba_sha256: String,
    pub observed_ms: u64,
}

/// Optional one-shot renderer observation in the exact protected launch root.
pub struct NativeFrameProbe {
    root: DirectoryStamp,
    nonce: String,
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

fn decimal(value: &str) -> Option<u32> {
    value
        .parse::<u32>()
        .ok()
        .filter(|number| number.to_string() == value)
}

fn denied() -> nw_domain::DomainError {
    error(
        "INVALID_RESPONSE",
        "Private renderer readback identity or bounds differ",
    )
}

fn read(root: &DirectoryStamp, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    root.revalidate()?;
    let path = root.path().join(name);
    if !path.try_exists().map_err(io_error)? {
        return Ok(None);
    }
    let mut data = Vec::new();
    open_regular_read(&path)?
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(io_error)?;
    root.revalidate()?;
    if data.is_empty() || data.len() as u64 > limit {
        return Err(denied());
    }
    Ok(Some(data))
}

pub(super) fn prepare(root: &DirectoryStamp) -> Result<String> {
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    root.revalidate()?;
    write_private(&root.path().join(REQUEST), nonce.as_bytes(), false)?;
    root.revalidate()?;
    Ok(nonce)
}

impl NativeFrameProbe {
    pub fn open(root: &Path) -> Result<Option<Self>> {
        let Some(nonce) = std::env::var_os(launch_text::FRAME_ENV) else {
            return Ok(None);
        };
        let nonce = nonce
            .into_string()
            .map_err(|_| denied())
            .and_then(|nonce| lower_hex(&nonce, 32).then_some(nonce).ok_or_else(denied))?;
        let root = DirectoryStamp::capture_resolved(root)?;
        if read(&root, REQUEST, 32)?.as_deref() != Some(nonce.as_bytes()) {
            return Err(denied());
        }
        Ok(Some(Self { root, nonce }))
    }

    pub fn valid_dimensions(width: u32, height: u32) -> bool {
        (320..=4096).contains(&width)
            && (240..=4096).contains(&height)
            && width * height <= 8_388_608
    }

    pub fn record_owner_spawn(&self, owner_pid: u32) -> Result<()> {
        let desktop_pid = std::process::id();
        if owner_pid == 0
            || owner_pid == desktop_pid
            || read(&self.root, REQUEST, 32)?.as_deref() != Some(self.nonce.as_bytes())
        {
            return Err(denied());
        }
        let record = format!("1\n{}\n{desktop_pid}\n{owner_pid}\n", self.nonce);
        write_private(
            &self.root.path().join(OWNER_SPAWN),
            record.as_bytes(),
            false,
        )?;
        self.root.revalidate()
    }

    pub fn record(&self, width: u32, height: u32, rgba_sha256: [u8; 32]) -> Result<()> {
        if !Self::valid_dimensions(width, height)
            || rgba_sha256 == [0; 32]
            || read(&self.root, REQUEST, 32)?.as_deref() != Some(self.nonce.as_bytes())
        {
            return Err(denied());
        }
        let record = format!(
            "1\n{}\n{}\n{width}\n{height}\n{}\n",
            self.nonce,
            std::process::id(),
            hex::encode(rgba_sha256),
        );
        self.root.revalidate()?;
        write_private(&self.root.path().join(RESPONSE), record.as_bytes(), false)?;
        self.root.revalidate()
    }
}

pub(super) fn observed_owner_spawn(
    root: &DirectoryStamp,
    nonce: &str,
    desktop_pid: u32,
) -> Result<Option<u32>> {
    let Some(bytes) = read(root, OWNER_SPAWN, RECORD_LIMIT)? else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| denied())?;
    let mut rows = text.split_terminator('\n');
    if !text.ends_with('\n')
        || rows.next() != Some("1")
        || rows.next() != Some(nonce)
        || desktop_pid == 0
        || rows.next().and_then(decimal) != Some(desktop_pid)
    {
        return Err(denied());
    }
    let owner_pid = rows.next().and_then(decimal).ok_or_else(denied)?;
    if owner_pid == 0 || owner_pid == desktop_pid || rows.next().is_some() {
        return Err(denied());
    }
    Ok(Some(owner_pid))
}

pub(super) fn observe(
    root: &DirectoryStamp,
    nonce: &str,
    process_id: u32,
) -> Result<Option<NativeFrameReadback>> {
    let Some(bytes) = read(root, RESPONSE, RECORD_LIMIT)? else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| denied())?;
    let rows = text
        .strip_suffix('\n')
        .ok_or_else(denied)?
        .split('\n')
        .collect::<Vec<_>>();
    let ["1", actual_nonce, actual_pid, width, height, digest] = rows.as_slice() else {
        return Err(denied());
    };
    let width = decimal(width).ok_or_else(denied)?;
    let height = decimal(height).ok_or_else(denied)?;
    if *actual_nonce != nonce
        || process_id == 0
        || decimal(actual_pid) != Some(process_id)
        || !NativeFrameProbe::valid_dimensions(width, height)
        || !lower_hex(digest, 64)
    {
        return Err(denied());
    }
    Ok(Some(NativeFrameReadback {
        width,
        height,
        rgba_sha256: (*digest).to_owned(),
        observed_ms: 0,
    }))
}

#[cfg(test)]
pub(in crate::process::media_session) fn readback_cases() {
    super::readiness::owner_identity_cases();
    let temporary = tempfile::tempdir().expect("Create qualification test root");
    let path = crate::security::private_directory(&temporary.path().join("readback"))
        .expect("Protect qualification test root");
    let root = DirectoryStamp::capture_resolved(&path).expect("Hold qualification test root");
    let nonce = prepare(&root).expect("Prepare a private renderer readback");
    let process_id = std::process::id();
    assert!(observe(&root, &nonce, process_id).unwrap().is_none());
    let probe = NativeFrameProbe {
        root: DirectoryStamp::capture_resolved(&path).expect("Hold application qualification root"),
        nonce: nonce.clone(),
    };
    assert_eq!(
        observed_owner_spawn(&root, &nonce, process_id).unwrap(),
        None
    );
    assert!(probe.record_owner_spawn(0).is_err());
    assert!(probe.record_owner_spawn(process_id).is_err());
    let owner_pid = if process_id == 1 { 2 } else { 1 };
    probe.record_owner_spawn(owner_pid).unwrap();
    assert!(probe.record_owner_spawn(owner_pid).is_err());
    assert!(observed_owner_spawn(&root, &"0".repeat(32), process_id).is_err());
    assert!(observed_owner_spawn(&root, &nonce, owner_pid).is_err());
    assert_eq!(
        observed_owner_spawn(&root, &nonce, process_id).unwrap(),
        Some(owner_pid)
    );
    let malformed = format!("1\n{nonce}\n{process_id}\n{owner_pid}\n0\n");
    write_private(&path.join(OWNER_SPAWN), malformed.as_bytes(), true).unwrap();
    assert!(observed_owner_spawn(&root, &nonce, process_id).is_err());
    assert!(probe.record(640, 480, [0; 32]).is_err());
    assert!(probe.record(4096, 4096, [3; 32]).is_err());
    probe
        .record(640, 480, [3; 32])
        .expect("Publish the private renderer metadata");
    assert!(probe.record(640, 480, [4; 32]).is_err());
    assert!(observe(&root, &"0".repeat(32), process_id).is_err());
    assert!(observe(&root, &nonce, process_id ^ 1).is_err());
    let observed = observe(&root, &nonce, process_id)
        .expect("Read original launcher-bound renderer metadata")
        .expect("Published renderer metadata");
    assert_eq!(observed.width, 640);
    assert_eq!(observed.height, 480);
    assert_eq!(observed.rgba_sha256, "03".repeat(32));
}
