use super::failed;
use crate::{Engine, Result, admission, blocking};
use nw_domain::{execution::DeadlinePolicy, video_signaling::Range};
use nw_platform::{files::io_error, process};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::Path,
};
use tokio_util::sync::CancellationToken;

pub(super) async fn inspect(
    engine: &Engine,
    file: File,
    index: u32,
    deadline: DeadlinePolicy,
    cancel: &CancellationToken,
) -> Result<(Range, String)> {
    inspect_signal(
        engine,
        file,
        index,
        deadline,
        cancel,
        "stream=codec_name,color_range",
        parse_range,
    )
    .await
}

pub(super) async fn inspect_signal<T>(
    engine: &Engine,
    file: File,
    index: u32,
    deadline: DeadlinePolicy,
    cancel: &CancellationToken,
    entries: &str,
    parse: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<(T, String)> {
    let token = cancel.clone();
    let (input, decode_input) = blocking(move || {
        let decode_input = file.try_clone().map_err(io_error)?;
        Ok((admission::from_file(file, &token)?, decode_input))
    })
    .await?;
    let mut args = [
        "-hide_banner",
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-max_alloc",
        "67108864",
        "-noautorotate",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(input.options());
    args.extend([
        "-i".into(),
        "fd:".into(),
        "-map".into(),
        format!("0:{index}"),
    ]);
    let coded = args
        .iter()
        .cloned()
        .chain(
            [
                "-c:v",
                "copy",
                "-map_chapters",
                "-1",
                "-frames:v",
                "1",
                "-bsf:v",
                "h264_mp4toannexb",
                "-f",
                "h264",
                "pipe:1",
            ]
            .map(str::to_owned),
        )
        .collect::<Vec<_>>();
    let ticket = engine.process_budget.acquire(cancel).await?;
    let packet = ticket.finish(
        process::run_readonly_with_policy(
            Path::new(&engine.ffmpeg.path),
            &coded,
            deadline,
            8 * 1024 * 1024,
            input.file,
            cancel.clone(),
        )
        .await,
    )?;
    let original_picture = blocking(move || {
        let mut picture = tempfile::tempfile().map_err(io_error)?;
        picture.write_all(&packet.stdout).map_err(io_error)?;
        picture.seek(SeekFrom::Start(0)).map_err(io_error)?;
        Ok(picture)
    })
    .await?;
    let mut probe = ["-v", "error", "-max_alloc", "67108864"]
        .map(str::to_owned)
        .to_vec();
    probe.extend(admission::options("h264"));
    probe.extend(["-i", "fd:", "-show_entries", entries, "-of", "json"].map(str::to_owned));
    let ticket = engine.process_budget.acquire(cancel).await?;
    let result = ticket.finish(
        process::run_readonly_with_policy(
            Path::new(&engine.ffprobe.path),
            &probe,
            deadline,
            4096,
            original_picture,
            cancel.clone(),
        )
        .await,
    )?;
    let properties = parse(&result.stdout)?;

    let decode_input = blocking(move || {
        let mut file = decode_input;
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        Ok(file)
    })
    .await?;
    args.extend(
        [
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "+",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-map_chapters",
            "-1",
            "-f",
            "streamhash",
            "-hash",
            "sha256",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    let ticket = engine.process_budget.acquire(cancel).await?;
    let result = ticket.finish(
        process::run_readonly_with_policy(
            Path::new(&engine.ffmpeg.path),
            &args,
            deadline,
            1024,
            decode_input,
            cancel.clone(),
        )
        .await,
    )?;
    let digest = std::str::from_utf8(&result.stdout)
        .ok()
        .and_then(|text| text.trim().strip_prefix("0,v,SHA256="))
        .filter(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .filter(|text| *text != "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        .ok_or_else(|| failed("Expected one non-empty native AVC decoded sample inventory"))?;
    Ok((properties, digest.to_owned()))
}

fn parse_range(bytes: &[u8]) -> Result<Range> {
    #[derive(Deserialize)]
    struct CodecRange {
        codec_name: String,
        color_range: String,
    }
    #[derive(Deserialize)]
    struct CodecProbe {
        streams: [CodecRange; 1],
    }
    let CodecProbe {
        streams: [coded_range],
    } = serde_json::from_slice(bytes)
        .map_err(|_| failed("Cannot verify the selected AVC bitstream range"))?;
    if coded_range.codec_name != "h264" {
        return Err(failed(
            "Expected a single raw AVC stream for range inspection",
        ));
    }
    Range::from_probe(&coded_range.color_range)
        .ok_or_else(|| failed("The selected AVC bitstream has no verifiable range"))
}
