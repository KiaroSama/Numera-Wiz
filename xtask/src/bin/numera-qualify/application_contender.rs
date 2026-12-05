//! Generate and verify a CPU fixture for a future packaged NVIDIA lifecycle observation.
use crate::windows::{hash_bytes, hash_file, run, write_report};
use anyhow::{Context, Result, ensure};
use nw_domain::capabilities::CapabilityReport;
use serde_json::{Value, json};
use std::{fs, path::Path};

const FIXTURE: &str = "application-contender-h264-720p.mkv";
const FRAMES: usize = 4_800;
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const RECIPE: &[&str] = &[
    "-hide_banner",
    "-nostdin",
    "-v",
    "error",
    "-xerror",
    "-n",
    "-filter_threads",
    "1",
    "-f",
    "lavfi",
    "-i",
    "testsrc2=size=1280x720:rate=24:duration=200",
    "-map",
    "0:v:0",
    "-an",
    "-frames:v",
    "4800",
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-threads",
    "2",
    "-b:v",
    "1500k",
    "-maxrate",
    "2200k",
    "-bufsize",
    "4400k",
    "-g",
    "48",
    "-bf",
    "0",
    "-vf",
    "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
    "-pix_fmt",
    "yuv420p",
    "-colorspace",
    "bt709",
    "-color_trc",
    "bt709",
    "-color_primaries",
    "bt709",
    "-color_range",
    "tv",
    "-map_metadata",
    "-1",
    "-fs",
    "65011712",
    "-f",
    "matroska",
    FIXTURE,
];
const PROBE: &[&str] = &[
    "-v",
    "error",
    "-show_packets",
    "-show_streams",
    "-show_entries",
    "stream=index,codec_type,codec_name,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries,r_frame_rate,time_base,start_pts:stream_tags=:stream_disposition=:packet=stream_index,pts",
    "-of",
    "json",
];

fn expected_stream() -> Value {
    json!({
        "index": 0, "codec_type": "video", "codec_name": "h264", "width": 1280, "height": 720,
        "pix_fmt": "yuv420p", "color_range": "tv", "color_space": "bt709", "color_transfer": "bt709",
        "color_primaries": "bt709", "r_frame_rate": "24/1", "time_base": "1/1000", "start_pts": 0,
    })
}

fn verify_clock(probe: &Value) -> Result<Value> {
    let packets = probe["packets"]
        .as_array()
        .context("Missing native contender packets")?;
    ensure!(
        packets.len() == FRAMES,
        "The contender packet count changed"
    );
    let mut timestamps = String::new();
    for (index, packet) in packets.iter().enumerate() {
        let expected_pts = (index * 1000 + 12) / 24;
        ensure!(
            packet["stream_index"] == 0 && packet["pts"].as_u64() == Some(expected_pts as u64),
            "The contender presentation clock differs from the fixed 24 fps source"
        );
        timestamps.push_str(&expected_pts.to_string());
        timestamps.push('\n');
    }
    Ok(json!({
        "packet_count": FRAMES, "first_pts": 0, "last_pts": 199958,
        "time_base": "1/1000", "packet_pts_sha256": hash_bytes(timestamps.as_bytes()),
    }))
}

pub(super) async fn prepare_optional(
    bin: &Path,
    root: Option<&Path>,
    candidate_sha256: &str,
    candidate: &Value,
    capabilities: &CapabilityReport,
) -> Result<Option<String>> {
    let Some(root) = root else { return Ok(None) };
    fs::create_dir(root)?;
    let root = root.canonicalize()?;
    prepare(bin, &root, candidate_sha256, candidate, capabilities)
        .await
        .map(Some)
}

