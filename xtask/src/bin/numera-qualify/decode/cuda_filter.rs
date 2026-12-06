//! Generate the protected candidate's CUDA owner's fixed software control.
use super::{caption_parity::protected_run, path_text};
use crate::{
    compute::{owner_outcome, string},
    owner_case_inputs::cuda_filter::{
        AUTHORED_SHA256, COMPILED_FILTERS, COMPILED_FLAGS, DECODED_BYTES, FIXTURE, MAX_FILE, SCOPE,
        TICKS, cpu_settings, layout, normalize_build_flag, observe_pixels, self_check,
        source_archive, source_pixels, validate_cpu_argv,
    },
    proof_files::{hash_bytes, hash_file},
    windows::{Candidate, run, run_app},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest,
    avc_export::Encode,
    records::JobState,
    views::{JobView, PlanReview},
};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

fn bounded_identity(path: &Path) -> Result<(u64, String)> {
    let (bytes, digest) = hash_file(path)?;
    ensure!(
        (1..=MAX_FILE).contains(&bytes),
        "CUDA fixture artifact exceeds its exact budget"
    );
    Ok((bytes, digest))
}

async fn registry(ffmpeg: &Path) -> Result<Value> {
    let listing = run(
        ffmpeg,
        &["-hide_banner", "-filters"].map(String::from),
        10,
        256 * 1024,
    )
    .await?;
    let config = run(
        ffmpeg,
        &["-hide_banner", "-buildconf"].map(String::from),
        10,
        16 * 1024,
    )
    .await?;
    let filters = std::str::from_utf8(&listing)?
        .lines()
        .filter_map(|line| {
            line.split_whitespace()
                .nth(1)
                .filter(|name| name.ends_with("_cuda"))
        })
        .collect::<BTreeSet<_>>();
    let flags = std::str::from_utf8(&config)?
        .lines()
        .map(normalize_build_flag)
        .collect::<BTreeSet<_>>();
    ensure!(
        filters == BTreeSet::from(COMPILED_FILTERS)
            && COMPILED_FLAGS.iter().all(|flag| flags.contains(flag))
            && [
                "--enable-nonfree",
                "--enable-cuda-nvcc",
                "--enable-cuda-sdk"
            ]
            .iter()
            .all(|flag| !flags.contains(flag)),
        "Exact Windows package lacks the reviewed CUDA transpose registry or build configuration"
    );
    Ok(json!({
        "filters":filters,"required_flags":COMPILED_FLAGS,
        "registry_sha256":hash_bytes(&listing),"buildconf_sha256":hash_bytes(&config),
    }))
}

async fn author_fixture(ffmpeg: &Path, work: &Path, fixture: &Path) -> Result<()> {
    ensure!(
        !fixture.try_exists()?,
        "CUDA fixture destination already exists"
    );
    let raw = work.join("cuda-authored.yuv");
    let pixels = source_pixels();
    ensure!(
        hash_bytes(&pixels) == AUTHORED_SHA256,
        "Unexpected authored CUDA fixture bytes"
    );
    write_private(&raw, &pixels, false)?;
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-xerror",
        "-f",
        "rawvideo",
        "-pixel_format",
        "yuv420p",
        "-video_size",
        "192x128",
        "-framerate",
        "24",
        "-i",
        path_text(&raw)?,
        "-vf",
        "setsar=1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-profile:v",
        "high",
        "-bf",
        "0",
        "-threads:v",
        "1",
        "-crf",
        "14",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-fflags",
        "+bitexact",
        "-flags:v",
        "+bitexact",
        "-n",
        "-f",
        "matroska",
        path_text(fixture)?,
    ]
    .map(String::from);
    run(ffmpeg, &args, 25, 4096).await?;
    Ok(())
}

async fn probe(ffprobe: &Path, path: &Path, width: usize, height: usize) -> Result<()> {
    let args = [
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-show_frames",
        "-show_streams",
        "-show_format",
        "-show_entries",
        concat!(
            "stream=codec_name,profile,width,height,pix_fmt,sample_aspect_ratio,field_order,",
            "r_frame_rate,time_base,color_range,color_space,color_transfer,color_primaries:",
            "frame=pts,width,height,pix_fmt,sample_aspect_ratio,interlaced_frame,",
            "color_range,color_space,color_transfer,color_primaries:format=format_name"
        ),
        "-of",
        "json",
        path_text(path)?,
    ]
    .map(String::from);
    let stream: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 32 * 1024).await?)?;
    let tracks = stream["streams"]
        .as_array()
        .filter(|tracks| tracks.len() == 1)
        .context("CUDA fixture control needs one video stream")?;
    let video = &tracks[0];
    let color_matches = |row: &Value| {
        row["color_range"] == "tv"
            && ["color_space", "color_transfer", "color_primaries"]
                .iter()
                .all(|key| row[key] == "bt709")
    };
    let raster_matches = |row: &Value| {
        row["width"] == width
            && row["height"] == height
            && row["pix_fmt"] == "yuv420p"
            && row["sample_aspect_ratio"] == "1:1"
    };
    ensure!(
        stream["format"]["format_name"]
            .as_str()
            .is_some_and(|name| name.split(',').any(|part| part == "matroska"))
            && video["codec_name"] == "h264"
            && matches!(video["profile"].as_str(), Some("High" | "100"))
            && video["field_order"] == "progressive"
            && video["r_frame_rate"] == "24/1"
            && video["time_base"] == "1/1000"
            && color_matches(video)
            && raster_matches(video),
        "CUDA CPU control failed its exact stream contract"
    );
    let frames = stream["frames"]
        .as_array()
        .filter(|frames| frames.len() == TICKS.len())
        .context("CUDA CPU control has an unexpected decoded frame count")?;
    ensure!(
        frames
            .iter()
            .zip(TICKS)
            .all(|(frame, tick)| frame["pts"] == tick
                && frame["interlaced_frame"] == 0
                && raster_matches(frame)
                && color_matches(frame)),
        "CUDA CPU control changed a decoded frame layout or original clock"
    );
    Ok(())
}

