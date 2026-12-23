use super::{
    CHANGED, FIRST_EPOCH, FRAMES, HELD_FORMAT, MAX_MEDIA, PERIOD, Run, SIGNAL, STABLE, SWITCHES,
    hash,
};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::H264Profile;
use serde_json::{Value, json};

pub(super) const STABLE_RENDER: &str = "stable.mkv";
pub(super) const CHANGED_RENDER: &str = "observed-change.mkv";
pub(super) const DROPPED_RENDER: &str = "old-drop-changed.mkv";
const CLOCK: usize = 128_000_000;
const TAIL: usize = 4096;
const RAW_FRAME: usize = 192 * 128 * 3 / 2;
const LOG_LEVEL: &str = "repeat+level+info";
const OUTPUT_HEADER: &str = "[info] Output #0, matroska, to '";
const GRAPH_PREFIX: &str = "[vf#0:0 @ 0x";
const GRAPH_MESSAGE: &str =
    "] [info] Reconfiguring filter graph because video parameters changed to yuv420p(tv, ";
const GRAPH_SUFFIX: &str = "), 192x128, unspecified alpha";

fn tick(index: usize) -> u64 {
    ((index * 1000 + 12) / 24) as u64
}

fn switched(index: usize) -> bool {
    index >= FIRST_EPOCH && ((index - FIRST_EPOCH) / PERIOD).is_multiple_of(2)
}

fn sdr(value: &Value) -> bool {
    SIGNAL
        .into_iter()
        .zip(["tv", "bt709", "bt709"])
        .all(|(field, expected)| value[field] == expected)
}

fn tracks(document: &Value, width: u64, height: u64) -> Result<&Value> {
    let streams = document["streams"]
        .as_array()
        .context("MF7 source has no stream records")?;
    ensure!(streams.len() == 1, "MF7 requires one video stream");
    let stream = &streams[0];
    ensure!(
        stream["index"] == 0
            && stream["codec_type"] == "video"
            && stream["codec_name"] == "h264"
            && H264Profile::from_probe(&stream["profile"]) == Some(H264Profile::High)
            && stream["width"] == width
            && stream["height"] == height
            && stream["pix_fmt"] == "yuv420p"
            && stream["field_order"] == "progressive"
            && stream["sample_aspect_ratio"] == "1:1"
            && stream["time_base"] == "1/1000"
            && stream["has_b_frames"] == 0
            && sdr(stream)
            && stream["color_space"] == "bt709",
        "MF7 source picture contract changed"
    );
    Ok(stream)
}

fn registration(run: &Run<'_>, name: &str) -> Result<Value> {
    let media = run.probe(
        name,
        &[
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-probesize",
            "5242880",
            "-analyzeduration",
            "5000000",
            "-show_streams",
            "-show_format",
            "-show_chapters",
            "-show_data_hash",
            "sha256",
            "-of",
            "json=string_validation=fail",
        ],
    )?;
    let stream = tracks(&media, 192, 128)?;
    ensure!(
        media["chapters"] == json!([])
            && media["format"]["format_name"] == "matroska,webm"
            && media["format"]["duration"] == "140.000000"
            && stream["r_frame_rate"] == "24/1"
            && stream["extradata_hash"]
                .as_str()
                .is_some_and(|digest| digest.starts_with("SHA256:") && digest.len() == 71),
        "MF7 held diagnostic intake differs from the initially admitted profile"
    );
    Ok(media)
}

fn source_frames(run: &Run<'_>, name: &str, changed: bool) -> Result<()> {
    let pictures = run.probe(name, &[
        "-v", "error", "-max_pixels", "24576", "-threads", "1", "-show_frames", "-show_entries",
        "frame=pts,width,height,pix_fmt,sample_aspect_ratio,interlaced_frame,color_range,color_space,color_transfer,color_primaries",
        "-of", "json=compact=1:string_validation=fail",
    ])?;
    let frames = pictures["frames"]
        .as_array()
        .context("MF7 source frame census absent")?;
    ensure!(frames.len() == FRAMES, "Unexpected MF7 source frame count");
    for (index, frame) in frames.iter().enumerate() {
        let matrix = if changed && switched(index) {
            "smpte170m"
        } else {
            "bt709"
        };
        ensure!(
            frame["pts"] == tick(index)
                && frame["width"] == 192
                && frame["height"] == 128
                && frame["pix_fmt"] == "yuv420p"
                && frame["sample_aspect_ratio"] == "1:1"
                && frame["interlaced_frame"] == 0
                && sdr(frame)
                && frame["color_space"] == matrix,
            "MF7 failed the exact source frame clock or coded matrix check"
        );
    }
    Ok(())
}

