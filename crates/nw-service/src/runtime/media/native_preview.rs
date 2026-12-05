//! Owner-scoped playback state. Demand must arrive before starting the producer.
use super::{mixed::MixedInputs, *};
use nw_domain::{
    execution::process_lifetime_uncertain,
    media::{MixedCapture, OccurrenceSource, capture_mixed},
    preview::native_wire::{
        ClockUpdate, Descriptor, Format, LIVE_STREAM_TIMEOUT, OpenRequest, Opened,
    },
    projects::EntityId,
};
use nw_engine::{
    MixedProcessLimits, NativePreviewControl, NativePreviewOutput, NativePreviewPacket,
    NativePreviewPipe, NativePreviewProfile,
};
use std::{collections::BTreeSet, future::Future, sync::Weak};
use tokio::sync::{Notify, OwnedSemaphorePermit, mpsc, watch};

#[cfg(test)]
mod setup_tests;

const MAX_ORIGINALS: usize = 4;
const MAX_STAGE_BYTES: u64 = 128 * 1024 * 1024;
const DEMAND_LIMIT: Duration = Duration::from_secs(5);
const STAGING_LIMIT: Duration = Duration::from_secs(16);
const RENDER_LIMIT: Duration = Duration::from_secs(126);
const SETTLEMENT_ALLOWANCE: Duration = Duration::from_secs(5);
const LIVE_LIMIT: Duration = DEMAND_LIMIT
    .saturating_add(STAGING_LIMIT)
    .saturating_add(RENDER_LIMIT)
    .saturating_add(SETTLEMENT_ALLOWANCE);

#[derive(Clone, Copy)]
pub enum NativePreviewTrack {
    Picture,
    Sound,
}

impl NativePreviewTrack {
    fn index(self) -> usize {
        match self {
            Self::Picture => 0,
            Self::Sound => 1,
        }
    }
}

pub(in crate::runtime) struct Session {
    control: NativePreviewControl,
    opened: Opened,
    deadline: Instant,
    inputs: Arc<MixedInputs>,
    receivers: Mutex<[Option<mpsc::Receiver<NativePreviewPacket>>; 2]>,
    demand: Notify,
    result: watch::Sender<Option<Result<()>>>,
}

impl Session {
    fn check(&self) -> Result<()> {
        check_live_deadline(self.deadline, &self.control.cancellation())
    }
}

fn preview_ended() -> DomainError {
    DomainError::new("CANCELLED", "Native preview generation ended")
}

fn check_live_deadline(deadline: Instant, cancel: &CancellationToken) -> Result<()> {
    if Instant::now() >= deadline || cancel.is_cancelled() {
        return Err(preview_ended());
    }
    Ok(())
}

async fn settle_live_preview(
    deadline: Instant,
    cancel: &CancellationToken,
    work: impl Future<Output = Result<()>>,
) -> Result<()> {
    let mut work = std::pin::pin!(work);
    tokio::select! {
        biased;
        () = tokio::time::sleep_until(deadline.into()) => {
            cancel.cancel();
            // Wait for the media process and parser to release their resources.
            match work.await {
                Err(error) if process_lifetime_uncertain(&error) => Err(error),
                _ => Err(preview_ended()),
            }
        }
        result = &mut work => result,
    }
}

async fn finish_live_preview(
    owner: &Weak<Service>,
    result: &watch::Sender<Option<Result<()>>>,
    settled: Result<()>,
    owners: (OwnedSemaphorePermit, Pending),
) {
    if settled.as_ref().is_err_and(process_lifetime_uncertain)
        && let Some(owner) = owner.upgrade()
    {
        owner.quarantine_execution_async().await;
    }
    result.send_replace(Some(settled));
    drop(owners);
}

pub struct NativePreviewTransfer {
    service: Arc<Service>,
    context: Context,
    session: Arc<Session>,
    descriptor: Descriptor,
    receiver: mpsc::Receiver<NativePreviewPacket>,
    finished: bool,
}

impl NativePreviewTransfer {
    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    pub async fn next_packet(&mut self) -> Result<Option<NativePreviewPacket>> {
        self.session.check()?;
        let cancel = self.session.control.cancellation();
        let packet = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::new("CANCELLED", "Native preview was closed")),
            packet = self.receiver.recv() => packet,
        };
        self.service
            .check_native_preview_on_worker(&self.context, &self.session)
            .await?;
        if packet.is_none() {
            let mut report = self.session.result.subscribe();
            loop {
                if let Some(result) = report.borrow_and_update().clone() {
                    result?;
                    self.finished = true;
                    break;
                }
                report.changed().await.map_err(|_| {
                    DomainError::new("WORKER_FAILED", "Native preview settlement was lost")
                })?;
            }
        }
        Ok(packet)
    }
}