async fn prepare(
    bin: &Path,
    root: &Path,
    candidate_sha256: &str,
    candidate: &Value,
    capabilities: &CapabilityReport,
) -> Result<String> {
    let input = root.join(FIXTURE);
    let input_name = input
        .to_str()
        .context("Contender fixture path is not UTF-8")?;
    let mut arguments = RECIPE
        .iter()
        .copied()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    *arguments
        .last_mut()
        .context("Missing contender destination")? = input_name.into();
    let ffmpeg = bin.join("ffmpeg.exe");
    let ffprobe = bin.join("ffprobe.exe");
    run(&ffmpeg, &arguments, 120, 8192).await?;
    let metadata = fs::symlink_metadata(&input)?;
    ensure!(
        metadata.is_file() && (1..MAX_BYTES).contains(&metadata.len()),
        "Invalid contender fixture size"
    );
    let identity = hash_file(&input)?;
    let mut arguments = PROBE.iter().copied().map(str::to_owned).collect::<Vec<_>>();
    arguments.push(input_name.into());
    let observed: Value =
        serde_json::from_slice(&run(&ffprobe, &arguments, 30, 1024 * 1024).await?)?;
    let expected_stream = expected_stream();
    ensure!(
        observed["streams"]
            .as_array()
            .is_some_and(|streams| streams.as_slice() == std::slice::from_ref(&expected_stream)),
        "The contender stream differs from the fixed native H.264 recipe"
    );
    let clock = verify_clock(&observed)?;
    ensure!(
        identity.0 == metadata.len()
            && hash_file(&input)? == identity
            && hash_file(&ffmpeg)?.1 == capabilities.ffmpeg.sha256
            && hash_file(&ffprobe)?.1 == capabilities.ffprobe.sha256,
        "The contender source or its candidate media component changed during preparation"
    );
    let recipe_sha256 = hash_bytes(&serde_json::to_vec(RECIPE)?);
    let manifest = root.join("owner-application-fixtures.json");
    write_report(
        &manifest,
        &json!({
            "schema_version": 1,
            "scope": "hosted_cpu_prepared_packaged_nvenc_contender",
            "source_sha": candidate["source_sha"], "candidate_sha256": candidate_sha256,
            "application_sha256": candidate["owner_target"]["application_sha256"],
            "profile_sha256": candidate["owner_target"]["profile_sha256"],
            "hardware_exercised": false,
            "fixture": {
                "id": "application_nvenc_contender_h264_720p", "filename": FIXTURE,
                "encoded": {"bytes": identity.0, "sha256": identity.1}, "recipe_sha256": recipe_sha256,
                "ffmpeg_sha256": capabilities.ffmpeg.sha256, "ffprobe_sha256": capabilities.ffprobe.sha256,
                "stream": expected_stream, "clock": clock,
            },
        }),
    )?;
    Ok(hash_file(&manifest)?.1)
}

pub(super) struct Contender {
    pub(super) path: std::path::PathBuf,
    pub(super) sha256: String,
    pub(super) manifest_sha256: String,
}

pub(super) fn authenticate(
    root: &Path,
    expected_manifest: &str,
    candidate_sha256: &str,
    candidate: &Value,
    capabilities: &CapabilityReport,
) -> Result<Contender> {
    let root = root.canonicalize()?;
    let bytes = crate::windows::read_document(&root.join("owner-application-fixtures.json"))?;
    let manifest_sha256 = hash_bytes(&bytes);
    ensure!(
        bytes.len() <= 16 * 1024 && manifest_sha256 == expected_manifest,
        "The contender manifest differs from the authenticated bundle"
    );
    let document: Value = serde_json::from_slice(&bytes)?;
    let fixture = &document["fixture"];
    let mut timestamps = (0..FRAMES)
        .map(|index| ((index * 1000 + 12) / 24).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    timestamps.push('\n');
    ensure!(
        document["schema_version"] == 1
            && document["scope"] == "hosted_cpu_prepared_packaged_nvenc_contender"
            && document["hardware_exercised"] == false
            && document["source_sha"] == candidate["source_sha"]
            && document["candidate_sha256"] == candidate_sha256
            && document["application_sha256"] == candidate["owner_target"]["application_sha256"]
            && document["profile_sha256"] == candidate["owner_target"]["profile_sha256"]
            && fixture["id"] == "application_nvenc_contender_h264_720p"
            && fixture["filename"] == FIXTURE
            && fixture["recipe_sha256"] == hash_bytes(&serde_json::to_vec(RECIPE)?)
            && fixture["ffmpeg_sha256"] == capabilities.ffmpeg.sha256
            && fixture["ffprobe_sha256"] == capabilities.ffprobe.sha256
            && fixture["stream"] == expected_stream()
            && fixture["clock"]
                == json!({
                    "packet_count": FRAMES, "first_pts": 0, "last_pts": 199958, "time_base": "1/1000",
                    "packet_pts_sha256": hash_bytes(timestamps.as_bytes()),
                }),
        "The retained contender is outside the exact candidate fixture scope"
    );
    let path = root.join(FIXTURE);
    let byte_count = fs::symlink_metadata(&path)?.len();
    ensure!(
        (1..=62 * 1024 * 1024).contains(&byte_count) && fixture["encoded"]["bytes"] == byte_count,
        "The contender exceeds its authenticated size"
    );
    let (bytes, sha256) = hash_file(&path)?;
    ensure!(
        bytes == byte_count && fixture["encoded"]["sha256"] == sha256,
        "The contender bytes differ from the prepared fixture"
    );
    Ok(Contender {
        path,
        sha256,
        manifest_sha256,
    })
}
