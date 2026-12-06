//! Candidate-side CPU observation for a future device-bound caption parity case.
use super::{CASES, h264_fixture, h264_pixels, h264_stream, path_text};
use crate::{
    compute::{owner_outcome, string as field},
    overlap::closure_receipt,
    owner_case_inputs::caption_parity::{
        CUE, FILTER, FONT_SHA256, PREPARATION_SCOPE, TICKS_MS, cpu_settings, self_check,
        validate_cpu_argv, validate_pixel_rows,
    },
    preflight_contract::{FRAMES, HEIGHT, WIDTH},
    windows::{Candidate, hash_bytes, hash_file, run, run_app},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest,
    records::JobState,
    subtitle_burn::Quality,
    views::{JobView, PlanReview},
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{env, path::Path};

#[path = "caption_parity/owner.rs"]
mod owner;
pub(crate) use owner::record as record_owner;

const LUMA_BYTES: usize = WIDTH * HEIGHT;
const FRAME_BYTES: usize = LUMA_BYTES * 3 / 2;
const STRONG_LUMA_DELTA: u8 = 32;
const MAX_INACTIVE_STRONG_SAMPLES: usize = 8;
const WORKFLOW: &str = "KiaroSama/Numera-Wiz/.github/workflows/candidate.yml@refs/heads/main";

pub(super) fn protected_run(candidate: &Candidate) -> Result<bool> {
    if ![
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REPOSITORY", "KiaroSama/Numera-Wiz"),
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF", "refs/heads/main"),
        ("GITHUB_ACTOR", "KiaroSama"),
        ("GITHUB_TRIGGERING_ACTOR", "KiaroSama"),
        ("GITHUB_JOB", "owner-preflight-bundle"),
        ("GITHUB_WORKFLOW_REF", WORKFLOW),
    ]
    .into_iter()
    .all(|(key, expected)| env::var(key).as_deref() == Ok(expected))
    {
        return Ok(false);
    }
    ensure!(
        field(&candidate.manifest, "source_sha")? == env::var("GITHUB_SHA")?,
        "Caption fixture source differs from the protected candidate run"
    );
    Ok(true)
}

struct Export {
    plan: String,
    argv: Vec<String>,
    encoded: (u64, String),
}

struct Observation<'a> {
    app: &'a Path,
    root: &'a Path,
    work: &'a Path,
    original: &'a Path,
    cue: &'a Path,
    ffmpeg: &'a Path,
    ffprobe: &'a Path,
    font: &'a Path,
}