impl Drop for NativePreviewTransfer {
    fn drop(&mut self) {
        if !self.finished {
            self.session.control.cancellation().cancel();
        }
    }
}

impl Service {
    fn native_preview_owner(&self, context: &Context) -> Result<()> {
        if context.profile.is_some() || context.principal != self.owner().principal {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Native playback requires the local owner",
            ));
        }
        Ok(())
    }

    fn check_native_preview(&self, context: &Context, session: &Session) -> Result<()> {
        self.check_native_preview_authority(
            context,
            &session.opened.picture,
            &session.inputs,
            &session.control.cancellation(),
            session.deadline,
        )
    }

    fn check_native_preview_authority(
        &self,
        context: &Context,
        picture: &Descriptor,
        inputs: &MixedInputs,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<()> {
        let within_deadline = || check_live_deadline(deadline, cancel);
        within_deadline()?;
        self.native_preview_owner(context)?;
        let _gate = lock_media_mutation(&self.mutation, cancel, within_deadline)?;
        within_deadline()?;
        let project =
            self.read_project(context, picture.project_id.as_str(), ObjectAction::Read)?;
        if project.header().revision != picture.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project changed during native preview",
            ));
        }
        drop(project);
        inputs.revalidate(self, context)?;
        within_deadline()
    }

    async fn check_native_preview_on_worker(
        self: &Arc<Self>,
        context: &Context,
        session: &Arc<Session>,
    ) -> Result<()> {
        let service = self.clone();
        let context = context.clone();
        let session = session.clone();
        tokio::task::spawn_blocking(move || service.check_native_preview(&context, &session))
            .await
            .map_err(|_| {
                DomainError::new("WORKER_FAILED", "Native preview authority check failed")
            })?
    }

    pub async fn open_native_preview(
        self: &Arc<Self>,
        context: Context,
        input: OpenRequest,
        listener: CancellationToken,
    ) -> Result<Opened> {
        self.native_preview_owner(&context)?;
        let slot = self
            .native_preview_slot
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new(
                    "OWNER_BUSY",
                    "Finish the active native preview before opening another",
                )
            })?;
        let engine = self.engine()?.clone();
        let width = input.width;
        let height = input.height;
        let audio = input.audio;
        let generation = self
            .native_preview_generation
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_add(1)
            })
            .map_err(|_| {
                DomainError::new("RESOURCE_LIMIT", "Native preview generation exhausted")
            })?
            + 1;
        let service = self.clone();
        let source_cancel = listener.child_token();
        let _cancel_preparation = source_cancel.clone().drop_guard();
        let (capture, inputs, workspace, NativeSetup { profile, opened }, slot) =
            tokio::task::spawn_blocking(move || {
                let (capture, inputs, workspace) =
                    service.capture_native_program(&context, &input, &source_cancel)?;
                #[cfg(test)]
                service.preflight_started();
                let setup = native_setup(&capture, generation, width, height, audio)?;
                service.check_native_preview_authority(
                    &context,
                    &setup.opened.picture,
                    &inputs,
                    &source_cancel,
                    Instant::now() + LIVE_STREAM_TIMEOUT,
                )?;
                // A dropped caller cannot release capacity while setup still owns resources.
                Ok::<_, DomainError>((capture, inputs, workspace, setup, slot))
            })
            .await
            .map_err(|_| {
                DomainError::new("WORKER_FAILED", "Native preview preparation failed")
            })??;
        let (mut pipe, sink) = NativePreviewPipe::start(profile, &listener)?;
        let [video, audio] = pipe.take_receivers();
        let session = Arc::new(Session {
            control: pipe.control(),
            opened: opened.clone(),
            deadline: Instant::now() + LIVE_LIMIT,
            inputs: Arc::new(inputs),
            receivers: Mutex::new([Some(video), profile.audio.then_some(audio)]),
            demand: Notify::new(),
            result: watch::channel(None).0,
        });
        *self.native_preview.lock().map_err(|_| lock_error())? = Some(session.clone());
        let cancel = session.control.cancellation();
        self.pending.fetch_add(1, Ordering::AcqRel);
        let pending = Pending(self.pending.clone());
        let owner = Arc::downgrade(self);
        let launch_gate = self.execution_admission.clone();
        let quarantined = self.execution_quarantined.clone();
        tokio::spawn(async move {
            let owners = (slot, pending);
            let mut demanded = false;
            let settled = settle_live_preview(session.deadline, &cancel, async {
                let mut sink = Some(sink);
                let outcome = async {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(DomainError::new("CANCELLED", "Native preview closed before demand")),
                        result = tokio::time::timeout(DEMAND_LIMIT, session.demand.notified()) => {
                            result.map_err(|_| DomainError::new("PREVIEW_STALLED", "Native preview streams were not attached"))?;
                        }
                    }
                    demanded = true;
                    nw_platform::process::with_owner_launch_admission(
                        launch_gate,
                        quarantined,
                        async {
                            let staged =
                                stage_native_program(&engine, &session.inputs, &workspace, &cancel).await?;
                            let assets = session
                                .inputs
                                .originals
                                .values()
                                .map(|held| &held.asset)
                                .collect::<Vec<_>>();
                            engine
                                .stream_native_program(
                                    &capture,
                                    &session.inputs.bindings,
                                    &assets,
                                    staged,
                                    NativePreviewOutput {
                                        profile,
                                        sink: sink.take().expect("Claimed native stdout sink"),
                                        limits: MixedProcessLimits {
                                            workspace: &workspace,
                                            max_bytes: nw_platform::process::MAX_VERIFIED_STREAM_BYTES,
                                            deadline: RENDER_LIMIT,
                                            cancel: cancel.clone(),
                                        },
                                    },
                                )
                                .await
                        },
                    )
                    .await
                }
                .await;
                drop(sink);
                let parsed = pipe.settled().await.map(|_| ());
                outcome.and(parsed)
            })
            .await;
            finish_live_preview(&owner, &session.result, settled, owners).await;
            if !demanded
                && let Some(owner) = owner.upgrade()
                && let Ok(mut active) = owner.native_preview.lock()
                && active
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &session))
            {
                let _ = active.take();
            }
        });
        Ok(opened)
    }

    fn capture_native_program(
        &self,
        context: &Context,
        input: &OpenRequest,
        cancel: &CancellationToken,
    ) -> Result<(MixedCapture, MixedInputs, files::DirectoryStamp)> {
        let project = self.read_project(context, input.project_id.as_str(), ObjectAction::Read)?;
        let capture = capture_mixed(&project, &input.sequence_id, input.revision, input.range)?;
        drop(project);
        let clips = || capture.tracks.iter().flat_map(|track| &track.clips);
        let assets = clips()
            .filter_map(|clip| match &clip.source {
                OccurrenceSource::Registered { asset_id, .. } => Some(asset_id.as_str()),
                OccurrenceSource::SolidColor { .. } => None,
            })
            .collect::<BTreeSet<_>>();
        if assets.len() > MAX_ORIGINALS
            || capture.range.end.checked_sub(capture.range.start)?
                > nw_domain::time::Rational::new(120, 1)?
            || capture.settings.width > 3840
            || capture.settings.height > 2160
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Native preview exceeds its source, raster or duration bounds",
            ));
        }
        let path = nw_platform::security::private_directory(
            &self.root.join("runtime").join("native-program"),
        )?;
        self.store
            .require_media_space(&path, MAX_STAGE_BYTES * assets.len() as u64)?;
        let workspace = files::DirectoryStamp::capture_resolved(&path)?;
        let originals = self.bind_mixed_inputs(context, clips(), cancel)?;
        Ok((capture, originals, workspace))
    }

    fn native_preview_session(&self, context: &Context, id: &str) -> Result<Arc<Session>> {
        self.native_preview_owner(context)?;
        self.native_preview
            .lock()
            .map_err(|_| lock_error())?
            .as_ref()
            .filter(|session| session.opened.picture.session_id.as_str() == id)
            .cloned()
            .ok_or_else(DomainError::object_not_found)
    }

    pub fn claim_native_preview(
        self: &Arc<Self>,
        context: Context,
        id: &str,
        track: NativePreviewTrack,
    ) -> Result<NativePreviewTransfer> {
        let session = self.native_preview_session(&context, id)?;
        self.check_native_preview(&context, &session)?;
        let descriptor = match track {
            NativePreviewTrack::Picture => session.opened.picture.clone(),
            NativePreviewTrack::Sound => session
                .opened
                .sound
                .clone()
                .ok_or_else(DomainError::object_not_found)?,
        };
        let receiver = {
            let mut slots = session.receivers.lock().map_err(|_| lock_error())?;
            let receiver = slots[track.index()].take().ok_or_else(|| {
                DomainError::new(
                    "OBJECT_CONFLICT",
                    "Native preview stream has already been claimed",
                )
            })?;
            if slots.iter().all(Option::is_none) {
                session.demand.notify_one();
            }
            receiver
        };
        Ok(NativePreviewTransfer {
            service: self.clone(),
            context,
            session,
            descriptor,
            receiver,
            finished: false,
        })
    }

    pub fn update_native_preview_clock(
        &self,
        context: &Context,
        id: &str,
        update: ClockUpdate,
    ) -> Result<()> {
        let session = self.native_preview_session(context, id)?;
        self.check_native_preview(context, &session)?;
        session.control.advance(update.generation, update.at)
    }

    pub fn close_native_preview(&self, context: &Context, id: &str) -> Result<()> {
        self.native_preview_owner(context)?;
        let session = {
            let mut active = self.native_preview.lock().map_err(|_| lock_error())?;
            if active
                .as_ref()
                .is_none_or(|session| session.opened.picture.session_id.as_str() != id)
            {
                return Err(DomainError::object_not_found());
            }
            active.take().expect("The exact active session was checked")
        };
        session.control.cancellation().cancel();
        Ok(())
    }
}