fn packets(run: &Run<'_>, name: &str) -> Result<Vec<Value>> {
    let packets = run.probe(
        name,
        &[
            "-v",
            "error",
            "-select_streams",
            "0",
            "-show_packets",
            "-show_data_hash",
            "sha256",
            "-show_entries",
            "packet=pts,dts,data_hash",
            "-of",
            "json=compact=1:string_validation=fail",
        ],
    )?;
    let packets = packets["packets"]
        .as_array()
        .context("Missing MF7 packet facts")?;
    ensure!(packets.len() == FRAMES, "Unexpected MF7 packet count");
    for (index, packet) in packets.iter().enumerate() {
        ensure!(
            packet["pts"] == tick(index) && packet["dts"] == tick(index),
            "MF7 packet clock changed"
        );
        ensure!(
            packet["data_hash"]
                .as_str()
                .is_some_and(|digest| digest.starts_with("SHA256:") && digest.len() == 71),
            "Missing MF7 packet hash"
        );
    }
    Ok(packets.clone())
}

fn render(
    run: &Run<'_>,
    input: &str,
    output: &str,
    keep: bool,
) -> Result<crate::toolchain_capture::process::Output> {
    let mut args = vec![
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
        "-stats_period",
        "0.2",
        "-v",
        LOG_LEVEL,
    ];
    if keep {
        args.extend(["-reinit_filter:0", "1", "-drop_changed:0", "0"]);
    } else {
        args.extend(["-drop_changed:0", "1"]);
    }
    args.extend([
        "-xerror",
        "-copyts",
        "-avoid_negative_ts",
        "disabled",
        "-filter_threads",
        "1",
        "-filter_buffered_frames",
        "8",
        "-hwaccel",
        "none",
        "-max_pixels",
        "24576",
        "-noautorotate",
        "-threads",
        "2",
        "-c:0",
        "h264",
    ]);
    args.extend(HELD_FORMAT);
    args.extend([
        "-map",
        "0:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-vf",
        "setsar=1/1:max=65535,format=nv12,transpose=clock",
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-crf",
        "18",
        "-bf",
        "0",
        "-pix_fmt",
        "yuv420p",
        "-threads:v",
        "2",
        "-fps_mode:v",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-bitexact",
        "-fs",
        "8388608",
        "-f",
        "matroska",
        output,
    ]);
    run.call("ffmpeg", &args, Some(input))
}

fn output_frames(run: &Run<'_>, name: &str, dropped: bool) -> Result<usize> {
    let result = run.probe(name, &[
        "-v", "error", "-max_pixels", "24576", "-threads", "1", "-show_frames", "-show_streams",
        "-show_entries", "frame=pts,width,height:stream=index,codec_name,codec_type,profile,width,height,time_base", "-of", "json=compact=1:string_validation=fail",
    ])?;
    let streams = result["streams"]
        .as_array()
        .context("Missing MF7 output stream inventory")?;
    ensure!(streams.len() == 1, "Unexpected MF7 output stream count");
    let stream = &streams[0];
    ensure!(
        stream["index"] == 0
            && stream["codec_name"] == "h264"
            && stream["codec_type"] == "video"
            && H264Profile::from_probe(&stream["profile"]) == Some(H264Profile::High)
            && stream["width"] == 128
            && stream["height"] == 192
            && stream["time_base"] == "1/1000",
        "MF7 CPU output profile or clock changed"
    );
    let frames = result["frames"]
        .as_array()
        .context("Missing MF7 rendered pictures")?;
    let expected = (0..FRAMES).filter(|&index| !dropped || !switched(index));
    ensure!(
        frames.len() == expected.clone().count(),
        "MF7 rendered picture count changed"
    );
    for (frame, index) in frames.iter().zip(expected) {
        ensure!(
            frame["pts"] == tick(index) && frame["width"] == 128 && frame["height"] == 192,
            "MF7 output chronology or clockwise raster changed"
        );
    }
    Ok(frames.len())
}