impl Observation<'_> {
    async fn call(&self, command: &[&str]) -> Result<Value> {
        run_app(self.app, self.root, command).await
    }

    async fn register(&self, scope: &str, path: &Path, key: &str, digest: &str) -> Result<String> {
        let row = self
            .call(&[
                "assets",
                "register",
                path_text(path)?,
                "--replay-scope",
                scope,
                "--idempotency-key",
                key,
            ])
            .await?;
        ensure!(
            row["identity"]["sha256"] == digest,
            "Registered caption input differs from its fixed source"
        );
        Ok(field(&row, "id")?.to_owned())
    }

    async fn export(
        &self,
        fixture: &str,
        ffmpeg: &str,
        ffprobe: &str,
        output: &Path,
    ) -> Result<Export> {
        let scope = self
            .call(&["access", "replay-scope", "create", "--json"])
            .await?;
        let scope = field(&scope, "replay_scope")?;
        let video = self
            .register(scope, self.original, "caption-fixed-source", fixture)
            .await?;
        let cue = self
            .register(scope, self.cue, "caption-fixed-cue", &hash_bytes(CUE))
            .await?;
        let mut request = cpu_settings();
        request["asset_id"] = json!(video);
        request["output"] = json!(path_text(output)?);
        request["subtitle"] = json!({"kind":"external","asset_id":cue});
        let document = self.work.join("caption-cpu-request.json");
        write_private(&document, &serde_json::to_vec(&request)?, false)?;
        let planned = self
            .call(&["media", "burn-subtitles", "--file", path_text(&document)?])
            .await?;
        let review: PlanReview = serde_json::from_value(
            self.call(&["plans", "inspect", field(&planned, "id")?])
                .await?,
        )?;
        let burn = review
            .subtitle_burn
            .as_ref()
            .context("Caption plan omitted its review")?;
        let argv = review
            .argv_template
            .as_ref()
            .context("Caption plan omitted its fixed arguments")?;
        validate_cpu_argv(argv)?;
        ensure!(
            planned["id"] == review.id
                && planned["hash"] == review.hash
                && review.source.id == video
                && review.source_sha256 == fixture
                && review.ffmpeg.sha256 == ffmpeg
                && review.ffprobe.sha256 == ffprobe
                && review.nvidia_binding.is_none()
                && review.output_path.as_deref() == Some(path_text(output)?)
                && burn.quality == Quality::H264CpuCrf18
                && burn.video_stream == 0
                && burn.embedded_subtitle_stream.is_none()
                && burn.external_subtitle_asset.as_deref() == Some(cue.as_str())
                && burn.font_sha256 == FONT_SHA256,
            "Caption review crossed the fixed input, encoder, or output boundary"
        );
        let accepted = self
            .call(&[
                "jobs",
                "submit",
                "--plan",
                &review.id,
                "--plan-hash",
                &review.hash,
                "--replay-scope",
                scope,
                "--idempotency-key",
                "caption-fixed-cpu-export",
            ])
            .await?;
        let id = field(&accepted, "job_id")?;
        let job: JobView = serde_json::from_value(
            self.call(&["jobs", "wait", id, "--timeout-seconds", "45"])
                .await?,
        )?;
        let native = job
            .prepared_stages
            .as_deref()
            .and_then(|stages| stages.first())
            .context("Caption job omitted its observed encoder stage")?;
        ensure!(
            native.len() == argv.len()
                && argv
                    .iter()
                    .zip(native)
                    .all(|(before, after)| match before.as_str() {
                        FILTER =>
                            after.starts_with("subtitles=filename=")
                                && after.ends_with(":wrap_unicode=1"),
                        "@owned_staging@" => after != before && after.ends_with(".mkv"),
                        _ => before == after,
                    }),
            "The actual CPU caption arguments differed from the reviewed encoder stage"
        );
        let resource = format!("job-{id}");
        let manifest: ArtifactManifest = serde_json::from_value(
            self.call(&["artifacts", "manifest", "--artifact-id", &resource])
                .await?,
        )?;
        let encoded = bounded_identity(output)?;
        ensure!(
            job.id == id
                && job.state == JobState::Succeeded
                && job.error.is_none()
                && job.native_nvidia_closure.is_none()
                && job.plan.id == review.id
                && job.plan.hash == review.hash
                && job
                    .artifact
                    .as_ref()
                    .is_some_and(|artifact| artifact.sha256 == encoded.1)
                && manifest.artifact_id == resource
                && manifest.job_id == id
                && manifest.plan_id == review.id
                && manifest.sha256 == encoded.1
                && manifest.encoded_byte_count.parse::<u64>()? == encoded.0,
            "Caption CPU output does not identify the exact settled verified job"
        );
        Ok(Export {
            plan: review.hash,
            argv: argv.clone(),
            encoded,
        })
    }

    async fn observe(&self, corpus: &Value) -> Result<Value> {
        let encoded = bounded_identity(self.original)?;
        let fixture = &corpus["fixtures"][0];
        ensure!(
            fixture["id"] == CASES[0].id
                && fixture["encoded"] == json!({"bytes":encoded.0,"sha256":encoded.1})
                && hash_file(self.cue)?.1 == hash_bytes(CUE)
                && hash_file(&self.font.join("DejaVuSans.ttf"))?.1 == FONT_SHA256,
            "Fixed caption source, cue or packaged font differs"
        );
        let ffmpeg = hash_file(self.ffmpeg)?;
        let ffprobe = hash_file(self.ffprobe)?;
        let original = h264_pixels(self.ffmpeg, self.original).await?;
        let reference = self.composited().await?;
        let output = self.work.join("caption-cpu.mkv");
        let export = self
            .export(&encoded.1, &ffmpeg.1, &ffprobe.1, &output)
            .await?;
        let decoded = h264_pixels(self.ffmpeg, &output).await?;
        let pixels = observe_pixels(&original, &reference, &decoded)?;
        let source_ticks = timestamps(self.ffprobe, self.original).await?;
        let ticks = timestamps(self.ffprobe, &output).await?;
        ensure!(
            source_ticks == TICKS_MS
                && ticks == source_ticks
                && hash_bytes(&original) == fixture["cpu_reference_sha256"]
                && bounded_identity(self.original)? == encoded
                && bounded_identity(&output)? == export.encoded
                && hash_file(self.ffmpeg)? == ffmpeg
                && hash_file(self.ffprobe)? == ffprobe
                && hash_file(self.cue)?.1 == hash_bytes(CUE)
                && hash_file(&self.font.join("DejaVuSans.ttf"))?.1 == FONT_SHA256,
            "Caption source clock, output clock or closed package inputs changed"
        );
        h264_stream(self.ffprobe, &output, FRAMES).await?;
        Ok(json!({
            "schema_version":1, "scope":PREPARATION_SCOPE,
            "ffmpeg_sha256":ffmpeg.1, "ffprobe_sha256":ffprobe.1,
            "font_sha256":FONT_SHA256, "cue_sha256":hash_bytes(CUE), "fixture_sha256":encoded.1,
            "decoded_source_sha256":hash_bytes(&original), "composited_sha256":hash_bytes(&reference),
            "cpu_readback_sha256":hash_bytes(&decoded), "cpu_plan_sha256":export.plan,
            "cpu_output_sha256":export.encoded.1, "cpu_output_bytes":export.encoded.0, "cpu_argv":export.argv,
            "cpu_native_arguments_verified":true,
            "ticks_ms":ticks, "pixels":pixels,
            "device_bound_plan_pending":true, "release_qualified":false,
        }))
    }

    async fn composited(&self) -> Result<Vec<u8>> {
        let cue = escaped_option(path_text(self.cue)?);
        let font = escaped_option(path_text(self.font)?);
        let style = escaped_option("FontName=DejaVu Sans,Encoding=-1");
        let filter =
            format!("subtitles=filename={cue}:fontsdir={font}:force_style={style}:wrap_unicode=1");
        let args = [
            "-v",
            "error",
            "-nostdin",
            "-xerror",
            "-filter_threads",
            "1",
            "-hwaccel",
            "none",
            "-threads",
            "2",
            "-c:v",
            "h264",
            "-noautorotate",
            "-i",
            path_text(self.original)?,
            "-map",
            "0:v:0",
            "-vf",
            &filter,
            "-threads:v",
            "1",
            "-frames:v",
            "6",
            "-an",
            "-sn",
            "-dn",
            "-pix_fmt",
            "yuv420p",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned);
        run(self.ffmpeg, &args, 30, CASES[0].byte_count()).await
    }
}

