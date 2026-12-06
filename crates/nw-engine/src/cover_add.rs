//! Attach a verified copy of one registered still during a reviewed remux.
pub(super) mod mp4;
use super::{
    Engine, blocking, io_error, lower_remux, output_profile::OutputProfile, plan_digest,
    registered_object, track_append::stage_dependency,
};
use nw_domain::{
    DomainError, Result,
    cover_add::{Cover, Target, target},
    execution::DeadlinePolicy,
    mux::{self, CleanAction, CleanIntent},
    records::{Asset, Plan},
};
use nw_platform::files::{self, SourceStamp};
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(super) const SCOPE: &str = "Preserve all original Matroska streams, tags, chapters and packet clocks. The new cover must contain exactly the registered encoded image bytes with its reviewed filename and MIME type.";
pub(super) const IMAGE: &str = "@owned_cover_image@";

pub(super) fn profile(source: &Asset, output: &Path) -> Result<OutputProfile> {
    match target(source, &files::path_text(output)?)? {
        Target::Matroska => OutputProfile::from_output(output),
        Target::Mp4 { .. } => Ok(OutputProfile::IsoMp4Cover),
    }
}

pub(super) fn scope(profile: OutputProfile) -> &'static str {
    if profile == OutputProfile::IsoMp4Cover {
        mp4::SCOPE
    } else {
        SCOPE
    }
}

impl Engine {
    pub fn cover_add_plan_at(
        &self,
        source: Asset,
        image: Asset,
        output: &Path,
        creator: &str,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Plan> {
        let cover = Cover::from_source(image)?;
        cover.validate(&source, &files::path_text(output)?)?;
        let image_stamp = hold_image(&cover)?;
        let bytes = cover.payload_bytes()?;
        if image_stamp.byte_len()? != bytes
            || image_stamp.identity_with_limit(cancel, bytes)? != cover.source.identity
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The held cover image no longer matches the registered bytes",
            ));
        }
        let profile = profile(&source, output)?;
        if profile == OutputProfile::IsoMp4Cover {
            mp4::review_source(&source, None, cancel)?;
        }
        let mut plan = self.review_resolved_output(
            source,
            output,
            Default::default(),
            creator,
            now,
            |streams| {
                let mut resolution = mux::resolve(streams, &CleanIntent::preserving_all())?;
                resolution.action = CleanAction::Remux;
                resolution.reasons =
                    vec!["Attach the one reviewed cover and retain every original stream".into()];
                Ok((resolution, Some(profile)))
            },
        )?;
        plan.cover_add = Some(cover);
        plan.verification_scope = scope(profile).into();
        plan.argv_template = invocation(&plan, profile)?;
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        image_stamp.revalidate()?;
        Ok(plan)
    }
}

pub(super) fn invocation(plan: &Plan, profile: OutputProfile) -> Result<Vec<String>> {
    if profile == OutputProfile::IsoMp4Cover {
        return mp4::invocation(plan);
    }
    if profile != OutputProfile::Matroska {
        return Err(DomainError::new(
            "COVER_UNSUPPORTED",
            "The verified cover route requires a new .mkv destination",
        ));
    }
    let mut args = lower_remux(&plan.source, &plan.resolution, profile)?;
    let Some(cover) = plan.cover_to_attach() else {
        return Ok(args);
    };
    let index = plan.resolution.streams.len();
    let offset = args.len() - 3;
    args.splice(
        offset..offset,
        [
            "-attach".into(),
            IMAGE.into(),
            format!("-metadata:s:{index}"),
            format!("filename={}", cover.format.filename()),
            format!("-metadata:s:{index}"),
            format!("mimetype={}", cover.format.mime_type()),
        ],
    );
    Ok(args)
}

pub(super) fn hold_image(cover: &Cover) -> Result<SourceStamp> {
    let stamp = SourceStamp::capture_resolved(Path::new(&cover.source.identity.path))?;
    stamp.require_object(registered_object(&cover.source)?)?;
    Ok(stamp)
}

pub(super) struct StagedCover {
    source: SourceStamp,
    staged: SourceStamp,
    argument: String,
    directory: tempfile::TempDir,
}

impl StagedCover {
    pub(super) fn retain_on_drop(&mut self, retain: bool) {
        self.directory.disable_cleanup(retain);
    }

    pub(super) fn argument(&self) -> &str {
        &self.argument
    }

    pub(super) fn revalidate(&self) -> Result<()> {
        self.source.revalidate()?;
        self.staged.revalidate()
    }

    pub(super) fn into_source(self) -> SourceStamp {
        self.source
    }
}

pub(super) async fn stage(
    cover: &Cover,
    parent: &Path,
    cancel: CancellationToken,
) -> Result<StagedCover> {
    let cover = cover.clone();
    let parent = parent.to_owned();
    blocking(move || {
        let mut builder = tempfile::Builder::new();
        builder.prefix("cover-input-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(parent).map_err(io_error)?;
        let destination = directory.path().join(cover.format.filename());
        let source = stage_dependency(
            &cover.source.identity,
            registered_object(&cover.source)?,
            &destination,
            &cancel,
            DeadlinePolicy::Finite { seconds: 30 },
        )?;
        let staged = SourceStamp::capture_resolved(&destination)?;
        let argument = format!("file:{}", files::path_text(&destination)?);
        Ok(StagedCover {
            source,
            staged,
            argument,
            directory,
        })
    })
    .await
}