struct NativeSetup {
    profile: NativePreviewProfile,
    opened: Opened,
}

fn native_setup(
    capture: &MixedCapture,
    generation: u64,
    width: u32,
    height: u32,
    audio: bool,
) -> Result<NativeSetup> {
    let profile = NativePreviewProfile {
        generation,
        range: capture.range,
        frame_rate: capture.settings.frame_rate,
        width,
        height,
        audio,
    };
    let picture = Descriptor {
        version: 1,
        session_id: EntityId::parse(Uuid::new_v4().to_string())?,
        generation: profile.generation,
        project_id: capture.project_id.clone(),
        sequence_id: capture.sequence_id.clone(),
        revision: capture.project_revision,
        range: profile.range,
        format: Format::Rgba8 {
            width,
            height,
            frame_rate: profile.frame_rate,
        },
    };
    picture.validate()?;
    let sound = audio.then(|| Descriptor {
        format: Format::StereoF32Le {},
        ..picture.clone()
    });
    if let Some(sound) = &sound {
        sound.validate()?;
    }
    Ok(NativeSetup {
        profile,
        opened: Opened { picture, sound },
    })
}

async fn stage_native_program(
    engine: &nw_engine::Engine,
    inputs: &MixedInputs,
    workspace: &files::DirectoryStamp,
    cancel: &CancellationToken,
) -> Result<Vec<nw_engine::StagedMixedInput>> {
    let start = Instant::now();
    let mut staged = Vec::with_capacity(inputs.originals.len());
    for held in inputs.originals.values() {
        let deadline = STAGING_LIMIT
            .checked_sub(start.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| {
                DomainError::new(
                    "PROCESS_TIMEOUT",
                    "Native preview staging exceeded its bound",
                )
            })?;
        let stamp = files::SourceStamp::capture_open_resolved(
            Path::new(&held.asset.identity.path),
            held.stamp.try_clone_file()?,
        )?;
        let streams = inputs
            .bindings
            .iter()
            .filter(|binding| binding.asset_id == held.asset.id)
            .cloned()
            .collect::<Vec<_>>();
        staged.push(
            engine
                .stage_mixed_original(
                    &held.asset,
                    stamp,
                    &streams,
                    MixedProcessLimits {
                        workspace,
                        max_bytes: MAX_STAGE_BYTES,
                        deadline,
                        cancel: cancel.clone(),
                    },
                )
                .await?,
        );
    }
    Ok(staged)
}

