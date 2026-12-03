//! Recognize the editor's initial owner response in its private startup log.
use crate::{
    files::{DirectoryStamp, io_error, open_regular_read},
    process::media_session::error,
};
use nw_domain::{Result, commands::decode_json};
use std::io::Read;

const MAX_STARTUP_LOG_BYTES: u64 = 128 * 1024;

pub(super) fn initial_owner_command(root: &DirectoryStamp, desktop_pid: u32) -> Result<bool> {
    root.revalidate()?;
    let path = root.path().join("logs").join("owner.jsonl");
    if !path.try_exists().map_err(io_error)? {
        return Ok(false);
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
    Ok(completed_assets_list(&bytes, desktop_pid))
}

fn completed_assets_list(bytes: &[u8], desktop_pid: u32) -> bool {
    let mut records = bytes
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|record| record.ends_with(b"\n"));
    let Some(header) = records.next().and_then(|record| decode_json(record).ok()) else {
        return false;
    };
    if header["kind"] != "numera_log_header" || header["schema_version"] != 1 {
        return false;
    }
    records
        .filter_map(|record| decode_json(record).ok())
        .any(|record| {
            let fields = &record["fields"];
            record["target"] == "nw_service::runtime"
                && record["root_id"].as_str().is_some_and(|id| !id.is_empty())
                && record["owner_epoch"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
                && record["process_id"].as_u64().is_some_and(|pid| {
                    u32::try_from(pid).is_ok_and(|pid| pid != 0 && pid != desktop_pid)
                })
                && fields["message"] == "command.completed"
                && fields["command"] == "assets.list"
                && fields["ok"] == true
                && fields["code"] == "OK"
                && fields["receipt_id"] == ""
        })
}
