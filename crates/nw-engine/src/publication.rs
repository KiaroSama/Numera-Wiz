//! Own staging, destination custody and no-replace publication.
use super::{ExecutionEvent, Observer, blocking};
use nw_domain::{
    DomainError, Result,
    access::Publication,
    file_times::FileTimePlan,
    plans::ReviewedReplacement,
    records::{FileIdentity, NativeObjectIdentity, Plan},
};
use nw_platform::files::{self, io_error};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(super) fn reviewed_parent(plan: &Plan) -> Result<&nw_domain::records::NativeObjectIdentity> {
    let rights = nw_domain::plans::validate_requirements(plan)?;
    rights
        .output_create
        .parent_object
        .as_ref()
        .filter(|object| object.schema_version == 1)
        .ok_or_else(|| {
            DomainError::new(
                "INVALID_PLAN",
                "Review a fresh plan with the original output directory identity",
            )
        })
}
/// Bind the current output directory to the identity frozen in the reviewed plan.
pub fn output_parent_stamp(plan: &Plan) -> Result<files::DirectoryStamp> {
    let parent = Path::new(&plan.output)
        .parent()
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Output parent required"))?;
    let stamp = files::DirectoryStamp::capture_resolved(parent)?;
    stamp.require_object(reviewed_parent(plan)?)?;
    Ok(stamp)
}

pub type ReviewedReplacementFencer = Arc<
    dyn Fn(
            Publication,
            String,
            ReviewedReplacement,
        )
            -> Pin<Box<dyn Future<Output = Result<nw_store::ReviewedReplacementFence>> + Send>>
        + Send
        + Sync,
>;

pub type ReviewedReplacementRollbackRecorder = Arc<
    dyn Fn(&Publication, &str, &ReviewedReplacement, &NativeObjectIdentity) -> Result<()>
        + Send
        + Sync,
>;

tokio::task_local! {
    static REVIEWED_REPLACEMENT_FENCER: ReviewedReplacementFencer;
    static REVIEWED_REPLACEMENT_ROLLBACK: ReviewedReplacementRollbackRecorder;
}

pub async fn with_reviewed_replacement_fence<T>(
    fencer: ReviewedReplacementFencer,
    execution: impl Future<Output = T>,
) -> T {
    REVIEWED_REPLACEMENT_FENCER.scope(fencer, execution).await
}

pub async fn with_reviewed_replacement_rollback<T>(
    recorder: ReviewedReplacementRollbackRecorder,
    execution: impl Future<Output = T>,
) -> T {
    REVIEWED_REPLACEMENT_ROLLBACK
        .scope(recorder, execution)
        .await
}

fn missing_replacement_fence() -> DomainError {
    DomainError::new(
        "INVALID_PLAN",
        "Reviewed replacement requires a tracked publication fence",
    )
}

fn replacement_fencer() -> Result<ReviewedReplacementFencer> {
    REVIEWED_REPLACEMENT_FENCER
        .try_with(Arc::clone)
        .map_err(|_| missing_replacement_fence())
}

pub(super) fn require_replacement_fence(tracked: bool, replacement: bool) -> Result<()> {
    if replacement && (!tracked || REVIEWED_REPLACEMENT_FENCER.try_with(|_| ()).is_err()) {
        return Err(missing_replacement_fence());
    }
    Ok(())
}

pub fn revalidate_plan_output(plan: &Plan, cancel: &CancellationToken) -> Result<()> {
    let rights = nw_domain::plans::validate_requirements(plan)?;
    if let Some(target) = &rights.output_create.reviewed_replacement {
        let parent = output_parent_stamp(plan)?;
        nw_platform::publication::revalidate_replacement_target(
            &parent,
            Path::new(&plan.output),
            &target.identity,
            &target.object,
            cancel,
        )
    } else {
        files::revalidate_output(&plan.output).map(|_| ())
    }
}

/// Derive the recorded metadata stage from the reviewed policy and exact staging path.
pub fn expected_file_time_stage(
    policy: &nw_domain::file_times::FileTimePlan,
    staging: &str,
) -> Result<Option<[String; 3]>> {
    policy.prepared_stage(staging).map_err(io_error)
}

pub(super) async fn prepare_staging(
    plan: &Plan,
    job_id: Option<&str>,
    observer: &Observer,
) -> Result<tempfile::NamedTempFile> {
    let parent_stamp = output_parent_stamp(plan)?;
    let rights = nw_domain::plans::validate_requirements(plan)?;
    let output = if rights.output_create.reviewed_replacement.is_some() {
        PathBuf::from(&plan.output)
    } else {
        files::revalidate_output(&plan.output)?
    };
    prepare_staging_in_parent(&output, parent_stamp, job_id, observer).await
}

