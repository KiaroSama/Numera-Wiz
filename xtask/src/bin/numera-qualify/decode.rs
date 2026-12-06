//! Fixed NVDEC/CPU decode comparison and native application admission checks.
pub(super) use crate::preflight_contract::{HEIGHT, WIDTH};
use crate::{
    owner_case_inputs::{
        COMPACT_PRODUCT_SUMMARY, PRODUCT_SUMMARY_EPOCH, av1_review, hevc_main8_review,
        hevc_main10_review, lifecycle_review,
    },
    preflight_contract::{DECODE_CASES, FRAMES},
    windows::{hash_bytes, hash_file, read_document, run, run_app},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{avc_export::H264Profile, preview::nvdec};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[path = "decode/av1_cpu_control.rs"]
mod av1_cpu_control;
#[path = "decode/caption_parity.rs"]
pub(super) mod caption_parity;
#[path = "decode/codec_owner.rs"]
pub(super) mod codec_owner;
#[path = "decode/cuda_filter.rs"]
mod cuda_filter;
#[path = "decode/hevc_cpu_control.rs"]
mod hevc_cpu_control;

const FILE_LIMIT: u64 = 1024 * 1024;
const VIDEO_SOURCE: &str = "testsrc2=size=256x256:rate=24:duration=1";

struct Case {
    id: &'static str,
    codec: &'static str,
    encoder: &'static str,
    cpu_decoder: &'static str,
    depth: usize,
}

const CASES: [Case; 5] = [
    Case {
        id: DECODE_CASES[0].0,
        codec: DECODE_CASES[0].1,
        encoder: "libx264",
        cpu_decoder: "h264",
        depth: DECODE_CASES[0].2,
    },
    Case {
        id: DECODE_CASES[1].0,
        codec: DECODE_CASES[1].1,
        encoder: "libx265",
        cpu_decoder: "hevc",
        depth: DECODE_CASES[1].2,
    },
    Case {
        id: DECODE_CASES[2].0,
        codec: DECODE_CASES[2].1,
        encoder: "libx265",
        cpu_decoder: "hevc",
        depth: DECODE_CASES[2].2,
    },
    Case {
        id: DECODE_CASES[3].0,
        codec: DECODE_CASES[3].1,
        encoder: "libsvtav1",
        cpu_decoder: "libdav1d",
        depth: DECODE_CASES[3].2,
    },
    Case {
        id: DECODE_CASES[4].0,
        codec: DECODE_CASES[4].1,
        encoder: "libsvtav1",
        cpu_decoder: "libdav1d",
        depth: DECODE_CASES[4].2,
    },
];

impl Case {
    fn path(&self, root: &Path) -> PathBuf {
        root.join(format!("{}.mkv", self.id))
    }
    fn planar(&self) -> &'static str {
        match self.depth {
            8 => "yuv420p",
            _ => "yuv420p10le",
        }
    }
    fn download_filter(&self) -> &'static str {
        match self.depth {
            8 => "hwdownload,format=nv12,format=yuv420p",
            _ => "hwdownload,format=p010le,format=yuv420p10le",
        }
    }
    fn byte_count(&self) -> usize {
        WIDTH * HEIGHT * 3 / 2 * FRAMES * self.depth.div_ceil(8)
    }
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str().context("Fixture path must use UTF-8")
}

fn identity(path: &Path) -> Result<Value> {
    let (bytes, digest) = hash_file(path)?;
    ensure!(bytes <= FILE_LIMIT, "Decode fixture exceeds its size bound");
    Ok(json!({"bytes": bytes, "sha256": digest}))
}

