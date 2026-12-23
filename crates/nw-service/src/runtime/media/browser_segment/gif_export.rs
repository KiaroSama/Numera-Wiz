use super::*;
use nw_domain::{
    gif_export::{
        COMMAND, Export, Input, MAX_INLINE_BYTES, MAX_INTERMEDIATE_BYTES, MIME_TYPE, Receipt,
    },
    media::capture_mixed_picture_window,
    projects::ProjectId,
};

impl Service {
    pub(in crate::runtime) fn export_timeline_gif(
        &self,
        context: &Context,
        request: &Request,
        input: Input,
        cancel: CancellationToken,
    ) -> Result<Export> {
        let project_id = ProjectId::parse(
            request
                .project
                .as_ref()
                .ok_or_else(|| {
                    DomainError::new("VALIDATION_ERROR", "GIF export requires a project context")
                })?
                .id
                .clone(),
        )?;
        let window = input.window()?;
        let capture_current = || {
            let read = self.read_project(context, project_id.as_str(), ObjectAction::Read)?;
            capture_mixed_picture_window(&read, &input.sequence_id, input.revision, window)
        };
        let capture = capture_current()?;
        let timed = input.resolve(&capture.settings)?;
        let asset_count = captured_source_count(&capture);
        if asset_count > PROGRAM_ORIGINALS {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "GIF export exceeds the captured original source limit",
            ));
        }
        let (originals, workspace) =
            self.prepare_captured_originals(context, &capture, asset_count, &cancel)?;
        self.store.require_media_space(
            workspace.path(),
            PROGRAM_STAGE_BYTES * asset_count as u64 + MAX_INTERMEDIATE_BYTES + 16 * 1024,
        )?;
        let engine = self.engine()?;
        let started = Instant::now();
        let exported = tokio::runtime::Handle::current().block_on(async {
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
                .export_mixed_gif(
                    &capture,
                    &input,
                    &originals.bindings,
                    &assets,
                    staged,
                    MixedProcessLimits {
                        workspace: &workspace,
                        max_bytes: MAX_INLINE_BYTES as u64,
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
                "GIF export cancelled before delivery",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "GIF export grant changed during processing",
            ));
        }
        let capture_sha256 = capture_fingerprint(&capture)?;
        if capture_fingerprint(&capture_current()?)? != capture_sha256 {
            return Err(DomainError::new(
                "STALE_REVISION",
                "The captured GIF picture changed before delivery",
            ));
        }
        originals.revalidate(self, context)?;
        let identity =
            serde_json::to_vec(&(&capture_sha256, &originals.bindings, &exported.graph_sha256))
                .map_err(|_| {
                    DomainError::new(
                        "SERIALIZATION_FAILED",
                        "GIF capture identity is unavailable",
                    )
                })?;
        let encoded_sha256 = nw_domain::projects::hash(&exported.bytes);
        let receipt = Receipt {
            project_id,
            input,
            width: timed.width,
            height: timed.height,
            frame_count: timed.frames,
            delay_centiseconds: timed.delay_centiseconds,
            component_sha256: engine.ffmpeg.sha256.clone(),
            graph_sha256: nw_domain::projects::hash(&identity),
            edited_source_sha256: exported.edited_source_sha256,
            palette_sha256: exported.palette_sha256,
            encoded_sha256,
            encoded_byte_count: exported.bytes.len(),
            mime_type: MIME_TYPE.into(),
        };
        Ok(Export {
            receipt,
            gif_base64: STANDARD.encode(exported.bytes),
        })
    }
}