pub(super) struct ChapterSidecar {
    pub(super) stamp: files::SourceStamp,
    expected: FileIdentity,
    pub(super) argument: String,
    temporary: tempfile::NamedTempFile,
}

impl ChapterSidecar {
    pub(super) fn retain_on_drop(&mut self, retain: bool) {
        self.temporary.disable_cleanup(retain);
    }

    pub(super) fn verify(&self, cancel: &CancellationToken) -> Result<()> {
        if self
            .stamp
            .identity_with_limit(cancel, nw_domain::chapters::MAX_TEXT_BYTES as u64)?
            != self.expected
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The owned chapter document changed",
            ));
        }
        Ok(())
    }
}

pub(super) async fn stage_chapter_sidecar(
    import: &nw_domain::chapters::Import,
    staging: &Path,
    cancel: &CancellationToken,
) -> Result<ChapterSidecar> {
    use std::io::Write;

    let document = import.document()?;
    let parent = staging
        .parent()
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Owned staging parent required"))?
        .to_owned();
    let cancel = cancel.clone();
    blocking(move || {
        if nw_platform::security::private_directory(&parent)? != parent {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Chapter staging changed location",
            ));
        }
        let mut file = tempfile::Builder::new()
            .prefix("chapters-")
            .suffix(".ffmetadata")
            .tempfile_in(parent)
            .map_err(io_error)?;
        file.write_all(document.as_bytes()).map_err(io_error)?;
        file.as_file().sync_all().map_err(io_error)?;
        nw_platform::security::verify_private_file(
            file.path(),
            nw_domain::chapters::MAX_TEXT_BYTES as u64,
        )?;
        let path = files::path_text(file.path())?;
        let stamp = files::SourceStamp::capture_open_resolved(
            file.path(),
            file.as_file().try_clone().map_err(io_error)?,
        )?;
        let sidecar = ChapterSidecar {
            stamp,
            expected: FileIdentity {
                path: path.clone(),
                bytes: document.len().to_string(),
                sha256: nw_domain::projects::hash(document.as_bytes()),
            },
            argument: format!("file:{path}"),
            temporary: file,
        };
        sidecar.verify(&cancel)?;
        Ok(sidecar)
    })
    .await
}
pub(super) async fn prepare_owned_staging(
    output_path: &str,
    parent_stamp: files::DirectoryStamp,
    job_id: &str,
    observer: &Observer,
) -> Result<tempfile::NamedTempFile> {
    let output = files::revalidate_output(output_path)?;
    prepare_staging_in_parent(&output, parent_stamp, Some(job_id), observer).await
}