async fn probe(ffprobe: &Path, input: &Path, case: &Case, frames: usize) -> Result<Value> {
    let args = [
        "-v", "error", "-count_packets", "-show_entries",
        "stream=codec_name,codec_type,profile,width,height,pix_fmt,field_order,avg_frame_rate,nb_read_packets,color_range,color_space,color_transfer,color_primaries,mime_codec_string",
        "-of", "json", "-i", path_text(input)?,
    ].map(String::from);
    let probe: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 16 * 1024).await?)?;
    let streams = probe["streams"]
        .as_array()
        .context("Fixture stream inventory missing")?;
    ensure!(streams.len() == 1, "Fixture must contain one video stream");
    let stream = &streams[0];
    let packet_count = frames.to_string();
    let preview_profile = match case.id {
        "hevc_8bit" => Some(nvdec::Profile::HevcMainMatroska),
        "hevc_10bit" => Some(nvdec::Profile::HevcMain10Matroska),
        "av1_8bit" => Some(nvdec::Profile::Av1MainMatroska),
        "av1_10bit" => Some(nvdec::Profile::Av1Main10Matroska),
        _ => None,
    };
    ensure!(
        stream["codec_name"] == case.codec
            && stream["codec_type"] == "video"
            && stream["width"] == WIDTH
            && stream["height"] == HEIGHT
            && stream["pix_fmt"] == case.planar()
            && stream["avg_frame_rate"] == "24/1"
            && stream["nb_read_packets"].as_str() == Some(packet_count.as_str())
            && stream["color_range"] == "tv"
            && stream["color_space"] == "bt709"
            && stream["color_transfer"] == "bt709"
            && stream["color_primaries"] == "bt709"
            && preview_profile.is_none_or(|profile| {
                profile.accepts_probe_details(stream) && stream["field_order"] == "progressive"
            }),
        "Fixture codec, bit depth, packet count, cadence or color metadata differs"
    );
    let mut retained = stream.clone();
    let detail = retained.as_object_mut().context("Fixture stream object")?;
    detail.remove("field_order");
    detail.remove("mime_codec_string");
    Ok(retained)
}

#[derive(Clone, Copy)]
enum PathKind {
    Cpu,
    Cuda,
    CpuWithCudaFilter,
}

