//! Recognize the editor's initial owner response in its private startup log.
use crate::{
    files::{DirectoryStamp, io_error, open_regular_read},
    process::media_session::error,
};
use nw_domain::{Result, commands::decode_json};
use std::io::Read;

const MAX_STARTUP_LOG_BYTES: u64 = 128 * 1024;

pub(super) fn initial_owner_command(root: &DirectoryStamp, desktop_pid: u32) -> Result<bool> {
    Ok(read_startup_log(root)?
        .is_some_and(|bytes| completed_assets_lists(&bytes, desktop_pid).next().is_some()))
}

pub(super) fn observed_owner_command(
    root: &DirectoryStamp,
    desktop_pid: u32,
    owner_pid: u32,
) -> Result<bool> {
    Ok(read_startup_log(root)?.is_some_and(|bytes| same_owner(&bytes, desktop_pid, owner_pid)))
}

fn read_startup_log(root: &DirectoryStamp) -> Result<Option<Vec<u8>>> {
    root.revalidate()?;
    let path = root.path().join("logs").join("owner.jsonl");
    if !path.try_exists().map_err(io_error)? {
        return Ok(None);
    }
    let file = open_regular_read(&path)?;
    let mut bytes = Vec::new();
    file.take(MAX_STARTUP_LOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    root.revalidate()?;
    if bytes.len() as u64 > MAX_STARTUP_LOG_BYTES {
        return Err(error(
            "RESOURCE_LIMIT",
            "Desktop startup owner log exceeds its observation budget",
        ));
    }
    Ok(Some(bytes))
}

fn completed_assets_lists(
    bytes: &[u8],
    desktop_pid: u32,
) -> impl Iterator<Item = (u32, String, String)> + '_ {
    let mut records = bytes
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|record| record.ends_with(b"\n"));
    let has_header = records
        .next()
        .and_then(|record| decode_json(record).ok())
        .is_some_and(|header| {
            header["kind"] == "numera_log_header" && header["schema_version"] == 1
        });
    records
        .take_while(move |_| has_header)
        .filter_map(|record| decode_json(record).ok())
        .filter_map(move |record| {
            let pid = u32::try_from(record["process_id"].as_u64()?).ok()?;
            let root_id = record["root_id"].as_str().filter(|id| !id.is_empty())?;
            let epoch = record["owner_epoch"].as_str().filter(|id| !id.is_empty())?;
            let fields = &record["fields"];
            (record["target"] == "nw_service::runtime"
                && pid != 0
                && pid != desktop_pid
                && fields["message"] == "command.completed"
                && fields["command"] == "assets.list"
                && fields["ok"] == true
                && fields["code"] == "OK"
                && fields["receipt_id"] == "")
                .then(|| (pid, root_id.to_owned(), epoch.to_owned()))
        })
}

fn same_owner(bytes: &[u8], desktop_pid: u32, owner_pid: u32) -> bool {
    let mut records = completed_assets_lists(bytes, desktop_pid);
    let Some(first) = records.next() else {
        return false;
    };
    first.0 == owner_pid && records.all(|record| record == first)
}

#[cfg(test)]
pub(super) fn owner_identity_cases() {
    let record = |pid: u64, epoch: &str| {
        format!(
            concat!(
                r#"{{"target":"nw_service::runtime","root_id":"root","owner_epoch":"{}","process_id":{},"#,
                r#""fields":{{"message":"command.completed","command":"assets.list","ok":true,"code":"OK","receipt_id":""}}}}"#
            ),
            epoch, pid
        )
    };
    let header = r#"{"kind":"numera_log_header","schema_version":1}"#;
    let initial = record(12, "owner");
    let bytes = format!("{header}\n{initial}\n{initial}\n");
    assert!(same_owner(bytes.as_bytes(), 11, 12));
    assert!(!same_owner(bytes.as_bytes(), 11, 13));
    for conflicting in [record(13, "owner"), record(12, "different")] {
        let changed = format!("{bytes}{conflicting}\n");
        assert!(!same_owner(changed.as_bytes(), 11, 12));
        assert!(
            completed_assets_lists(changed.as_bytes(), 11)
                .next()
                .is_some()
        );
    }
    for invalid in [
        record(0, "owner"),
        record(11, "owner"),
        record(u64::from(u32::MAX) + 1, "owner"),
        record(12, ""),
    ] {
        let bytes = format!("{header}\n{invalid}\n");
        assert!(
            completed_assets_lists(bytes.as_bytes(), 11)
                .next()
                .is_none()
        );
    }
    let partial = format!("{header}\n{initial}");
    assert!(!same_owner(partial.as_bytes(), 11, 12));
}
