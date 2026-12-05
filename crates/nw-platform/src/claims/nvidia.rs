//! User-wide reservation for one controlled NVIDIA invocation at a time.
#[cfg(test)]
mod cancellation_fixture;
mod preparation;
use super::{contended, namespace, open_lock};
use crate::{
    files::{DirectoryStamp, SourceStamp},
    process::ClosedSession,
    security,
};
#[cfg(test)]
pub(crate) use cancellation_fixture::run_cancellation_fixture_child;
#[cfg(test)]
use cancellation_fixture::{
    exercise_active_cancellation, exercise_decode_lifecycle, exercise_settled_failure,
};
use nw_domain::{
    DomainError, Result, avc_export::NvidiaBinding, preview::nvdec, projects::validate_id,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

const MAX_RECORD_BYTES: u64 = 4096;
const MARKER_REMOVAL_ATTEMPTS: usize = 4;

pub struct NvidiaReservationIdentity {
    pub root_id: String,
    pub job_id: String,
    pub plan_sha256: String,
    pub executable_sha256: [u8; 32],
    pub device: NvidiaBinding,
}

impl NvidiaReservationIdentity {
    pub const PROFILE_ID: &str = "h264-nvenc-cqp18-v1";
}

#[derive(Clone, Copy)]
pub enum NvidiaCapabilityEncoder {
    H264,
    Hevc,
}

impl NvidiaCapabilityEncoder {
    pub fn profile(self) -> &'static str {
        match self {
            Self::H264 => "nvenc-capability-h264-v1",
            Self::Hevc => "nvenc-capability-hevc-v1",
        }
    }
}

pub struct NvidiaDecodeReservationIdentity {
    pub root_id: String,
    pub observation_id: String,
    pub graph_sha256: String,
    pub executable_sha256: [u8; 32],
    pub device: NvidiaBinding,
    pub profile: nvdec::Profile,
}

pub enum NvidiaReservationRequest {
    Encode(NvidiaReservationIdentity),
    DecodePreview(NvidiaDecodeReservationIdentity),
    CapabilityProbe {
        executable_sha256: [u8; 32],
        encoder: NvidiaCapabilityEncoder,
    },
}

enum Scope {
    Encode {
        binding: NvidiaBinding,
        executable_sha256: [u8; 32],
        job_id: String,
        plan_sha256: String,
    },
    DecodePreview {
        binding: NvidiaBinding,
        executable_sha256: [u8; 32],
        observation_id: String,
        graph_sha256: String,
        profile: nvdec::Profile,
    },
    CapabilityProbe {
        executable_sha256: [u8; 32],
        encoder: NvidiaCapabilityEncoder,
    },
}

pub(crate) enum ClosureIdentity {
    Encode {
        job_id: String,
        plan_sha256: String,
    },
    DecodePreview {
        observation_id: String,
        graph_sha256: String,
    },
}