async fn prepare_staging_in_parent(
    output: &Path,
    parent_stamp: files::DirectoryStamp,
    job_id: Option<&str>,
    observer: &Observer,
) -> Result<tempfile::NamedTempFile> {
    let parent = output
        .parent()
        .filter(|parent| *parent == parent_stamp.path())
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Output parent required"))?;
    let directory = parent.join(format!(".numera-job-{}", Uuid::new_v4()));
    let payload = directory.join("payload.mkv");
    observer(ExecutionEvent::StagingIntent(
        nw_domain::records::StagingIntent {
            job_id: job_id.unwrap_or("untracked").into(),
            directory: files::path_text(&directory)?,
            payload: files::path_text(&payload)?,
        },
    ))
    .await?;
    let standalone = job_id.is_none();
    blocking(move || {
        // The unpredictable workspace is journaled before any directory/file is created.
        parent_stamp.revalidate()?;
        if directory.try_exists().map_err(io_error)? {
            return Err(DomainError::new(
                "OUTPUT_COLLISION",
                "Staging workspace already exists",
            ));
        }
        let directory = nw_platform::security::private_directory(&directory)?;
        #[cfg(unix)]
        std::fs::File::open(directory.parent().expect("Staging parent"))
            .and_then(|file| file.sync_all())
            .map_err(io_error)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("payload").rand_bytes(0).suffix(".mkv");
        let file = if standalone {
            nw_platform::publication::RetainedStaging::create_standalone_file(
                &mut builder,
                &directory,
            )
        } else {
            builder.tempfile_in(&directory)
        }
        .map_err(io_error)?;
        if file.path() != payload {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Staging workspace resolved to a different parent",
            ));
        }
        Ok(file)
    })
    .await
}
pub(super) struct VerifiedStaging {
    pub(super) file: tempfile::NamedTempFile,
    pub(super) identity: FileIdentity,
    pub(super) sources: Vec<files::SourceStamp>,
}
pub(super) struct VerifiedOutput {
    pub(super) file: PublicationStaging,
    pub(super) identity: FileIdentity,
    pub(super) sources: Vec<files::SourceStamp>,
}
pub(super) enum PublicationStaging {
    Standalone(Box<nw_platform::publication::RetainedStaging>),
    Unlinked(tempfile::NamedTempFile),
    // Generated bytes are verified after this owned link changes the file's ctime.
    Linked {
        file: Box<nw_platform::publication::RetainedStaging>,
        proof: PathBuf,
        readback: Box<files::SourceStamp>,
    },
}
pub(super) struct OutputDestination {
    pub(super) path: String,
    pub(super) parent: files::DirectoryStamp,
    pub(super) parent_object: nw_domain::records::NativeObjectIdentity,
    pub(super) replacement: Option<(String, ReviewedReplacement)>,
}
pub(super) async fn publish(
    verified: VerifiedStaging,
    plan: &Plan,
    job_id: Option<&str>,
    verification: String,
    cancel: CancellationToken,
    observer: Observer,
) -> Result<FileIdentity> {
    let VerifiedStaging {
        file,
        identity,
        sources,
    } = verified;
    let staging = if job_id.is_some() {
        PublicationStaging::Unlinked(file)
    } else {
        PublicationStaging::Standalone(Box::new(
            nw_platform::publication::RetainedStaging::new_standalone(file)?,
        ))
    };
    let parent_stamp = output_parent_stamp(plan)?;
    let parent_object = reviewed_parent(plan)?.clone();
    let path = match &staging {
        PublicationStaging::Standalone(file) | PublicationStaging::Linked { file, .. } => {
            file.path()
        }
        PublicationStaging::Unlinked(file) => file.path(),
    };
    if let Some(policy) = &plan.file_times
        && let Some(args) = expected_file_time_stage(policy, &files::path_text(path)?)?
    {
        observer(ExecutionEvent::Prepared(args.into())).await?;
    }
    publish_output_with_metadata(
        VerifiedOutput {
            file: staging,
            identity,
            sources,
        },
        OutputDestination {
            path: plan.output.clone(),
            parent: parent_stamp,
            parent_object,
            replacement: plan
                .reviewed_output_replacement()
                .map(|target| (plan.hash.clone(), target.clone())),
        },
        job_id.unwrap_or("untracked"),
        verification,
        cancel,
        observer,
        plan.file_times.clone(),
    )
    .await
}

pub(super) async fn publish_output(
    verified: VerifiedOutput,
    destination: OutputDestination,
    job_id: &str,
    verification: String,
    cancel: CancellationToken,
    observer: Observer,
) -> Result<FileIdentity> {
    publish_output_with_metadata(
        verified,
        destination,
        job_id,
        verification,
        cancel,
        observer,
        None,
    )
    .await
}

