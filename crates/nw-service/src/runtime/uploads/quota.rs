//! Count physical upload allocations and the declarations of active writers.
use super::{DomainError, Result, files};
use nw_domain::records::NativeObjectKind;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const MAX_STORAGE_ENTRIES: usize = 4096;

pub(super) fn charged_bytes(
    assets: &Path,
    staging: &Path,
    promises: &BTreeMap<PathBuf, u64>,
) -> Result<u64> {
    let mut total = promises.values().copied().fold(0, u64::saturating_add);
    let mut observed = BTreeSet::new();
    for (directory, intake) in [(assets, false), (staging, true)] {
        let held = files::DirectoryStamp::capture_resolved(directory)?;
        for (index, entry) in std::fs::read_dir(held.path())
            .map_err(files::io_error)?
            .enumerate()
        {
            if index >= MAX_STORAGE_ENTRIES {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Managed or staging object count quota reached",
                ));
            }
            let entry = entry.map_err(files::io_error)?;
            if !entry.file_type().map_err(files::io_error)?.is_file() {
                return Err(DomainError::new(
                    "PATH_DENIED",
                    "Upload storage must contain ordinary files",
                ));
            }
            if intake && let Some(promised) = promises.get(&entry.path()) {
                // Do not take a consistency stamp on a file whose writer can
                // still grow it. Its live declaration already charges the cap.
                let metadata = entry.metadata().map_err(files::io_error)?;
                if !metadata.is_file() {
                    return Err(DomainError::new(
                        "PATH_DENIED",
                        "Active upload no longer names an ordinary staged file",
                    ));
                }
                total = total.saturating_add(metadata.len().saturating_sub(*promised));
                continue;
            }
            let file = held.open_child_source(&entry.file_name())?;
            let object = file.object_identity()?;
            let kind = match object.kind {
                NativeObjectKind::UnixDeviceInode => 0u8,
                NativeObjectKind::WindowsFileId128 => 1,
            };
            if observed.insert((kind, object.volume, object.object, object.created_ns)) {
                total = total.saturating_add(file.byte_len()?);
            }
        }
        held.revalidate()?;
    }
    Ok(total)
}

#[cfg(test)]
pub(super) async fn exercise_intake_quota(
    service: &std::sync::Arc<super::Service>,
    browser: &super::Context,
    ready: &super::UploadTicket,
    input: &super::UploadInput,
    managed: &Path,
) {
    use super::{Upload, named};

    let assets = managed.parent().unwrap();
    let staging = nw_platform::security::private_directory(&service.root.join("ingest")).unwrap();
    let old_stage = service
        .store
        .get::<Upload>(&named("upload", &ready.upload_id).unwrap())
        .unwrap()
        .unwrap()
        .staging;
    let promises = std::collections::BTreeMap::new();
    let bytes = std::fs::metadata(managed).unwrap().len();
    assert_eq!(charged_bytes(assets, &staging, &promises).unwrap(), bytes);
    std::fs::hard_link(managed, &old_stage).unwrap();
    assert_eq!(charged_bytes(assets, &staging, &promises).unwrap(), bytes);
    std::fs::remove_file(&old_stage).unwrap();
    let leftover = b"intake cleanup still pending";
    std::fs::write(&old_stage, leftover).unwrap();
    assert_eq!(
        charged_bytes(assets, &staging, &promises).unwrap(),
        bytes + leftover.len() as u64,
    );

    let active = service.create_upload(browser, input.clone()).unwrap();
    let mut writer = service.begin_upload(browser, &active.upload_id).unwrap();
    writer.write(b"abc").await.unwrap();
    writer.upload.expires = service.clock.now().unwrap();
    let active_key = named("upload", &active.upload_id).unwrap();
    service.store.put(&active_key, &writer.upload).unwrap();
    service.create_upload(browser, input.clone()).unwrap();
    assert!(Path::new(&writer.upload.staging).is_file());
    assert_eq!(
        service
            .store
            .get::<Upload>(&active_key)
            .unwrap()
            .unwrap()
            .phase,
        "receiving"
    );
    assert_eq!(std::fs::read(&old_stage).unwrap(), leftover);
    drop(writer);
    std::fs::remove_file(&old_stage).unwrap();
}
