//! Qualification-only sidecar for one supervised FFmpeg control invocation.
use super::{
    ExecutablePin, MediaProcessSession, Preparation, SeekableInvocationSpec, StandardInput,
};
use crate::process::{
    SessionCharge, SessionOutput, SessionPolicy, SessionResult, StdoutMode,
    media_session::{OwnedChild, error, owned_child::OutputReader},
    wddm_probe::{OUTPUT_LIMIT, ProbeIdentity, ProbeObservation, ProbeVersion, decode_reply},
};
use nw_domain::{Result, avc_export::NvidiaDeviceId};
use std::{
    fs::File,
    path::PathBuf,
    process::ExitStatus,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, sync::oneshot, task::JoinHandle};
use tokio_util::sync::CancellationToken;

const WORKER_DEADLINE: Duration = Duration::from_secs(3);

pub struct WddmPreflightTarget {
    pub harness_sha256: [u8; 32],
    pub gpu: NvidiaDeviceId,
    pub active_progress: Arc<AtomicBool>,
    pub peer_closed: Arc<AtomicBool>,
}

pub enum WddmCapture {
    Observed(ProbeObservation),
    Unavailable(&'static str),
}

pub(in crate::process::media_session) type Request =
    (WddmPreflightTarget, oneshot::Sender<WddmCapture>);

impl MediaProcessSession {
    /// Observe one already-owned, positively active FFmpeg control invocation.
    /// This has no application scheduler ticket or effect on GPU admission.
    pub async fn run_wddm_preflight(
        input: File,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
        target: WddmPreflightTarget,
    ) -> (SessionResult<SessionOutput>, WddmCapture) {
        let (sender, mut receiver) = oneshot::channel();
        let session = Self::spawn_prepared(
            Preparation {
                file: Some(StandardInput::File(input)),
                invocation,
                stdout,
                inherit_base_environment: true,
                #[cfg(test)]
                fixture: super::NativeFixture::default(),
                wddm: Some((target, sender)),
            },
            policy,
            charge,
            cancel,
        )
        .await;
        let result = match session {
            Ok(session) => session.finish().await,
            Err(failure) => Err(failure),
        };
        let capture = if result.is_ok() {
            receiver
                .try_recv()
                .unwrap_or(WddmCapture::Unavailable("worker_not_observed"))
        } else {
            WddmCapture::Unavailable("source_did_not_complete")
        };
        (result, capture)
    }
}

pub(in crate::process::media_session) struct Observer {
    program: PathBuf,
    pin: ExecutablePin,
    target: WddmPreflightTarget,
    reply: Option<oneshot::Sender<WddmCapture>>,
    child: OwnedChild,
    started: Option<Instant>,
    read: Option<JoinHandle<Result<ProbeObservation>>>,
    observation: Option<ProbeObservation>,
    exit: Option<ExitStatus>,
    failure: Option<&'static str>,
}

impl Observer {
    pub(in crate::process::media_session) fn prepare(
        request: Request,
        invocation: &SeekableInvocationSpec,
    ) -> Option<Self> {
        let (target, reply) = request;
        let pinned = (|| {
            if invocation.compute.is_some()
                || invocation.profile_id != "owner-direct-nvenc-overlap-v1"
                || invocation
                    .program
                    .file_name()
                    .and_then(|name| name.to_str())
                    != Some("ffmpeg.exe")
            {
                return Err(error(
                    "WDDM_PROBE_UNAVAILABLE",
                    "Unexpected qualification control invocation",
                ));
            }
            let program = std::env::current_exe().map_err(crate::files::io_error)?;
            if program.file_name().and_then(|name| name.to_str()) != Some("numera-qualify.exe") {
                return Err(error(
                    "WDDM_PROBE_UNAVAILABLE",
                    "Unexpected qualification worker image",
                ));
            }
            let pin = ExecutablePin::capture(&program)?;
            pin.require_sha256(&target.harness_sha256)?;
            Ok((program, pin))
        })();
        let Ok((program, pin)) = pinned else {
            let _ = reply.send(WddmCapture::Unavailable("worker_image_not_verified"));
            return None;
        };
        Some(Self {
            program,
            pin,
            target,
            reply: Some(reply),
            child: OwnedChild::new(),
            started: None,
            read: None,
            observation: None,
            exit: None,
            failure: None,
        })
    }

