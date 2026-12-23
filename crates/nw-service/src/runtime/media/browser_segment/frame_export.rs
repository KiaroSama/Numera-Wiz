//! Authorized one-frame capture through the shared original-media project compositor.
use super::*;
use nw_domain::{
    media::{capture_still_with_cadence, video_layers},
    preview::{
        Delivery, DisplayProfile, Encoding, FRAME_EXPORT_COMMAND, Fit, FrameOrigin, FrameSelection,
        FrameTiming, InlineObservation, MAX_INLINE_PNG_BYTES, ObservationMetadata, ObserveTarget,
        PNG_MIME_TYPE, SourcePolicy, TimelineFrameInput, TimelineObservation,
    },
    projects::ProjectId,
};

impl Service {
    pub(in crate::runtime) fn export_timeline_frame(
        &self,
        context: &Context,
        request: &Request,
        input: TimelineFrameInput,
        cancel: CancellationToken,
    ) -> Result<InlineObservation> {
        let project = &request
            .project
            .as_ref()
            .ok_or_else(|| {
                DomainError::new(
                    "VALIDATION_ERROR",
                    "Frame export requires a project context",
                )
            })?
            .id;
        let capture_frame = || {
            let read = self.read_project(context, project, ObjectAction::Read)?;
            capture_still_with_cadence(&read, &input.sequence_id, input.revision, input.at)
        };
        let capture = capture_frame()?;
        let asset_count = captured_source_count(&capture.picture);
        if asset_count > PROGRAM_ORIGINALS {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Still export exceeds the captured original source limit",
            ));
        }
        let (originals, workspace) =
            self.prepare_captured_originals(context, &capture.picture, asset_count, &cancel)?;
        let engine = self.engine()?;
        let started = Instant::now();
        let still = tokio::runtime::Handle::current().block_on(async {
            let (assets, staged) = stage_program_originals(
                engine,
                &originals,
                &workspace,
                started,
                PROGRAM_DEADLINE,
                &cancel,
            )
            .await?;
            engine
                .export_mixed_picture_png(
                    &capture.picture,
                    capture.output_frame,
                    &originals.bindings,
                    &assets,
                    staged,
                    MixedProcessLimits {
                        workspace: &workspace,
                        max_bytes: MAX_INLINE_PNG_BYTES as u64,
                        deadline: program_time_left(started, PROGRAM_DEADLINE)?,
                        cancel: cancel.clone(),
                    },
                )
                .await
        })?;
        let _publication = lock_media_mutation(&self.mutation, &cancel, || {
            program_time_left(started, PROGRAM_DEADLINE).map(|_| ())
        })?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Frame export cancelled before delivery",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(FRAME_EXPORT_COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Frame export grant changed during rendering",
            ));
        }
        if value(&capture_frame()?)? != value(&capture)? {
            return Err(DomainError::new(
                "STALE_REVISION",
                "The captured frame changed before delivery",
            ));
        }
        originals.revalidate(self, context)?;
        let graph = serde_json::to_vec(&(&capture, &originals.bindings, &still.graph_sha256))
            .map_err(|_| {
                DomainError::new(
                    "SERIALIZATION_FAILED",
                    "Frame export graph identity is unavailable",
                )
            })?;
        let layers = video_layers(&capture.frame, input.at)?;
        let (origin, source_sha256, mapped_source_pts) =
            match (layers.base, FrameOrigin::solid_source_over(layers)) {
                (_, Some(origin)) => (origin, None, None),
                (Some(clip), None) => match &clip.source {
                    OccurrenceSource::SolidColor { .. } => (
                        FrameOrigin::SolidColor {
                            clip_id: clip.id.clone(),
                        },
                        None,
                        None,
                    ),
                    OccurrenceSource::Registered {
                        asset_id,
                        stream_index,
                        content_sha256,
                        ..
                    } => {
                        let source = originals
                            .bindings
                            .iter()
                            .find(|source| {
                                source.asset_id == *asset_id && source.stream_index == *stream_index
                            })
                            .ok_or_else(|| {
                                DomainError::new(
                                    "FRAME_UNAVAILABLE",
                                    "The retained frame has no source binding",
                                )
                            })?;
                        (
                            FrameOrigin::Registered {
                                clip_id: clip.id.clone(),
                                asset_id: asset_id.clone(),
                                source_sha256: content_sha256.clone(),
                                stream_index: *stream_index,
                            },
                            Some(content_sha256.clone()),
                            Some(source.asset_origin.checked_add(clip.source_range.start)?),
                        )
                    }
                },
                (None, None) => (FrameOrigin::Gap {}, None, None),
            };
        let duration = capture
            .frame
            .range
            .end
            .checked_sub(capture.frame.range.start)?;
        let metadata = ObservationMetadata {
            observation_id: Uuid::new_v4().to_string(),
            target: ObserveTarget::TimelineFrame {
                project_id: ProjectId::parse(project.clone())?,
                sequence_id: input.sequence_id,
                revision: input.revision,
                at: input.at,
            },
            actual_frame_index: None,
            timing: Some(FrameTiming {
                time_base: duration,
                pts: Some(input.at),
                duration: Some(duration),
            }),
            source_sha256,
            timeline: Some(TimelineObservation {
                interval: capture.frame.range,
                origin,
                original_source_pts: None,
                mapped_source_pts,
            }),
            component_sha256: engine.ffmpeg.sha256.clone(),
            graph_sha256: nw_domain::projects::hash(&graph),
            frame_selection: FrameSelection::ExactSequenceGrid,
            source_policy: SourcePolicy::OriginalRequired,
            display_profile: DisplayProfile::TimelineExportRgba8,
            fit: Fit::Contain,
            encoding: Encoding::Png {},
            delivery: Delivery::Inline,
            width: capture.frame.settings.width as usize,
            height: capture.frame.settings.height as usize,
            mime_type: PNG_MIME_TYPE.into(),
            encoded_byte_count: still.bytes.len(),
            encoded_sha256: nw_domain::projects::hash(&still.bytes),
        };
        Ok(InlineObservation {
            metadata,
            png_base64: STANDARD.encode(still.bytes),
        })
    }
}
