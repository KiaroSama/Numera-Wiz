//! Repeat the exact admitted source scan before a revision-fenced scene edit.
use super::*;
use nw_domain::{
    media::registered_source_clock,
    projects::source_clock::{Axis, RegisteredClock},
    scene_analysis::{ApplyInput, PlaceSubclip},
};

impl Service {
    pub(super) fn prepare_scene_subclip(
        &self,
        context: &Context,
        reference: &commands::ProjectRef,
        revision: Revision,
        input: &PlaceSubclip,
        cancel: &CancellationToken,
    ) -> Result<HeldSource> {
        let read = self.read_project(context, &reference.id, ObjectAction::Edit)?;
        if read.header().revision != revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Scene subclip target revision changed",
            ));
        }
        let source = read.entity(&input.subclip_id)?;
        source.semantics()?;
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Video,
            scene_range: Some(range),
            source_clock,
            ..
        } = source.payload("source_binding")?
        else {
            return Err(domain::invalid("Choose a retained scene subclip"));
        };
        drop(read);
        let (binding, held) =
            self.registered_project_source(context, &asset_id, stream_index, cancel)?;
        require_same_source(binding, &content_sha256, &probe_sha256)?;
        if let Some(clock) = source_clock {
            verify_source_clock(&held.asset, stream_index, clock)?;
            clock.relative_window(range)?;
        } else if let Some(bounds) =
            nw_domain::media::declared_relative_stream_window(&held.asset, stream_index)?
            && (range.start < bounds.start || range.end > bounds.end)
        {
            return Err(domain::invalid(
                "Retained scene span exceeds the original source bounds",
            ));
        }
        Ok(held)
    }
    pub(super) fn prepare_scene_edit(
        &self,
        context: &Context,
        reference: &commands::ProjectRef,
        revision: Revision,
        input: ApplyInput,
        cancel: &CancellationToken,
    ) -> Result<(ProjectEditIntent, HeldSource)> {
        input.validate_ticks()?;
        let read = self.read_project(context, &reference.id, ObjectAction::Edit)?;
        if read.header().revision != revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Scene target revision changed",
            ));
        }
        let clip: Clip = read.entity(&input.clip_id)?.payload("clip")?;
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Video,
            source_clock,
            ..
        } = read.entity(&clip.source_id)?.payload("source_binding")?
        else {
            return Err(domain::invalid(
                "Choose a clip backed by a registered video stream",
            ));
        };
        drop(read);
        if input.selection.asset_id != asset_id
            || input.selection.stream_index != stream_index
            || input.source_sha256 != content_sha256
        {
            return Err(DomainError::new(
                "SCENE_PLAN_CHANGED",
                "Scene scan does not belong to the selected clip",
            ));
        }
        let (binding, held) =
            self.registered_project_source(context, &asset_id, stream_index, cancel)?;
        require_same_source(binding, &content_sha256, &probe_sha256)?;
        let stamp = files::SourceStamp::capture_open_resolved(
            Path::new(&held.asset.identity.path),
            held.stamp.try_clone_file()?,
        )?;
        let report =
            tokio::runtime::Handle::current().block_on(self.engine()?.discover_source_scenes(
                &held.asset,
                stamp,
                input.selection.clone(),
                cancel.clone(),
            ))?;
        if let Some(clock) = source_clock {
            verify_source_clock(&held.asset, stream_index, clock)?;
        }
        let points = input
            .verified_points(&report)?
            .into_iter()
            .map(|point| {
                if source_clock.is_some_and(|clock| clock.axis == Axis::OriginalPts) {
                    Ok(point)
                } else {
                    nw_domain::media::asset_relative_source_time(&held.asset, stream_index, point)
                }
            })
            .collect::<Result<_>>()?;
        Ok((
            ProjectEditIntent::ApplyScenes(input.mode, input.clip_id, points),
            held,
        ))
    }
}

fn require_same_source(binding: SourceBinding, content: &str, probe: &str) -> Result<()> {
    if !matches!(binding, SourceBinding::Registered {
        content_sha256: actual_content, probe_sha256: actual_probe, media_kind: TrackKind::Video, ..
    } if actual_content == content && actual_probe == probe)
    {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Registered scene source or probe changed",
        ));
    }
    Ok(())
}

fn verify_source_clock(asset: &Asset, index: u32, clock: RegisteredClock) -> Result<()> {
    if registered_source_clock(asset, index, clock.axis)? != clock {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Registered presentation clock differs from the committed source",
        ));
    }
    Ok(())
}