    pub(in crate::process::media_session) fn settled(&self) -> bool {
        self.reply.is_none()
    }

    pub(in crate::process::media_session) async fn tick(
        &mut self,
        source: Option<&OwnedChild>,
        cancelled: bool,
        check_cancelled: &(dyn Fn() -> Result<()> + Sync),
    ) {
        if self.settled() {
            return;
        }
        let peer_closed = self.target.peer_closed.load(Ordering::Acquire);
        if cancelled {
            self.failure.get_or_insert("source_cancelled");
        } else if source.is_none() {
            self.failure.get_or_insert(if peer_closed {
                "source_no_longer_live"
            } else {
                "peer_closure_not_proved"
            });
        }
        let active = self.target.active_progress.load(Ordering::Acquire);
        if self.started.is_none() && self.failure.is_none() {
            let Some(source) = source.filter(|_| peer_closed && active) else {
                return;
            };
            self.started = Some(Instant::now());
            match self.child.launch_wddm_probe(
                source,
                &self.program,
                &self.pin,
                self.target.gpu.clone(),
                check_cancelled,
            ) {
                Ok((identity, stdout, stderr)) => {
                    self.read = Some(tokio::spawn(read_reply(identity, stdout, stderr)));
                }
                Err(_) => self.failure = Some("worker_launch_failed"),
            }
        }
        if self.started.is_some() && !active {
            self.failure.get_or_insert("source_progress_ended");
        }
        if self
            .started
            .is_some_and(|started| started.elapsed() >= WORKER_DEADLINE)
        {
            self.failure.get_or_insert("worker_deadline_expired");
        }
        let stop = self.failure.is_some();
        if stop && let Some(read) = &self.read {
            read.abort();
        }
        let pipes = self.child.pump_outputs(stop);
        match self.child.observe(stop) {
            Ok(exit) => self.exit = exit,
            Err(_) => {
                self.failure
                    .get_or_insert("worker_native_observation_failed");
            }
        }
        if pipes.is_err() {
            self.failure.get_or_insert("worker_native_output_failed");
        }
        if self.read.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(read) = self.read.take()
        {
            match read.await {
                Ok(Ok(observation)) => self.observation = Some(observation),
                _ => {
                    self.failure.get_or_insert("worker_reply_invalid");
                }
            }
        }
        if self.child.settled()
            && self.child.outputs_settled()
            && self.read.is_none()
            && let Some(reply) = self.reply.take()
        {
            let capture = match (self.failure, self.exit, self.observation.take()) {
                (None, Some(exit), Some(observation)) if exit.success() => {
                    WddmCapture::Observed(observation)
                }
                (failure, _, _) => {
                    WddmCapture::Unavailable(failure.unwrap_or("worker_exit_unverified"))
                }
            };
            let _ = reply.send(capture);
        }
    }
}

async fn read_reply(
    identity: ProbeIdentity,
    stdout: OutputReader,
    mut stderr: OutputReader,
) -> Result<ProbeObservation> {
    let mut bounded = stdout.take((OUTPUT_LIMIT + 1) as u64);
    let mut bytes = Vec::with_capacity(OUTPUT_LIMIT + 1);
    let mut unexpected = [0];
    let (_, stderr_bytes) = tokio::try_join!(
        bounded.read_to_end(&mut bytes),
        stderr.read(&mut unexpected)
    )
    .map_err(crate::files::io_error)?;
    if stderr_bytes != 0 || bytes.len() > OUTPUT_LIMIT {
        return Err(error("WDDM_PROBE_UNAVAILABLE", "Unexpected worker output"));
    }
    Ok(decode_reply(&bytes, &identity, ProbeVersion::Budget)?.observation)
}