impl NvidiaReservationRequest {
    fn into_record(self) -> Result<(Scope, Vec<u8>)> {
        match self {
            Self::Encode(identity) => {
                validate_id(&identity.root_id)?;
                validate_id(&identity.job_id)?;
                identity.device.validate_for(&identity.device.device)?;
                if identity.plan_sha256.len() != 64
                    || !identity
                        .plan_sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "NVIDIA reservation requires its reviewed plan digest",
                    ));
                }
                if identity.executable_sha256 == [0; 32] {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "NVIDIA reservation requires the reviewed FFmpeg executable digest",
                    ));
                }
                let binding = identity.device;
                let device = binding.device.as_str();
                let record = format!(
                    "NumeraWiz.NvidiaReservation.v1\nmode=encode\nroot={}\njob={}\nplan_sha256={}\nuuid={device}\ndriver={}\nmemory_mib={}\ncomponent_sha256={}\nprofile={}\n",
                    identity.root_id,
                    identity.job_id,
                    identity.plan_sha256,
                    binding.driver,
                    binding.memory_mib,
                    hex::encode(identity.executable_sha256),
                    NvidiaReservationIdentity::PROFILE_ID,
                );
                Ok((
                    Scope::Encode {
                        binding,
                        executable_sha256: identity.executable_sha256,
                        job_id: identity.job_id,
                        plan_sha256: identity.plan_sha256,
                    },
                    record.into_bytes(),
                ))
            }
            Self::DecodePreview(identity) => {
                validate_id(&identity.root_id)?;
                validate_id(&identity.observation_id)?;
                identity.device.validate_for(&identity.device.device)?;
                if !nvdec::valid_sha256(&identity.graph_sha256)
                    || identity.executable_sha256 == [0; 32]
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "NVIDIA preview reservation requires its graph and FFmpeg digests",
                    ));
                }
                let binding = identity.device;
                let device = binding.device.as_str();
                let record = format!(
                    "NumeraWiz.NvidiaReservation.v1\nmode=decode_preview\nroot={}\nobservation={}\ngraph_sha256={}\nuuid={device}\ndriver={}\nmemory_mib={}\ncomponent_sha256={}\nprofile={}\n",
                    identity.root_id,
                    identity.observation_id,
                    identity.graph_sha256,
                    binding.driver,
                    binding.memory_mib,
                    hex::encode(identity.executable_sha256),
                    identity.profile.id(),
                );
                Ok((
                    Scope::DecodePreview {
                        binding,
                        executable_sha256: identity.executable_sha256,
                        observation_id: identity.observation_id,
                        graph_sha256: identity.graph_sha256,
                        profile: identity.profile,
                    },
                    record.into_bytes(),
                ))
            }
            Self::CapabilityProbe {
                executable_sha256,
                encoder,
            } => {
                let record = format!(
                    "NumeraWiz.NvidiaReservation.v1\nmode=capability_probe\ncomponent_sha256={}\nprofile={}\n",
                    hex::encode(executable_sha256),
                    encoder.profile(),
                );
                Ok((
                    Scope::CapabilityProbe {
                        executable_sha256,
                        encoder,
                    },
                    record.into_bytes(),
                ))
            }
        }
    }
}

pub struct NvidiaReservation {
    directory: DirectoryStamp,
    marker: PathBuf,
    stamp: SourceStamp,
    record: Vec<u8>,
    scope: Scope,
    // Keep the user-wide lock until the other retained handles have closed.
    _guard: fs::File,
}

impl NvidiaReservation {
    /// A fixed, private OS-user slot covers separate Numera Wiz data roots.
    /// A surviving marker blocks all new GPU submissions even after a crash.
    pub fn acquire(request: NvidiaReservationRequest, cancel: &CancellationToken) -> Result<Self> {
        Self::acquire_in_directory(request, cancel, &namespace().map_err(unavailable)?)
    }