async fn pixels(ffmpeg: &Path, path: &Path) -> Result<Vec<u8>> {
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-xerror",
        "-threads",
        "1",
        "-hwaccel",
        "none",
        "-i",
        path_text(path)?,
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-fps_mode",
        "passthrough",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(String::from);
    run(ffmpeg, &args, 15, DECODED_BYTES).await
}

struct Export {
    plan: String,
    argv: Vec<String>,
    encoded: (u64, String),
}

struct CpuControl<'a> {
    candidate: &'a Candidate,
    root: &'a Path,
    work: &'a Path,
    fixture: &'a Path,
    source: &'a (u64, String),
    ffmpeg: &'a Path,
    ffprobe: &'a Path,
    ffmpeg_sha256: &'a str,
    ffprobe_sha256: &'a str,
}

impl CpuControl<'_> {
    async fn call(&self, args: &[&str]) -> Result<Value> {
        run_app(&self.candidate.executable, self.root, args).await
    }

    async fn export(&self, output: &Path) -> Result<Export> {
        let scope = self
            .call(&["access", "replay-scope", "create", "--json"])
            .await?;
        let scope = string(&scope, "replay_scope")?;
        let registered = self
            .call(&[
                "assets",
                "register",
                path_text(self.fixture)?,
                "--replay-scope",
                scope,
                "--idempotency-key",
                "cuda-transpose-fixed-source",
            ])
            .await?;
        let source_id = string(&registered, "id")?;
        ensure!(
            registered["identity"]["sha256"] == self.source.1
                && registered["identity"]["bytes"]
                    .as_str()
                    .is_some_and(|text| {
                        nw_domain::media_execution::exact(text)
                            .is_ok_and(|bytes| bytes == self.source.0)
                    }),
            "Packaged CUDA CPU control registered different fixture bytes"
        );
        let request = self.work.join("cuda-transpose-cpu-request.json");
        let settings = cpu_settings();
        let expected: Encode = serde_json::from_value(settings.clone())?;
        write_private(
            &request,
            &serde_json::to_vec(&json!({
                "asset_id":source_id,"output":path_text(output)?,"settings":settings,
            }))?,
            false,
        )?;
        let plan = self
            .call(&["media", "encode", "--file", path_text(&request)?])
            .await?;
        let review: PlanReview = serde_json::from_value(
            self.call(&["plans", "inspect", string(&plan, "id")?])
                .await?,
        )?;
        let argv = review
            .argv_template
            .as_deref()
            .context("Missing CUDA CPU review arguments")?;
        validate_cpu_argv(argv)?;
        ensure!(
            plan["id"] == review.id
                && plan["hash"] == review.hash
                && review.source.id == source_id
                && review.source_sha256 == self.source.1
                && review.ffmpeg.sha256 == self.ffmpeg_sha256
                && review.ffprobe.sha256 == self.ffprobe_sha256
                && review.nvidia_binding.is_none()
                && review.output_path.as_deref() == Some(path_text(output)?)
                && serde_json::to_value(review.avc_export.as_ref())?
                    == serde_json::to_value(expected)?,
            "Packaged CPU transpose review differs from the recorded source, component or settings"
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
                "cuda-transpose-fixed-cpu",
            ])
            .await?;
        let id = string(&accepted, "job_id")?;
        let job: JobView = serde_json::from_value(
            self.call(&["jobs", "wait", id, "--timeout-seconds", "45"])
                .await?,
        )?;
        let actual = job
            .prepared_stages
            .as_deref()
            .and_then(|stages| stages.first())
            .context("CUDA CPU control did not retain its actual encode stage")?;
        ensure!(
            actual.len() == argv.len()
                && argv.iter().zip(actual).all(|(reviewed, observed)| {
                    if reviewed == "@owned_staging@" {
                        observed != reviewed && observed.ends_with(".mkv")
                    } else {
                        reviewed == observed
                    }
                }),
            "Actual CPU encode differs from its reviewed software graph"
        );
        let artifact_id = format!("job-{id}");
        let manifest: ArtifactManifest = serde_json::from_value(
            self.call(&["artifacts", "manifest", "--artifact-id", &artifact_id])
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
                && job.plan.nvidia_binding.is_none()
                && job
                    .verification
                    .as_ref()
                    .is_some_and(|value| !value.is_empty())
                && job.artifact.as_ref().is_some_and(|artifact| {
                    artifact.sha256 == encoded.1 && artifact.bytes == encoded.0.to_string()
                })
                && manifest.availability == "retained_published_object"
                && manifest.job_id == id
                && manifest.plan_id == review.id
                && manifest.artifact_id == artifact_id
                && manifest.sha256 == encoded.1
                && manifest.encoded_byte_count.parse::<u64>()? == encoded.0,
            "The CUDA CPU output is not the exact verified and retained artifact"
        );
        Ok(Export {
            plan: review.hash,
            argv: argv.to_vec(),
            encoded,
        })
    }

    async fn observe(&self) -> Result<Value> {
        let output = self.work.join("cuda-transpose-cpu-output.mkv");
        let result = self.export(&output).await?;
        probe(self.ffprobe, &output, 128, 192).await?;
        let source = pixels(self.ffmpeg, self.fixture).await?;
        let output_pixels = pixels(self.ffmpeg, &output).await?;
        let (oracle, errors) = observe_pixels(&source, &output_pixels)?;
        ensure!(
            bounded_identity(self.fixture)? == *self.source
                && bounded_identity(&output)? == result.encoded,
            "Recorded CUDA CPU fixture or result changed during independent readback"
        );
        Ok(json!({
            "source":{"file":FIXTURE,"bytes":self.source.0,"sha256":self.source.1,
                "authored_sha256":AUTHORED_SHA256,"layout":layout(192,128),"ticks_ms":TICKS,
                "decoded_sha256":hash_bytes(&source),"oracle_sha256":oracle},
            "cpu_control":{"plan_sha256":result.plan,"artifact_sha256":result.encoded.1,
                "artifact_bytes":result.encoded.0,"decoded_sha256":hash_bytes(&output_pixels),
                "layout":layout(128,192),"ticks_ms":TICKS,"argv":result.argv,
                "actual_arguments_verified":true,"pixels":errors}
        }))
    }
}