fn observe_pixels(original: &[u8], reference: &[u8], actual: &[u8]) -> Result<Value> {
    ensure!(
        [original, reference, actual]
            .iter()
            .all(|bytes| bytes.len() == FRAME_BYTES * TICKS_MS.len()),
        "Caption reference is not the complete six-frame planar picture"
    );
    let (original, _) = original.as_chunks::<FRAME_BYTES>();
    let (reference, _) = reference.as_chunks::<FRAME_BYTES>();
    let (actual, _) = actual.as_chunks::<FRAME_BYTES>();
    let mut cue_mask = vec![false; LUMA_BYTES];
    for (original, reference) in original.iter().zip(reference) {
        for (selected, (original, reference)) in
            cue_mask.iter_mut().zip(original.iter().zip(reference))
        {
            *selected |= original.abs_diff(*reference) >= STRONG_LUMA_DELTA;
        }
    }
    let mut measurements = Vec::new();
    for (index, ((original, reference), actual)) in
        original.iter().zip(reference).zip(actual).enumerate()
    {
        let mut active = 0;
        let mut matching = 0;
        for p in 0..LUMA_BYTES {
            if original[p].abs_diff(reference[p]) >= STRONG_LUMA_DELTA {
                active += 1;
                if actual[p].abs_diff(reference[p]) <= 28 && actual[p].abs_diff(original[p]) >= 20 {
                    matching += 1;
                }
            }
        }
        if active == 0 {
            let residual = cue_mask
                .iter()
                .zip(actual.iter().zip(reference))
                .filter(|(selected, (actual, reference))| {
                    **selected && actual.abs_diff(**reference) >= STRONG_LUMA_DELTA
                })
                .count();
            ensure!(
                residual <= MAX_INACTIVE_STRONG_SAMPLES,
                "Caption output retains strong glyph samples outside the fixed cue window"
            );
        }
        let squared = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2))
            .sum::<u64>();
        measurements.push(json!({
            "frame":index, "active_luma_samples":active, "matching_luma_samples":matching,
            "mse_milli":(squared * 1000).div_ceil(FRAME_BYTES as u64),
        }));
    }
    let rows = json!(measurements);
    validate_pixel_rows(&rows)?;
    Ok(rows)
}