fn graph_matrix(line: &str) -> Result<Option<&str>> {
    if !line.contains("Reconfiguring filter graph") {
        return Ok(None);
    }
    let (pointer, description) = line
        .strip_prefix(GRAPH_PREFIX)
        .and_then(|body| body.split_once(GRAPH_MESSAGE))
        .context("Unrecognized MF7 native graph marker")?;
    let matrix = description
        .strip_suffix(GRAPH_SUFFIX)
        .context("Unrecognized MF7 graph layout")?;
    ensure!(
        line.len() <= 512
            && !pointer.is_empty()
            && pointer.len() <= 16
            && pointer
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && pointer.bytes().any(|b| b != b'0')
            && matches!(matrix, "smpte170m" | "bt709"),
        "Malformed MF7 native graph marker"
    );
    Ok(Some(matrix))
}

fn diagnostics(stderr: &[u8], changed: bool) -> Result<Value> {
    let mut offset = 0;
    let mut origin = None;
    let mut first = None;
    let mut markers = 0_usize;
    for line in std::str::from_utf8(stderr)?.split_inclusive('\n') {
        offset += line.len();
        if line.starts_with(OUTPUT_HEADER) {
            ensure!(
                origin.replace(offset).is_none(),
                "Ambiguous MF7 output activation"
            );
        }
        if let Some(matrix) = graph_matrix(line.trim_end_matches(['\r', '\n']))? {
            ensure!(
                origin.is_some_and(|start| start < offset),
                "MF7 detected a graph report before output activation"
            );
            let expected = if markers.is_multiple_of(2) {
                "smpte170m"
            } else {
                "bt709"
            };
            ensure!(
                matrix == expected && line.ends_with('\n'),
                "MF7 native matrix order changed"
            );
            first.get_or_insert(offset);
            markers += 1;
        }
    }
    let origin = origin.context("Missing MF7 muxer activation")?;
    ensure!(
        stderr.len() > TAIL,
        "Missing MF7 ordinary diagnostic pressure"
    );
    if changed {
        let first = first.context("Missing first MF7 native matrix marker")?;
        ensure!(
            markers == SWITCHES && first > TAIL && stderr.len() - first > TAIL,
            "First MF7 marker was not evicted from the ordinary CPU tail"
        );
    } else {
        ensure!(
            markers == 0,
            "Unexpected MF7 graph reset in a negative control"
        );
    }
    Ok(
        json!({"bytes":stderr.len(),"first_graph_line_end":first,"first_muxer_line_end":origin,"graph_resets":markers}),
    )
}

fn progress(native: &[u8]) -> Result<Value> {
    let (mut frames, mut position, mut bytes) = (None, None, None);
    for line in std::str::from_utf8(native)?.lines() {
        let (field, value) = line
            .split_once('=')
            .context("Malformed MF7 progress report")?;
        match field {
            "frame" => frames = value.parse::<usize>().ok(),
            "out_time_us" => position = value.parse::<usize>().ok(),
            "total_size" => bytes = value.parse::<usize>().ok(),
            "progress" => {
                if let (Some(frames), Some(clock), Some(bytes)) =
                    (frames.take(), position.take(), bytes.take())
                    && value == "continue"
                    && frames >= 8
                    && (1..CLOCK).contains(&clock)
                    && (1..=MAX_MEDIA as usize).contains(&bytes)
                {
                    return Ok(json!({"frame":frames,"media_us":clock,"output_bytes":bytes}));
                }
            }
            _ => {}
        }
    }
    anyhow::bail!("No actual MF7 CPU output progress before the source transition")
}