pub(super) async fn prepare(
    ffmpeg: &Path,
    ffprobe: &Path,
    fixture_root: &Path,
    candidate_sha256: &str,
    (candidate, state): (&Candidate, &Path),
) -> Result<Option<Value>> {
    if !protected_run(candidate)? {
        return Ok(None);
    }
    self_check()?;
    let ffmpeg_identity = hash_file(ffmpeg)?;
    let ffprobe_identity = hash_file(ffprobe)?;
    let compiled = registry(ffmpeg).await?;
    let archive = source_archive(&candidate.manifest)?;
    let work = private_directory(&state.join("cuda-transpose-controls"))?;
    let fixture = fixture_root.join(FIXTURE);
    author_fixture(ffmpeg, &work, &fixture).await?;
    probe(ffprobe, &fixture, 192, 128).await?;
    let source = bounded_identity(&fixture)?;
    let root = work.join("cuda-transpose-cpu-owner");
    let control = CpuControl {
        candidate,
        root: &root,
        work: &work,
        fixture: &fixture,
        source: &source,
        ffmpeg,
        ffprobe,
        ffmpeg_sha256: &ffmpeg_identity.1,
        ffprobe_sha256: &ffprobe_identity.1,
    };
    let (observed, closed) = owner_outcome(
        &candidate.executable,
        candidate.executable_sha256,
        &root,
        control.observe(),
    )
    .await?;
    let observed = observed?;
    ensure!(
        closed.child_spawned()
            && closed.child_reaped()
            && closed.outputs_joined()
            && closed.namespace_cleaned()
            && closed.coordinator_joined()
            && hash_file(ffmpeg)? == ffmpeg_identity
            && hash_file(ffprobe)? == ffprobe_identity,
        "Exact Windows CPU owner or immutable component readback did not close"
    );
    Ok(Some(json!({
        "schema_version":1,"scope":SCOPE,"candidate_sha256":candidate_sha256,
        "application_sha256":hex::encode(candidate.executable_sha256),
        "profile_sha256":candidate.manifest["owner_target"]["profile_sha256"],
        "ffmpeg_sha256":ffmpeg_identity.1,"ffprobe_sha256":ffprobe_identity.1,
        "source_archive":archive,"compiled_filter":compiled,
        "source":observed["source"],"cpu_control":observed["cpu_control"],
        "owner_closure":{"child_spawned":closed.child_spawned(),"child_reaped":closed.child_reaped(),
            "outputs_joined":closed.outputs_joined(),"namespace_cleaned":closed.namespace_cleaned(),
            "coordinator_joined":closed.coordinator_joined()},
        "device_bound_plan_pending":true,"release_qualified":false
    })))
}