fn bounded_identity(path: &Path) -> Result<(u64, String)> {
    ensure!(
        (1..=1024 * 1024).contains(&path.metadata()?.len()),
        "Caption fixture or output exceeds its byte envelope"
    );
    hash_file(path)
}

fn escaped_option(value: &str) -> String {
    fn escape(value: &str, specials: &str) -> String {
        let mut result = String::with_capacity(value.len());
        for c in value.chars() {
            if specials.contains(c) {
                result.push('\\');
            }
            result.push(c);
        }
        result
    }
    escape(&escape(value, "\\':"), "\\'[],;")
}

async fn timestamps(ffprobe: &Path, input: &Path) -> Result<Vec<i64>> {
    let args = [
        "-v",
        "error",
        "-show_packets",
        "-show_entries",
        "stream=sample_aspect_ratio,field_order,has_b_frames,time_base:packet=pts,dts,stream_index",
        "-of",
        "json",
        "-i",
        path_text(input)?,
    ]
    .map(str::to_owned);
    let probe: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 16 * 1024).await?)?;
    let stream = &probe["streams"][0];
    ensure!(
        probe["streams"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
            && stream["sample_aspect_ratio"] == "1:1"
            && stream["field_order"] == "progressive"
            && stream["has_b_frames"] == 0
            && stream["time_base"] == "1/1000",
        "Caption clock or progressive square-pixel H.264 source envelope differs"
    );
    let packets = probe["packets"]
        .as_array()
        .context("Missing caption packet clock")?;
    ensure!(
        packets.len() == FRAMES,
        "Incomplete fixed caption packet clock"
    );
    packets
        .iter()
        .map(|packet| {
            let tick = packet["pts"]
                .as_i64()
                .context("Missing integral caption PTS")?;
            ensure!(
                packet["stream_index"] == 0 && packet["dts"] == tick,
                "Caption packets departed from the original no-reorder presentation sequence"
            );
            Ok(tick)
        })
        .collect()
}

pub(super) async fn prepare(
    ffmpeg: &Path,
    ffprobe: &Path,
    fixture_root: &Path,
    candidate_sha256: &str,
    (candidate, state): (&Candidate, &Path),
    corpus: &Value,
) -> Result<Option<Value>> {
    if !protected_run(candidate)? {
        return Ok(None);
    }
    self_check()?;
    let work = private_directory(&state.join("caption-parity-controls"))?;
    let cue = work.join("fixed-caption.srt");
    write_private(&cue, CUE, false)?;
    let original = h264_fixture(fixture_root);
    let root = work.join("caption-owner");
    let font = ffmpeg
        .parent()
        .and_then(Path::parent)
        .context("No authenticated package font directory")?
        .join("fonts");
    let observer = Observation {
        app: &candidate.executable,
        root: &root,
        work: &work,
        original: &original,
        cue: &cue,
        ffmpeg,
        ffprobe,
        font: &font,
    };
    let (result, closed) = owner_outcome(
        &candidate.executable,
        candidate.executable_sha256,
        &root,
        observer.observe(corpus),
    )
    .await?;
    let mut result = result?;
    ensure!(
        closed.child_spawned()
            && closed.child_reaped()
            && closed.outputs_joined()
            && closed.namespace_cleaned()
            && closed.coordinator_joined(),
        "Caption corpus owner did not settle its exact native lifetime"
    );
    result["candidate_sha256"] = json!(candidate_sha256);
    result["application_sha256"] = json!(hex::encode(candidate.executable_sha256));
    result["profile_sha256"] = candidate.manifest["owner_target"]["profile_sha256"].clone();
    result["owner_closure"] = closure_receipt(&closed);
    Ok(Some(result))
}