    fn acquire_in_directory(
        request: NvidiaReservationRequest,
        cancel: &CancellationToken,
        path: &Path,
    ) -> Result<Self> {
        let (scope, record) = request.into_record()?;
        let directory = DirectoryStamp::capture_resolved(path).map_err(unavailable)?;
        let guard =
            open_lock(&directory.path().join("nvidia-device-v1.guard")).map_err(unavailable)?;
        fs2::FileExt::try_lock_exclusive(&guard).map_err(|error| {
            if contended(&error) {
                let mut busy = DomainError::new(
                    "GPU_DEVICE_BUSY",
                    "Another Numera Wiz owner is using the NVIDIA reservation",
                );
                busy.retryable = true;
                busy
            } else {
                unavailable(error)
            }
        })?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "NVIDIA reservation cancelled before preparing a process",
            ));
        }
        directory.revalidate().map_err(unavailable)?;
        let marker = directory.path().join("nvidia-device-v1.active");
        match marker.symlink_metadata() {
            Ok(_) => {
                return Err(uncertain(
                    "A prior NVIDIA reservation still needs closure proof",
                ));
            }
            Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => {}
            Err(problem) => return Err(unavailable(problem)),
        }
        security::write_private(&marker, &record, false).map_err(uncertain)?;
        let stamp = SourceStamp::capture_resolved(&marker).map_err(uncertain)?;
        if security::read_private(&marker, MAX_RECORD_BYTES).map_err(uncertain)? != record {
            return Err(uncertain(
                "NVIDIA reservation record changed during creation",
            ));
        }
        Ok(Self {
            directory,
            marker,
            stamp,
            record,
            scope,
            _guard: guard,
        })
    }

    pub(crate) fn matches_invocation(
        &self,
        input: bool,
        device: Option<&str>,
        component: &[u8; 32],
        profile: &str,
    ) -> bool {
        match (&self.scope, input, device) {
            (
                Scope::Encode {
                    binding,
                    executable_sha256,
                    ..
                },
                true,
                Some(device),
            ) => {
                binding.device.as_str() == device
                    && executable_sha256 == component
                    && profile == NvidiaReservationIdentity::PROFILE_ID
            }
            (
                Scope::DecodePreview {
                    binding,
                    executable_sha256,
                    profile: expected_profile,
                    ..
                },
                true,
                Some(device),
            ) => {
                binding.device.as_str() == device
                    && executable_sha256 == component
                    && profile == expected_profile.id()
            }
            (
                Scope::CapabilityProbe {
                    executable_sha256,
                    encoder,
                },
                false,
                None,
            ) => executable_sha256 == component && encoder.profile() == profile,
            _ => false,
        }
    }

    pub(crate) fn matches_decode_graph(&self, args: &[String]) -> bool {
        match &self.scope {
            Scope::DecodePreview {
                graph_sha256,
                profile,
                ..
            } => profile
                .graph_sha256(args)
                .is_ok_and(|actual| actual == *graph_sha256),
            _ => true,
        }
    }

    pub(crate) fn reviewed_binding(&self) -> Option<&NvidiaBinding> {
        match &self.scope {
            Scope::Encode { binding, .. } | Scope::DecodePreview { binding, .. } => Some(binding),
            Scope::CapabilityProbe { .. } => None,
        }
    }

    /// The caller supplies closure from the same newly admitted seekable session.
    /// Dropping this reservation always preserves its durable active record.
    pub(crate) fn release(self, closed: &ClosedSession) -> Result<Option<ClosureIdentity>> {
        if closed.child_spawned()
            && !(closed.child_reaped()
                && closed.outputs_joined()
                && closed.namespace_cleaned()
                && closed.coordinator_joined())
        {
            return Err(uncertain(
                "The native NVIDIA session has an incomplete closure receipt",
            ));
        }
        Ok(match self.remove_verified_marker()? {
            Scope::Encode {
                job_id,
                plan_sha256,
                ..
            } => Some(ClosureIdentity::Encode {
                job_id,
                plan_sha256,
            }),
            Scope::DecodePreview {
                observation_id,
                graph_sha256,
                ..
            } => Some(ClosureIdentity::DecodePreview {
                observation_id,
                graph_sha256,
            }),
            Scope::CapabilityProbe { .. } => None,
        })
    }

    /// Remove the same reservation after a proven native failure before reader dispatch.
    pub(crate) fn discard_failed_start(self, closed: &ClosedSession) -> Result<()> {
        if !closed.failed_before_output_dispatch() {
            return Err(uncertain("The native NVIDIA start failure did not settle"));
        }
        self.remove_verified_marker()?;
        Ok(())
    }

    fn remove_verified_marker(self) -> Result<Scope> {
        self.remove_marker_with(crate::generation_restoration::remove_windows)
    }

    fn remove_marker_with(
        self,
        mut remove: impl FnMut(&Path, &nw_domain::records::NativeObjectIdentity, &str) -> Result<()>,
    ) -> Result<Scope> {
        let digest = hex::encode(Sha256::digest(&self.record));
        for attempt in 1..=MARKER_REMOVAL_ATTEMPTS {
            self.recheck_marker()?;
            let object = self.stamp.object_identity().map_err(uncertain)?;
            self.directory.revalidate().map_err(uncertain)?;
            match remove(&self.marker, &object, &digest) {
                Ok(()) => break,
                Err(cause) if attempt == MARKER_REMOVAL_ATTEMPTS => return Err(uncertain(cause)),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
            }
        }
        // Windows can defer deletion until this retained marker handle closes.
        drop(self.stamp);
        self.directory.revalidate().map_err(uncertain)?;
        match self.marker.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(self.scope),
            Err(error) => Err(uncertain(error)),
            Ok(_) => Err(uncertain(
                "NVIDIA reservation marker remains after verified deletion",
            )),
        }
    }

    fn recheck_marker(&self) -> Result<()> {
        self.directory.revalidate().map_err(uncertain)?;
        self.stamp.revalidate().map_err(uncertain)?;
        if security::read_private(&self.marker, MAX_RECORD_BYTES).map_err(uncertain)? != self.record
        {
            return Err(uncertain(
                "NVIDIA reservation record changed before removal",
            ));
        }
        self.stamp.revalidate().map_err(uncertain)
    }
}