async fn publish_output_with_metadata(
    verified: VerifiedOutput,
    destination: OutputDestination,
    job_id: &str,
    verification: String,
    cancel: CancellationToken,
    observer: Observer,
    file_times: Option<FileTimePlan>,
) -> Result<FileIdentity> {
    let VerifiedOutput {
        file: staging,
        identity: actual,
        sources,
    } = verified;
    let OutputDestination {
        path: output_path,
        parent: parent_stamp,
        parent_object,
        replacement,
    } = destination;
    require_replacement_fence(
        !matches!(&staging, PublicationStaging::Standalone(_)),
        replacement.is_some(),
    )?;
    let destination =
        nw_platform::claims::Destination::reviewed(Path::new(&output_path), &parent_object)?;
    let claims =
        nw_platform::claims::DestinationClaims::acquire(vec![destination], cancel.clone()).await?;
    let (parent_stamp, output, replacement) = if let Some((plan_sha256, target)) = replacement {
        let output = PathBuf::from(&output_path);
        let token = cancel.clone();
        blocking(move || {
            nw_platform::publication::revalidate_replacement_target(
                &parent_stamp,
                &output,
                &target.identity,
                &target.object,
                &token,
            )?;
            Ok((parent_stamp, output, Some((plan_sha256, target))))
        })
        .await?
    } else {
        (parent_stamp, files::revalidate_output(&output_path)?, None)
    };
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before publication fence",
        ));
    }
    let (staging, proof, readback) = match staging {
        PublicationStaging::Standalone(staging) => (*staging, None, None),
        PublicationStaging::Unlinked(staging) => {
            let staging = nw_platform::publication::RetainedStaging::new(staging)?;
            let proof_name = format!(".numera-proof-{}", Uuid::new_v4());
            let proof = staging.create_proof(std::ffi::OsStr::new(&proof_name))?;
            (staging, Some(proof), None)
        }
        PublicationStaging::Linked {
            file,
            proof,
            readback,
        } => (*file, Some(proof), Some(readback)),
    };
    let expected = actual.clone();
    let token = cancel.clone();
    let observed_proof = proof.clone();
    let (staging, content) = blocking(move || {
        let content = if let Some(readback) = readback {
            staging.content_from_readback(*readback, &expected, observed_proof)?
        } else {
            staging.verify_content(&expected, observed_proof, &token)?
        };
        Ok((staging, content))
    })
    .await?;
    let artifact = FileIdentity {
        path: output_path.clone(),
        bytes: actual.bytes,
        sha256: actual.sha256,
    };
    claims.revalidate()?;
    parent_stamp.revalidate()?;
    for source in &sources {
        source.revalidate()?;
    }
    let mut rollback = None;
    if let Some(proof) = &proof {
        let journal = Publication {
            read_purpose_version: 1,
            job_id: job_id.into(),
            proof: files::path_text(proof)?,
            output: output_path,
            identity: artifact.clone(),
            verified: verification.clone(),
            published: false,
        };
        // The committed fence is the tracked cancellation boundary. The retained
        // proof identifies the artifact for later job-scoped byte reads.
        if let Some((plan_sha256, target)) = &replacement {
            let fencer = replacement_fencer()?;
            fencer(journal.clone(), plan_sha256.clone(), target.clone())
                .await?
                .require(&journal, plan_sha256, target)?;
            if cfg!(target_os = "linux") {
                rollback = REVIEWED_REPLACEMENT_ROLLBACK
                    .try_with(|recorder| (journal, Arc::clone(recorder)))
                    .ok();
            }
        } else {
            observer(ExecutionEvent::Fence(journal)).await?;
        }
    } else if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before standalone publication",
        ));
    }
    parent_stamp.revalidate()?;
    let link_cancel = if proof.is_some() {
        CancellationToken::new()
    } else {
        cancel
    };
    let (staging, parent_stamp, output, file_times) = blocking(move || {
        let metadata = match &file_times {
            Some(policy) => Some((
                sources.first().ok_or_else(|| {
                    DomainError::new("INVALID_PLAN", "File timestamps require a held source")
                })?,
                policy,
            )),
            None => None,
        };
        let outcome = if let Some((plan_sha256, target)) = replacement {
            let record = |object: &NativeObjectIdentity| {
                let (journal, recorder) =
                    rollback.as_ref().ok_or_else(missing_replacement_fence)?;
                recorder(journal, &plan_sha256, &target, object)
            };
            let record_prelink_rollback = rollback
                .as_ref()
                .map(|_| &record as &dyn Fn(&NativeObjectIdentity) -> Result<()>);
            staging.publish_verified_replacement_with_options(
                &parent_stamp,
                &output,
                &target,
                &content,
                &link_cancel,
                nw_platform::publication::ReviewedReplacementOptions {
                    file_times: metadata,
                    record_prelink_rollback,
                },
            )?
        } else {
            staging.publish_verified_no_replace_with_metadata(
                &parent_stamp,
                &output,
                &content,
                &link_cancel,
                metadata,
            )?
        };
        Ok((staging, parent_stamp, output, outcome))
    })
    .await?;
    claims.revalidate()?;
    parent_stamp.revalidate()?;
    if let Some(outcome) = file_times {
        observer(ExecutionEvent::FileTimes {
            artifact: artifact.clone(),
            outcome,
        })
        .await?;
    }
    observer(ExecutionEvent::Published(artifact.clone(), verification)).await?;
    if proof.is_none()
        && let Err(error) =
            blocking(move || staging.retire_standalone_payload(&parent_stamp, &output)).await
    {
        tracing::warn!(target: "nw_engine", code=%error.code, "Could not confirm standalone staging retirement after publication");
    }
    Ok(artifact)
}