fn decode_args(case: &Case, input: &Path, path: PathKind) -> Result<Vec<String>> {
    if matches!(path, PathKind::Cuda) {
        return Ok(crate::preflight_contract::cuda_decode_args(
            case.codec,
            case.depth,
            path_text(input)?,
        ));
    }
    let mut args = vec![
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
    ];
    args.extend(["-hwaccel", "none"]);
    let decoder = case.cpu_decoder;
    args.extend([
        "-threads",
        "2",
        "-c:v",
        decoder,
        "-i",
        path_text(input)?,
        "-map",
        "0:v:0",
        "-an",
    ]);
    if !matches!(path, PathKind::Cpu) {
        args.extend(["-vf", case.download_filter()]);
    }
    args.extend([
        "-frames:v",
        "6",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        case.planar(),
        "-threads",
        "1",
        "-c:v",
        "rawvideo",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    Ok(args.into_iter().map(String::from).collect())
}

async fn decode(ffmpeg: &Path, case: &Case, input: &Path, path: PathKind) -> Result<Vec<u8>> {
    let args = decode_args(case, input, path)?;
    let frames = run(ffmpeg, &args, 30, case.byte_count()).await?;
    ensure!(
        frames.len() == case.byte_count(),
        "Decoded frame count or pixel layout differs"
    );
    Ok(frames)
}

pub(super) fn h264_fixture(root: &Path) -> PathBuf {
    CASES[0].path(root)
}

pub(super) async fn h264_stream(ffprobe: &Path, input: &Path, frames: usize) -> Result<Value> {
    let stream = probe(ffprobe, input, &CASES[0], frames).await?;
    ensure!(
        H264Profile::from_probe(&stream["profile"]) == Some(H264Profile::High),
        "GPU output did not use the reviewed H.264 High profile"
    );
    Ok(stream)
}

pub(super) async fn h264_pixels(ffmpeg: &Path, input: &Path) -> Result<Vec<u8>> {
    decode(ffmpeg, &CASES[0], input, PathKind::Cpu).await
}

async fn reject_software_surface(ffmpeg: &Path, case: &Case, input: &Path) -> Result<()> {
    let args = decode_args(case, input, PathKind::CpuWithCudaFilter)?;
    let failure = nw_platform::process::run(
        ffmpeg,
        &args,
        Duration::from_secs(20),
        case.byte_count(),
        CancellationToken::new(),
    )
    .await
    .err()
    .context("Software decoder unexpectedly met CUDA-only filter policy")?;
    ensure!(
        failure.code == "PROCESS_FAILED"
            && (failure
                .message
                .contains("Impossible to convert between the formats")
                || failure
                    .message
                    .contains("input must have a hardware frame reference")),
        "Software negative control failed outside the CUDA-only filter boundary"
    );
    Ok(())
}

pub(super) async fn prepare(
    ffmpeg: &Path,
    ffprobe: &Path,
    output: &Path,
    candidate: &str,
    contender_manifest: Option<&str>,
    admission: (&crate::windows::Candidate, &Path),
) -> Result<()> {
    let mut fixtures = Vec::with_capacity(CASES.len());
    let mut hevc_main8_proof = None;
    let mut hevc_main10_proof = None;
    let mut av1_proofs = av1_review::CONTROLS.map(|_| None);
    for case in &CASES {
        let input = case.path(output);
        let mut args = vec![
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
            VIDEO_SOURCE,
            "-an",
            "-frames:v",
            "6",
            "-c:v",
            case.encoder,
            "-threads",
            "2",
            "-pix_fmt",
            case.planar(),
            "-colorspace",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_range",
            "tv",
        ];
        match case.encoder {
            "libsvtav1" => args.extend([
                "-preset",
                "12",
                "-vf",
                "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
                "-svtav1-params",
                "lp=1",
            ]),
            "libx264" => args.extend([
                "-preset",
                "ultrafast",
                "-vf",
                "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
                "-x264-params",
                "colorprim=bt709:transfer=bt709:colormatrix=bt709",
            ]),
            "libx265" => args.extend([
                "-preset",
                "ultrafast",
                "-vf",
                "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
                "-x265-params",
                "colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited",
            ]),
            _ => anyhow::bail!("Unexpected synthetic fixture encoder"),
        }
        args.push(path_text(&input)?);
        let args = args.into_iter().map(String::from).collect::<Vec<_>>();
        run(ffmpeg, &args, 60, 8192).await?;
        let stream = probe(ffprobe, &input, case, FRAMES).await?;
        let reference = decode(ffmpeg, case, &input, PathKind::Cpu).await?;
        let fixture = json!({
            "id": case.id, "encoded": identity(&input)?, "stream": stream,
            "cpu_reference_sha256": hash_bytes(&reference), "decoded_bytes": reference.len()
        });
        let control = match case.id {
            id if id == CASES[0].id => {
                Some((hevc_cpu_control::Control::Main8, &mut hevc_main8_proof))
            }
            hevc_main10_review::FIXTURE => {
                Some((hevc_cpu_control::Control::Main10, &mut hevc_main10_proof))
            }
            _ => None,
        };
        if let Some((profile, proof)) = control {
            *proof = Some(
                hevc_cpu_control::prepare(
                    profile, ffmpeg, ffprobe, &input, &fixture, &reference, output,
                )
                .await?,
            );
        }
        for (control, proof) in av1_review::CONTROLS.into_iter().zip(&mut av1_proofs) {
            if case.id == control.fixture {
                *proof = Some(
                    av1_cpu_control::prepare(
                        control, ffmpeg, ffprobe, case, &input, &fixture, &reference,
                    )
                    .await?,
                );
            }
        }
        fixtures.push(fixture);
    }
    let mut manifest =
        json!({"schema_version": 1, "candidate_sha256": candidate, "fixtures": fixtures});
    manifest[hevc_main8_review::CORPUS_FIELD] =
        hevc_main8_proof.context("Missing candidate HEVC Main 8-bit CPU control")?;
    manifest[hevc_main10_review::CORPUS_FIELD] =
        hevc_main10_proof.context("Missing candidate HEVC Main10 CPU control")?;
    manifest[hevc_main8_review::PRODUCT_EPOCH] = json!(hevc_main8_review::PRODUCT_VERSION);
    manifest[hevc_main10_review::PRODUCT_EPOCH] = json!(hevc_main10_review::PRODUCT_VERSION);
    manifest[PRODUCT_SUMMARY_EPOCH] = json!(COMPACT_PRODUCT_SUMMARY);
    for (control, proof) in av1_review::CONTROLS.into_iter().zip(av1_proofs) {
        manifest[control.corpus_field] = proof.context("Missing the candidate AV1 CPU mirror")?;
        manifest[control.product_epoch] = json!(av1_review::PRODUCT_VERSION);
    }
    if let Some(contender_manifest) = contender_manifest {
        manifest[lifecycle_review::CORPUS_FIELD] =
            lifecycle_review::corpus_record(contender_manifest)?;
    }
    if let Some(observed) =
        caption_parity::prepare(ffmpeg, ffprobe, output, candidate, admission, &manifest).await?
    {
        manifest[crate::owner_case_inputs::caption_parity::CORPUS_FIELD] = observed;
    }
    if let Some(observed) =
        cuda_filter::prepare(ffmpeg, ffprobe, output, candidate, admission).await?
    {
        manifest[crate::owner_case_inputs::cuda_filter::CORPUS_FIELD] = observed;
    }
    fs::write(
        output.join("decode-fixtures.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}

pub(super) fn load_fixtures(root: &Path, candidate: &str, expected: &str) -> Result<Vec<Value>> {
    let bytes = read_document(&root.join("decode-fixtures.json"))?;
    ensure!(
        hash_bytes(&bytes) == expected,
        "Decode corpus manifest checksum mismatch"
    );
    let manifest: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        manifest["schema_version"] == 1 && manifest["candidate_sha256"] == candidate,
        "Decode corpus belongs to a different candidate"
    );
    let rows = manifest["fixtures"]
        .as_array()
        .context("Missing decode fixtures")?;
    ensure!(rows.len() == CASES.len(), "Unexpected decode fixture count");
    for (case, fixture) in CASES.iter().zip(rows) {
        let input = case.path(root);
        ensure!(
            fixture["id"] == case.id
                && fixture["encoded"] == identity(&input)?
                && fixture["decoded_bytes"] == case.byte_count(),
            "Fixture does not match the identified case or encoded digest"
        );
    }
    Ok(rows.clone())
}

async fn high_depth_first_frame(ffmpeg: &Path, case: &Case, input: &Path) -> Result<String> {
    let filter = concat!(
        "trim=start_frame=0:end_frame=1,setpts=PTS-STARTPTS,",
        "scale=160:90:force_original_aspect_ratio=decrease:force_divisible_by=2:reset_sar=1,",
        "pad=160:90:(ow-iw)/2:(oh-ih)/2:black,format=rgba",
    );
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-hwaccel",
        "none",
        "-threads",
        "2",
        "-c:v",
        case.cpu_decoder,
        "-i",
        path_text(input)?,
        "-map",
        "0:v:0",
        "-an",
        "-vf",
        filter,
        "-frames:v",
        "1",
        "-fps_mode",
        "passthrough",
        "-c:v",
        "rawvideo",
        "-threads",
        "1",
        "-pix_fmt",
        "rgba",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(String::from);
    let rgba = run(ffmpeg, &args, 20, nw_domain::preview::RGBA_BYTES).await?;
    ensure!(
        rgba.len() == nw_domain::preview::RGBA_BYTES,
        "Independent Main 10 software preview returned incomplete RGBA"
    );
    Ok(hash_bytes(&rgba))
}

async fn check_native_boundaries(
    app: &Path,
    state: &Path,
    case: &Case,
    input: &Path,
    scope: &str,
    expected: &Value,
) -> Result<String> {
    let registered = run_app(
        app,
        state,
        &[
            "assets",
            "register",
            path_text(input)?,
            "--replay-scope",
            scope,
            "--idempotency-key",
            case.id,
        ],
    )
    .await?;
    let streams = &registered["probe"]["streams"];
    let stream = &streams[0];
    ensure!(
        registered["identity"]["sha256"] == *expected
            && stream["codec"] == case.codec
            && stream["kind"] == "video"
            && stream["index"] == 0
            && streams.as_array().is_some_and(|streams| streams.len() == 1),
        "Native source admission returned a different fixture or video codec"
    );
    let id = registered["id"]
        .as_str()
        .context("Missing registered asset ID")?;
    let preview = run_app(
        app,
        state,
        &[
            "media",
            "preview-frame",
            "--asset",
            id,
            "--stream",
            "0",
            "--frame",
            "0",
        ],
    )
    .await?;
    let bytes = STANDARD.decode(
        preview["rgba_base64"]
            .as_str()
            .context("Missing native preview pixels")?,
    )?;
    let width = nw_domain::preview::WIDTH;
    let height = nw_domain::preview::HEIGHT;
    ensure!(
        preview["asset_id"] == id
            && preview["source_sha256"] == *expected
            && preview["stream_index"] == 0
            && preview["frame"] == 0
            && preview["width"] == width
            && preview["height"] == height
            && bytes.len() == width * height * 4,
        "Native preview differs from the registered fixture or expected output geometry"
    );
    let pixels = bytes.as_chunks::<4>().0;
    let first_row = pixels.iter().take(width);
    ensure!(
        first_row
            .clone()
            .take(10)
            .all(|pixel| *pixel == [0, 0, 0, 255])
            && first_row
                .skip(width - 10)
                .all(|pixel| *pixel == [0, 0, 0, 255])
            && pixels.iter().all(|pixel| pixel[3] == 255)
            && pixels.iter().any(|pixel| pixel[0].abs_diff(pixel[1]) >= 16),
        "Native square fixture is missing opaque padding or colored test pixels"
    );
    Ok(hash_bytes(&bytes))
}

pub(super) struct Runtime<'a> {
    pub app: &'a Path,
    pub state: &'a Path,
    pub ffmpeg: &'a Path,
    pub ffprobe: &'a Path,
}

pub(super) async fn exercise(
    runtime: Runtime<'_>,
    root: &Path,
    fixtures: &[Value],
) -> Result<Vec<Value>> {
    let scope = run_app(
        runtime.app,
        runtime.state,
        &["access", "replay-scope", "create", "--json"],
    )
    .await?;
    let scope = scope["replay_scope"]
        .as_str()
        .context("Missing qualification replay scope")?;
    let mut outcomes = Vec::with_capacity(CASES.len());
    for (case, fixture) in CASES.iter().zip(fixtures) {
        let started = Instant::now();
        let input = case.path(root);
        let mut attempted_cuda = false;
        let result: Result<Value> = async {
            let stream = probe(runtime.ffprobe, &input, case, FRAMES).await?;
            ensure!(
                fixture["stream"] == stream,
                "Fixture stream metadata changed"
            );
            let preview = check_native_boundaries(
                runtime.app,
                runtime.state,
                case,
                &input,
                scope,
                &fixture["encoded"]["sha256"],
            )
            .await?;
            if case.depth == 10 {
                ensure!(
                    preview == high_depth_first_frame(runtime.ffmpeg, case, &input).await?,
                    "Main 10 application pixels differ from the direct component first frame"
                );
            }
            let reference = decode(runtime.ffmpeg, case, &input, PathKind::Cpu).await?;
            let reference_digest = hash_bytes(&reference);
            ensure!(
                fixture["cpu_reference_sha256"] == reference_digest,
                "CPU reference changed"
            );
            reject_software_surface(runtime.ffmpeg, case, &input).await?;
            attempted_cuda = true;
            let native = decode(runtime.ffmpeg, case, &input, PathKind::Cuda).await?;
            let native_digest = hash_bytes(&native);
            ensure!(
                native == reference,
                "CUDA NVDEC frame digest {native_digest} differs from CPU reference {reference_digest}"
            );
            let plan = decode_args(case, Path::new("<verified-fixture>"), PathKind::Cuda)?;
            Ok(json!({
                "status": "supported_and_passed", "codec": case.codec, "bit_depth": case.depth,
                "stream": stream, "native_preview_rgba_sha256": preview,
                "cpu_reference_sha256": reference_digest, "cuda_frame_sha256": native_digest,
                "decoded_bytes": native.len(), "software_surface_rejected": true,
                "cuda_command_plan_sha256": hash_bytes(&serde_json::to_vec(&plan)?)
            }))
        }
        .await;
        let mut observation = result.unwrap_or_else(|error| {
            let status = if attempted_cuda {
                "supported_but_failed"
            } else {
                "not_run"
            };
            eprintln!("Decode preflight {}: {error:#}", case.id);
            let reason = if attempted_cuda {
                "CUDA decoding failed or returned different frame bytes"
            } else {
                "The candidate admission or independent CPU reference did not pass"
            };
            json!({"status": status, "reason": reason})
        });
        observation["id"] = json!(case.id);
        observation["fixture_sha256"] = fixture["encoded"]["sha256"].clone();
        observation["elapsed_ms"] = json!(started.elapsed().as_millis());
        outcomes.push(observation);
    }
    Ok(outcomes)
}