fn unavailable(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("GPU_RESERVATION_UNAVAILABLE", error.to_string())
}

fn uncertain(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("GPU_RESERVATION_UNCERTAIN", error.to_string())
}

#[cfg(test)]
pub(crate) fn reservation_cases(device: &str) {
    use nw_domain::avc_export::NvidiaDeviceId;

    let temp = tempfile::tempdir().unwrap();
    let path = security::private_directory(&temp.path().join("reservation")).unwrap();
    let token = CancellationToken::new();
    let component = [19; 32];
    let identity = |root_id: &str| {
        NvidiaReservationRequest::Encode(NvidiaReservationIdentity {
            root_id: root_id.to_owned(),
            job_id: "ef08fec3-6eb5-43ef-9a9c-68461fbfb112".into(),
            plan_sha256: "e".repeat(64),
            executable_sha256: component,
            device: NvidiaBinding {
                device: NvidiaDeviceId::parse(device).unwrap(),
                driver: "570.00".into(),
                memory_mib: 12282,
            },
        })
    };
    let probe = || NvidiaReservationRequest::CapabilityProbe {
        executable_sha256: component,
        encoder: NvidiaCapabilityEncoder::H264,
    };
    let root_a = "8c93827e-beae-48dd-9b99-0517cccf311a";
    let root_b = "f490104d-a324-43ac-b9dd-e99cf924aa5b";
    let decode_args = ["-hwaccel", "cuda", "-vf", "hwdownload"].map(str::to_owned);
    let decode = |profile: nvdec::Profile| {
        NvidiaReservationRequest::DecodePreview(NvidiaDecodeReservationIdentity {
            root_id: root_b.into(),
            observation_id: "6d40f197-f5d1-4c79-8a4c-9b905e36e4d7".into(),
            graph_sha256: profile.graph_sha256(&decode_args).unwrap(),
            profile,
            executable_sha256: component,
            device: NvidiaBinding {
                device: NvidiaDeviceId::parse(device).unwrap(),
                driver: "570.00".into(),
                memory_mib: 12282,
            },
        })
    };
    let cancelled = token.child_token();
    cancelled.cancel();
    assert_eq!(
        NvidiaReservation::acquire_in_directory(identity(root_a), &cancelled, &path)
            .err()
            .unwrap()
            .code,
        "CANCELLED"
    );
    let claim = NvidiaReservation::acquire_in_directory(identity(root_a), &token, &path).unwrap();
    let profile = NvidiaReservationIdentity::PROFILE_ID;
    assert!(claim.matches_invocation(true, Some(device), &component, profile));
    assert!(!claim.matches_invocation(true, Some(device), &[18; 32], profile));
    assert!(!claim.matches_invocation(true, Some(device), &component, "h264-nvenc-cqp19-v1"));
    assert!(!claim.matches_invocation(false, Some(device), &component, profile));
    assert!(!claim.matches_invocation(true, None, &component, profile));
    assert_eq!(
        NvidiaReservation::acquire_in_directory(probe(), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_DEVICE_BUSY"
    );
    assert_eq!(
        NvidiaReservation::acquire_in_directory(
            decode(nvdec::Profile::H264Matroska),
            &token,
            &path
        )
        .err()
        .unwrap()
        .code,
        "GPU_DEVICE_BUSY"
    );
    let busy = NvidiaReservation::acquire_in_directory(identity(root_b), &token, &path)
        .err()
        .unwrap();
    assert_eq!(busy.code, "GPU_DEVICE_BUSY");
    assert!(busy.retryable);
    let record = fs::read(&claim.marker).unwrap();
    let text = std::str::from_utf8(&record).unwrap();
    assert!(text.contains(&format!("component_sha256={}\n", hex::encode(component))));
    assert!(text.contains(&format!(
        "profile={}\n",
        NvidiaReservationIdentity::PROFILE_ID
    )));
    let marker = claim.marker.clone();
    drop(claim);
    assert_eq!(
        NvidiaReservation::acquire_in_directory(identity(root_b), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );
    assert_eq!(
        NvidiaReservation::acquire_in_directory(probe(), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );
    assert_eq!(fs::read(marker).unwrap(), record);
    let path = security::private_directory(&temp.path().join("changed-marker")).unwrap();
    let changed = NvidiaReservation::acquire_in_directory(identity(root_a), &token, &path).unwrap();
    let marker = changed.marker.clone();
    let replacement = b"changed reservation fixture";
    fs::write(&marker, replacement).unwrap();
    let refused = changed
        .remove_verified_marker()
        .err()
        .expect("Refuse a changed marker");
    assert_eq!(refused.code, "GPU_RESERVATION_UNCERTAIN");
    assert_eq!(fs::read(&marker).unwrap().as_slice(), &replacement[..]);
    assert_eq!(
        NvidiaReservation::acquire_in_directory(identity(root_b), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_RESERVATION_UNCERTAIN"
    );
    let path = security::private_directory(&temp.path().join("probe")).unwrap();
    let claim = NvidiaReservation::acquire_in_directory(probe(), &token, &path).unwrap();
    let profile = NvidiaCapabilityEncoder::H264.profile();
    assert!(claim.matches_invocation(false, None, &component, profile));
    assert!(!claim.matches_invocation(true, Some(device), &component, profile));
    assert!(!claim.matches_invocation(false, None, &[18; 32], profile));
    assert!(!claim.matches_invocation(
        false,
        None,
        &component,
        NvidiaCapabilityEncoder::Hevc.profile()
    ));
    assert_eq!(
        NvidiaReservation::acquire_in_directory(identity(root_b), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_DEVICE_BUSY"
    );
    let path = security::private_directory(&temp.path().join("decode-preview")).unwrap();
    let h264 = nvdec::Profile::H264Matroska;
    let hevc = nvdec::Profile::HevcMainMatroska;
    let decode_claim =
        NvidiaReservation::acquire_in_directory(decode(h264), &token, &path).unwrap();
    assert!(decode_claim.matches_invocation(true, Some(device), &component, nvdec::PROFILE_ID));
    assert!(!decode_claim.matches_invocation(
        true,
        Some(device),
        &component,
        NvidiaReservationIdentity::PROFILE_ID
    ));
    assert!(decode_claim.matches_decode_graph(&decode_args));
    assert!(!decode_claim.matches_decode_graph(&decode_args[..1]));
    assert_eq!(
        NvidiaReservation::acquire_in_directory(identity(root_a), &token, &path)
            .err()
            .unwrap()
            .code,
        "GPU_DEVICE_BUSY"
    );
    drop(decode_claim);
    assert!(path.join("nvidia-device-v1.active").exists());
    let path = security::private_directory(&temp.path().join("hevc-decode-preview")).unwrap();
    let hevc_claim = NvidiaReservation::acquire_in_directory(decode(hevc), &token, &path).unwrap();
    assert!(hevc_claim.matches_invocation(true, Some(device), &component, hevc.id()));
    assert!(!hevc_claim.matches_invocation(true, Some(device), &component, h264.id()));
    assert!(hevc_claim.matches_decode_graph(&decode_args));
    assert_ne!(
        hevc.graph_sha256(&decode_args).unwrap(),
        h264.graph_sha256(&decode_args).unwrap()
    );
    assert!(
        std::str::from_utf8(&hevc_claim.record)
            .unwrap()
            .contains(&format!("profile={}\n", hevc.id()))
    );
    drop(hevc_claim);
    exercise_rejected_invocation(&temp, device, || identity(root_b), &token);
    crate::process::MediaProcessSession::reservation_query_cleanup_cases(
        temp.path(),
        |path| NvidiaReservation::acquire_in_directory(identity(root_b), &token, path),
        &token,
    );
    exercise_marker_retry(&temp, identity(root_b), &token);
    exercise_native_closure(&temp, identity(root_b), &token);
    exercise_active_cancellation(&temp, identity(root_b), &token);
    exercise_settled_failure(&temp, || identity(root_b), identity(root_a), &token);
    exercise_decode_lifecycle(&temp, decode(h264), &token);
    preparation::exercise_abandoned_acquisition(&temp, probe, &token);
}

#[cfg(test)]
fn exercise_marker_retry(
    temporary: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let path = security::private_directory(&temporary.path().join("marker-retry")).unwrap();
    let reservation = NvidiaReservation::acquire_in_directory(request, cancel, &path).unwrap();
    let marker = reservation.marker.clone();
    let mut blocking = Some(
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&marker)
            .unwrap(),
    );
    let mut attempts = 0;
    reservation
        .remove_marker_with(|path, identity, digest| {
            attempts += 1;
            let result = crate::generation_restoration::remove_windows(path, identity, digest);
            if let Some(reader) = blocking.take() {
                assert!(result.is_err());
                drop(reader);
            }
            result
        })
        .unwrap();
    assert_eq!(attempts, 2);
    assert!(!marker.exists());
}

#[cfg(test)]
fn exercise_rejected_invocation(
    temporary: &tempfile::TempDir,
    device: &str,
    reservation: impl Fn() -> NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use crate::process::{
        ComputeEnvironment, MediaProcessSession, SeekableInvocationSpec, SessionCharge,
        SessionPolicy, StdoutMode,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct FixtureCharge(Arc<AtomicBool>);
    impl SessionCharge for FixtureCharge {
        fn mark_uncertain(&mut self) {
            panic!("Rejected invocation has no unresolved native child");
        }

        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(!closed.child_spawned());
            assert!(closed.namespace_cleaned());
            self.0.store(true, Ordering::Release);
        }
    }

    let path = security::private_directory(&temporary.path().join("rejected-invocation")).unwrap();
    let source = fs::canonicalize(&path).unwrap().join("fixture.bin");
    fs::write(&source, b"no child should read this fixture").unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for (component, profile) in [
        ([18; 32], NvidiaReservationIdentity::PROFILE_ID),
        ([19; 32], "h264-nvenc-cqp19-v1"),
    ] {
        let input = crate::files::PinnedMediaSource::capture_resolved(&source).unwrap();
        let marker = NvidiaReservation::acquire_in_directory(reservation(), cancel, &path).unwrap();
        let released = Arc::new(AtomicBool::new(false));
        let result = runtime.block_on(MediaProcessSession::run_reserved_nvidia(
            Some(input),
            SeekableInvocationSpec {
                program: path.join("must-not-launch.exe"),
                args: Vec::new(),
                executable_sha256: component,
                profile_id: profile.into(),
                compute: Some(ComputeEnvironment::nvidia(device).unwrap()),
            },
            StdoutMode::Capture { limit: 4096 },
            SessionPolicy::byte_fixture(),
            marker,
            Box::new(FixtureCharge(released.clone())),
            cancel.clone(),
        ));
        assert_eq!(result.err().unwrap().code, "INVOCATION_DENIED");
        assert!(released.load(Ordering::Acquire));
        assert!(!path.join("nvidia-device-v1.active").exists());
    }
}

#[cfg(test)]
fn exercise_native_closure(
    temporary: &tempfile::TempDir,
    competing: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use crate::process::{
        MediaProcessSession, SeekableInvocationSpec, SessionCharge, SessionPolicy, StdoutMode,
    };

    struct FixtureCharge;
    impl SessionCharge for FixtureCharge {
        fn mark_uncertain(&mut self) {}
        fn release(self: Box<Self>, _: &ClosedSession) {}
    }

    let path = security::private_directory(&temporary.path().join("native-closure")).unwrap();
    let binary = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let identity = crate::files::identity(&binary, cancel).unwrap();
    let mut executable_sha256 = [0; 32];
    hex::decode_to_slice(identity.sha256, &mut executable_sha256).unwrap();
    let encoder = NvidiaCapabilityEncoder::H264;
    let usage = NvidiaReservationRequest::CapabilityProbe {
        executable_sha256,
        encoder,
    };
    let reservation = NvidiaReservation::acquire_in_directory(usage, cancel, &path).unwrap();
    let invocation = SeekableInvocationSpec {
        program: binary,
        args: vec!["--list".into()],
        executable_sha256,
        profile_id: encoder.profile().into(),
        compute: None,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let output = runtime
        .block_on(MediaProcessSession::run_reserved_nvidia(
            None,
            invocation,
            StdoutMode::Capture { limit: 64 * 1024 },
            SessionPolicy::byte_fixture(),
            reservation,
            Box::new(FixtureCharge),
            cancel.clone(),
        ))
        .unwrap();
    assert!(output.closure.is_none());
    let output = output.output.unwrap();
    assert_eq!(output.exit_code, Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("test"));
    assert!(!path.join("nvidia-device-v1.active").exists());
    assert!(NvidiaReservation::acquire_in_directory(competing, cancel, &path).is_ok());
}