#[cfg(test)]
pub(in crate::runtime) async fn exercise_live_preview_deadline() {
    let attach = Duration::from_millis(4_900);
    let stage = Duration::from_millis(15_900);
    let render = Duration::from_millis(5_800 + 119_750);
    assert!(attach < DEMAND_LIMIT && stage < STAGING_LIMIT && render < RENDER_LIMIT);
    assert!(attach + stage + render < LIVE_LIMIT);
    assert!(DEMAND_LIMIT + STAGING_LIMIT + RENDER_LIMIT < LIVE_LIMIT);
    assert!(LIVE_LIMIT < LIVE_STREAM_TIMEOUT);

    let cancel = CancellationToken::new();
    let mut settled = false;
    let result = settle_live_preview(Instant::now(), &cancel, async {
        cancel.cancelled().await;
        settled = true;
        Ok(())
    })
    .await;
    assert_eq!(result.unwrap_err().code, "CANCELLED");
    assert!(settled);
    setup_tests::uncertain_settlement_holds_the_preview_slot().await;
    exercise_quarantined_native_preview_launch().await;
}

#[cfg(test)]
async fn exercise_quarantined_native_preview_launch() {
    use nw_domain::commands::ProjectRef;

    async fn mutate(
        service: &Arc<Service>,
        owner: &Context,
        scope: &str,
        mut request: Request,
    ) -> Value {
        request.replay_scope = Some(scope.into());
        request.idempotency_key = Some(Uuid::new_v4().to_string());
        let response = service.dispatch(owner.clone(), request).await;
        assert!(response.ok, "{response:?}");
        response.result.unwrap()
    }

    let (_root, service, _, _, _) = crate::runtime::tests::preflight_fixture().await;
    let owner = service.owner();
    let scope = service
        .store
        .issue_scope(&owner.principal, service.clock.now().unwrap())
        .unwrap();
    let created = mutate(
        &service,
        &owner,
        &scope,
        Request::query(
            "projects.create",
            json!({"name":"Native preview launch fence"}),
        ),
    )
    .await;
    let project = created["project_id"].as_str().unwrap();
    let revision = |value: &Value| ProjectRef {
        id: project.into(),
        expected_revision: Some(value["revision"].as_str().unwrap().into()),
    };
    let mut sequence = Request::query(
        "sequences.create",
        json!({
            "name":"Solid preview",
            "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Picture"}]
        }),
    );
    sequence.project = Some(revision(&created));
    let sequence = mutate(&service, &owner, &scope, sequence).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let range = json!({"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}});
    let mut clip = Request::query(
        "clips.place",
        json!({
            "sequence_id":sequence_id,
            "track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"1","den":"1"}},
            "source_range":range,
            "sequence_start":{"num":"0","den":"1"},
            "collision":"reject"
        }),
    );
    clip.project = Some(revision(&sequence));
    let placed = mutate(&service, &owner, &scope, clip).await;
    let input = serde_json::from_value(json!({
        "project_id":project,"sequence_id":sequence_id,"revision":placed["revision"],
        "range":range,"width":64,"height":48,"audio":false
    }))
    .unwrap();
    setup_tests::exercise_dropped_open(&service, &owner, &input).await;
    let mut review = Request::query(
        "timeline.render",
        json!({
            "sequence_id":sequence_id,"revision":placed["revision"],"range":range,
            "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le",
                "audio":"silence","destination":{"kind":"download"}}
        }),
    );
    review.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    review
        .validate()
        .expect("Timeline review must use project read context");
    let review_id = review.request_id.clone();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (resume, waiting) = std::sync::mpsc::channel();
    let preflight = Mutex::new(Some((entered, waiting)));
    *service.preflight_hook.lock().unwrap() = Some(Arc::new(move || {
        let (entered, waiting) = preflight.lock().unwrap().take().unwrap();
        entered.send(()).unwrap();
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    }));
    let review_worker = service.clone();
    let reviewer = owner.clone();
    let mut review = tokio::spawn(async move { review_worker.dispatch(reviewer, review).await });
    tokio::select! {
        observed = tokio::time::timeout(Duration::from_secs(5), ready) => {
            observed.expect("Timeline review reached compiler observation").unwrap();
        }
        completed = &mut review => panic!("Timeline review completed before compiler observation: {completed:?}"),
    }
    *service.preflight_hook.lock().unwrap() = None;

    let budget = service.engine().unwrap().media_process_capacity();
    let opened = service
        .open_native_preview(owner.clone(), input, CancellationToken::new())
        .await
        .unwrap();
    let id = opened.picture.session_id.as_str();
    let session = service.native_preview_session(&owner, id).unwrap();
    let mut report = session.result.subscribe();
    service.quarantine_execution_async().await;
    resume.send(()).unwrap();
    let mut transfer = service
        .claim_native_preview(owner.clone(), id, NativePreviewTrack::Picture)
        .unwrap();
    let refusal = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(result) = report.borrow_and_update().clone() {
                break result.unwrap_err();
            }
            report.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let expected = nw_platform::process::owner_process_quarantined();
    assert_eq!(refusal.code, expected.code);
    assert_eq!(refusal.message, expected.message);
    let reviewed = tokio::time::timeout(Duration::from_secs(5), review)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reviewed.request_id, review_id);
    assert!(!reviewed.ok && reviewed.result.is_none() && reviewed.receipt_id.is_none());
    let error = reviewed.error.unwrap();
    assert_eq!(error.code, expected.code);
    assert_eq!(error.message, expected.message);
    assert!(matches!(
        transfer.receiver.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.pending.load(Ordering::Acquire) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(service.native_preview_slot.available_permits(), 1);
    assert_eq!(service.engine().unwrap().media_process_capacity(), budget);
    assert!(service.heavy.is_closed());
    service.close_native_preview(&owner, id).unwrap();
}
