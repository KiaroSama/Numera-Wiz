//! Own staging, destination custody and no-replace publication.
use super::{ExecutionEvent, Observer, blocking};
use nw_domain::{
    DomainError, Result,
    records::{FileIdentity, Plan},
};
use nw_platform::files::{self, io_error};
use std::path::{Path, PathBuf};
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

pub(super) async fn apply_file_times(
    staging: tempfile::NamedTempFile,
    source: files::SourceStamp,
    policy: Option<nw_domain::file_times::FileTimePlan>,
    cancel: &CancellationToken,
    observer: &Observer,
) -> Result<(tempfile::NamedTempFile, files::SourceStamp)> {
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before filesystem metadata verification",
        ));
    }
    if let Some(policy) = &policy
        && !matches!(policy, nw_domain::file_times::FileTimePlan::New)
    {
        observer(ExecutionEvent::Prepared(vec![
            "rust:preserve-file-times".into(),
            files::path_text(staging.path())?,
            serde_json::to_string(policy).map_err(io_error)?,
        ]))
        .await?;
    }
    let (staging, source, outcome) = blocking(move || {
        source.revalidate()?;
        let outcome = policy
            .as_ref()
            .map(|policy| nw_platform::file_times::apply(&source, staging.as_file(), policy))
            .transpose()?;
        source.revalidate()?;
        Ok((staging, source, outcome))
    })
    .await?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before filesystem metadata publication",
        ));
    }
    if let Some(outcome) = outcome {
        observer(ExecutionEvent::FileTimes(outcome)).await?;
    }
    Ok((staging, source))
}
pub(super) async fn prepare_staging(
    plan: &Plan,
    job_id: &str,
    observer: &Observer,
) -> Result<tempfile::NamedTempFile> {
    let parent_stamp = output_parent_stamp(plan)?;
    prepare_owned_staging(&plan.output, parent_stamp, job_id, observer).await
}

pub(super) struct ChapterSidecar {
    pub(super) stamp: files::SourceStamp,
    expected: FileIdentity,
    pub(super) argument: String,
    _temporary: tempfile::NamedTempFile,
}

impl ChapterSidecar {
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
            _temporary: file,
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
    let parent = output
        .parent()
        .ok_or_else(|| DomainError::new("PATH_DENIED", "Output parent required"))?;
    let directory = parent.join(format!(".numera-job-{}", Uuid::new_v4()));
    let payload = directory.join("payload.mkv");
    observer(ExecutionEvent::StagingIntent(
        nw_domain::records::StagingIntent {
            job_id: job_id.into(),
            directory: files::path_text(&directory)?,
            payload: files::path_text(&payload)?,
        },
    ))
    .await?;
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
        let file = tempfile::Builder::new()
            .prefix("payload")
            .rand_bytes(0)
            .suffix(".mkv")
            .tempfile_in(&directory)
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
    Unlinked(tempfile::NamedTempFile),
    // Generated bytes are verified after this owned link changes the file's ctime.
    Linked {
        file: Box<nw_platform::publication::RetainedStaging>,
        proof: PathBuf,
    },
}
pub(super) struct OutputDestination {
    pub(super) path: String,
    pub(super) parent: files::DirectoryStamp,
    pub(super) parent_object: nw_domain::records::NativeObjectIdentity,
}
pub(super) async fn publish(
    verified: VerifiedStaging,
    plan: &Plan,
    job_id: &str,
    verification: String,
    cancel: CancellationToken,
    observer: Observer,
) -> Result<FileIdentity> {
    let VerifiedStaging {
        file,
        identity,
        sources,
    } = verified;
    let parent_stamp = output_parent_stamp(plan)?;
    let parent_object = reviewed_parent(plan)?.clone();
    publish_output(
        VerifiedOutput {
            file: PublicationStaging::Unlinked(file),
            identity,
            sources,
        },
        OutputDestination {
            path: plan.output.clone(),
            parent: parent_stamp,
            parent_object,
        },
        job_id,
        verification,
        cancel,
        observer,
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
    let VerifiedOutput {
        file: staging,
        identity: actual,
        sources,
    } = verified;
    let OutputDestination {
        path: output_path,
        parent: parent_stamp,
        parent_object,
    } = destination;
    let destination =
        nw_platform::claims::Destination::reviewed(Path::new(&output_path), &parent_object)?;
    let claims =
        nw_platform::claims::DestinationClaims::acquire(vec![destination], cancel.clone()).await?;
    let output = files::revalidate_output(&output_path)?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before publication fence",
        ));
    }
    let (staging, proof) = match staging {
        PublicationStaging::Unlinked(staging) => {
            let staging = nw_platform::publication::RetainedStaging::new(staging)?;
            let proof_name = format!(".numera-proof-{}", Uuid::new_v4());
            let proof = staging.create_proof(std::ffi::OsStr::new(&proof_name))?;
            (staging, proof)
        }
        PublicationStaging::Linked { file, proof } => (*file, proof),
    };
    let artifact = FileIdentity {
        path: output_path.clone(),
        bytes: actual.bytes,
        sha256: actual.sha256,
    };
    let journal = nw_domain::access::Publication {
        read_purpose_version: 1,
        job_id: job_id.into(),
        proof: files::path_text(&proof)?,
        output: output_path,
        identity: artifact.clone(),
        verified: verification.clone(),
        published: false,
    };
    claims.revalidate()?;
    parent_stamp.revalidate()?;
    for source in &sources {
        source.revalidate()?;
    }
    observer(ExecutionEvent::Fence(journal)).await?;
    // The committed fence is the cancellation boundary. The retained hard link proves the published object for later job-scoped byte reads.
    parent_stamp.revalidate()?;
    staging.publish_no_replace(&parent_stamp, &output)?;
    claims.revalidate()?;
    parent_stamp.revalidate()?;
    observer(ExecutionEvent::Published(artifact.clone(), verification)).await?;
    Ok(artifact)
}
