//! Inspect and authorize exact project-local source timecode interpretation.
use super::*;
use nw_domain::projects::source_timecode::{self as model, Input, Report, UpdateInput};

struct CapturedPicture {
    asset: Asset,
    asset_key: String,
    record_hash: String,
    probe_sha256: String,
    stream_index: u32,
}

impl Service {
    pub(in crate::runtime) fn project_source_timecode(
        &self,
        context: &Context,
        request: &Request,
        selection: Input,
    ) -> Result<Report> {
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Project timecode query requires a project context"))?;
        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|policy| !policy.allows_command(model::COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The source timecode grant changed",
            ));
        }
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        if read.header().revision != selection.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "The source timecode project revision changed",
            ));
        }
        let entity = read.entity(&selection.clip_id)?;
        entity.semantics()?;
        let occurrence: Clip = entity.payload("clip")?;
        let source = read.entity(&occurrence.source_id)?;
        let CapturedPicture {
            asset,
            probe_sha256,
            stream_index,
            ..
        } = self.authorized_timecode_picture(context, &source)?;
        let interpretation = model::read_interpretation(&source)?;
        let declared_stream_rate = model::declared_stream_rate(&asset, stream_index).ok();
        if interpretation
            .as_ref()
            .is_some_and(|saved| Some(saved.rate) != declared_stream_rate)
        {
            return Err(source_changed());
        }
        Ok(Report {
            project_id: read.header().id.clone(),
            selection,
            source_binding_id: source.id,
            asset_id: EntityId::parse(&asset.id)?,
            source_sha256: asset.identity.sha256.clone(),
            probe_sha256,
            stream_index,
            original: model::original(&asset, stream_index),
            declared_stream_rate,
            interpretation,
        })
    }

    pub(super) fn authorize_timecode_update(
        &self,
        context: &Context,
        read: &ProjectReadSnapshot,
        input: &UpdateInput,
    ) -> Result<(String, String)> {
        let source = read.entity(&input.source_binding_id)?;
        let CapturedPicture {
            asset,
            asset_key,
            record_hash,
            stream_index,
            ..
        } = self.authorized_timecode_picture(context, &source)?;
        if input.asset_id.as_str() != asset.id {
            return Err(source_changed());
        }
        if let model::Change::Set { rate, .. } = &input.change
            && model::declared_stream_rate(&asset, stream_index).ok() != Some(*rate)
        {
            return Err(DomainError::new(
                "SOURCE_TIMECODE_RATE_MISMATCH",
                "Use the captured picture stream's declared timecode rate",
            ));
        }
        Ok((asset_key, record_hash))
    }

    fn authorized_timecode_picture(
        &self,
        context: &Context,
        source: &EntityEnvelope,
    ) -> Result<CapturedPicture> {
        source.semantics()?;
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Video,
            ..
        } = source.payload("source_binding")?
        else {
            return Err(domain::invalid(
                "Select an original registered picture source",
            ));
        };
        let asset_key = named("asset", &asset_id)?;
        let (asset, record_hash) = self
            .store
            .registered_asset_record(&asset_key)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        let SourceBinding::Registered {
            probe_sha256: current_probe,
            media_kind: TrackKind::Video,
            ..
        } = registered_binding(&asset, stream_index)?
        else {
            return Err(source_changed());
        };
        if asset.id != asset_id
            || asset.identity.sha256 != content_sha256
            || current_probe != probe_sha256
            || self.path(context, registered, false)? != registered
        {
            return Err(source_changed());
        }
        Ok(CapturedPicture {
            asset,
            asset_key,
            record_hash,
            probe_sha256,
            stream_index,
        })
    }
}

fn source_changed() -> DomainError {
    DomainError::new(
        "SOURCE_CHANGED",
        "The registered media differs from the committed source binding",
    )
}