fn six_frames(run: &Run<'_>, path: &str) -> Result<Vec<u8>> {
    let mut args = vec![
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-max_pixels",
        "24576",
        "-threads",
        "1",
    ];
    args.extend(HELD_FORMAT);
    args.extend([
        "-map",
        "0:0",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-frames:v",
        "6",
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let native = run.call("ffmpeg", &args, Some(path))?;
    ensure!(
        native.stdout.len() == 6 * RAW_FRAME,
        "Incomplete MF7 decoded pixel sample"
    );
    Ok(native.stdout)
}

fn pixels(run: &Run<'_>) -> Result<Value> {
    let source = six_frames(run, STABLE)?;
    ensure!(
        six_frames(run, CHANGED)? == source,
        "First MF7 source pixels disagree"
    );
    let actual = six_frames(run, STABLE_RENDER)?;
    let (source_frames, source_tail) = source.as_chunks::<RAW_FRAME>();
    ensure!(
        source_frames.len() == 6 && source_tail.is_empty(),
        "Incomplete MF7 source frames"
    );
    let mut rotated = Vec::with_capacity(source.len());
    for frame in source_frames {
        let mut origin = 0;
        for (width, height) in [(192, 128), (96, 64), (96, 64)] {
            for y in 0..width {
                for x in 0..height {
                    rotated.push(frame[origin + (height - x - 1) * width + y]);
                }
            }
            origin += width * height;
        }
    }
    let (decoded_frames, decoded_tail) = actual.as_chunks::<RAW_FRAME>();
    let (rotated_frames, rotated_tail) = rotated.as_chunks::<RAW_FRAME>();
    ensure!(
        decoded_frames.len() == source_frames.len()
            && decoded_tail.is_empty()
            && rotated_frames.len() == source_frames.len()
            && rotated_tail.is_empty(),
        "MF7 rotation and decoded frames must cover the same six complete pictures"
    );
    let mut stats = Vec::with_capacity(6);
    for ((actual, expected), original) in
        decoded_frames.iter().zip(rotated_frames).zip(source_frames)
    {
        let mut max = 0;
        let mut sum = 0;
        let mut unrotated = 0;
        for ((&observed, &desired), &original) in actual.iter().zip(expected).zip(original) {
            let delta = observed.abs_diff(desired);
            max = max.max(delta);
            sum += usize::from(delta).pow(2);
            unrotated += usize::from(observed.abs_diff(original)).pow(2);
        }
        ensure!(
            max <= 54 && sum <= 40 * RAW_FRAME && unrotated > 40 * RAW_FRAME,
            "MF7 stable control did not match the independent clockwise pixel oracle"
        );
        stats.push(json!({"max_error":max,"squared_error":sum}));
    }
    Ok(
        json!({"expected_sha256":hash(&rotated),"decoded_sha256":hash(&actual),"frame_metrics":stats}),
    )
}

pub(super) fn observe(run: &Run<'_>) -> Result<Value> {
    let reference = registration(run, STABLE)?;
    ensure!(
        registration(run, CHANGED)? == reference,
        "MF7 twins have different held registration facts"
    );
    source_frames(run, STABLE, false)?;
    source_frames(run, CHANGED, true)?;
    let stable_packets = packets(run, STABLE)?;
    let changed_packets = packets(run, CHANGED)?;
    ensure!(
        stable_packets[..FIRST_EPOCH] == changed_packets[..FIRST_EPOCH]
            && stable_packets[FIRST_EPOCH] != changed_packets[FIRST_EPOCH],
        "MF7 coded packet prefix or transition identity is wrong"
    );
    let stable = render(run, STABLE, STABLE_RENDER, true)?;
    let changed = render(run, CHANGED, CHANGED_RENDER, true)?;
    let dropped = render(run, CHANGED, DROPPED_RENDER, false)?;
    let stable_count = output_frames(run, STABLE_RENDER, false)?;
    let changed_count = output_frames(run, CHANGED_RENDER, false)?;
    let dropped_count = output_frames(run, DROPPED_RENDER, true)?;
    Ok(json!({
        "source_frames_per_twin":FRAMES,"first_changed_frame":FIRST_EPOCH,"first_change_ms":tick(FIRST_EPOCH),
        "source_prefix_sha256":hash(&serde_json::to_vec(&stable_packets[..FIRST_EPOCH])?),
        "registration_stream_sha256":hash(&serde_json::to_vec(&reference["streams"])?),
        "stable":{"frames":stable_count,"diagnostics":diagnostics(&stable.stderr, false)?,"pixels":pixels(run)?},
        "changed":{"frames":changed_count,"diagnostics":diagnostics(&changed.stderr, true)?,"progress":progress(&changed.stdout)?},
        "old_drop_changed":{"frames":dropped_count,"omitted":FRAMES-dropped_count,"diagnostics":diagnostics(&dropped.stderr, false)?}
    }))
}
