//! Install the verified profile offline and qualify it in a fresh container.
use super::{
    GUEST_FAILURE, GUEST_PACKAGES, GUEST_XTASK, metadata, process, run_tool, standard_linux, text,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn offline_install(directory: &Path, delivery: &Path, lock: &Value) -> Result<Value> {
    let image = text(lock, "base")?;
    let deadline = Instant::now() + Duration::from_secs(1470);
    let docker = |args: &[&str], seconds: u64| -> Result<process::Output> {
        let result = process::run(
            process::command("/usr/bin/docker").args(args),
            deadline,
            seconds,
            None,
        )?;
        result.success()?;
        Ok(result)
    };
    docker(&["pull", "--platform", "linux/amd64", image], 100)
        .context("Pull the digest-locked Linux build image")?;
    let mount = format!(
        "type=bind,src={},dst={GUEST_PACKAGES},readonly",
        directory.display()
    );
    let created = docker(
        &[
            "create",
            "--platform",
            "linux/amd64",
            "--pull",
            "never",
            "--network",
            "none",
            "--memory",
            "3g",
            "--cpus",
            "4",
            "--pids-limit",
            "128",
            "--security-opt",
            "no-new-privileges",
            "--mount",
            &mount,
            "--env",
            "NW_TOOLCHAIN_BOOTSTRAP_WORKER=1",
            "--entrypoint",
            GUEST_XTASK,
            image,
            "build-standard-linux-profile",
            "--offline-install-worker",
        ],
        15,
    )?;
    let container = created.text()?.trim();
    metadata::sha256(container).context("Identify the temporary offline compiler container")?;
    let result = (|| {
        let executable = std::env::current_exe()?;
        docker(
            &[
                "cp",
                executable
                    .to_str()
                    .context("Compiler worker executable path")?,
                &format!("{container}:{GUEST_XTASK}"),
            ],
            25,
        )?;
        let output = docker(&["start", "--attach", container], 1335)
            .context("Run the locked compiler worker with networking disabled")?;
        let guest: Value =
            serde_json::from_slice(&output.stdout).context("Decode the offline compiler result")?;
        ensure!(
            guest["final_inventory_sha256"] == lock["final_inventory_sha256"]
                && guest["package_count"] == lock["final_inventory_count"],
            "Offline compiler report differs from the reviewed inventory"
        );
        docker(
            &[
                "cp",
                &format!("{container}:{}", standard_linux::DELIVERY),
                delivery
                    .to_str()
                    .context("Standard profile delivery path")?,
            ],
            40,
        )?;
        Ok(guest)
    })();
    if result.is_err()
        && let Some(parent) = delivery.parent()
    {
        let retained = parent.join("worker-failure.json");
        if let Some(retained) = retained.to_str() {
            let _ = docker(
                &["cp", &format!("{container}:{GUEST_FAILURE}"), retained],
                10,
            );
        }
    }
    let mut cleanup = process::command("/usr/bin/docker");
    cleanup.args(["rm", "--force", container]);
    let cleanup = process::run(
        &mut cleanup,
        Instant::now() + Duration::from_secs(15),
        15,
        None,
    )?;
    if result.is_ok() {
        cleanup
            .success()
            .context("Remove the completed offline compiler container")?;
    } else if cleanup.success().is_err() {
        tracing::warn!(target: super::LOG_TARGET, "Failed to confirm removal of the temporary offline compiler container");
    }
    result
}

pub(in super::super) fn qualify_relocated(
    delivery: &Path,
    image: &str,
    platform: &str,
) -> Result<Value> {
    let mount = format!(
        "type=bind,src={},dst=/relocated/media,readonly",
        delivery.display()
    );
    let deadline = Instant::now() + Duration::from_secs(55);
    let run = |executable, arguments: &[&str]| {
        run_tool(
            process::command("/usr/bin/docker")
                .args([
                    "run",
                    "--rm",
                    "--pull",
                    "never",
                    "--platform",
                    platform,
                    "--network",
                    "none",
                    "--memory",
                    "512m",
                    "--cpus",
                    "2",
                    "--pids-limit",
                    "64",
                    "--mount",
                    &mount,
                    "--entrypoint",
                    executable,
                    image,
                ])
                .args(arguments),
            deadline,
            20,
        )
    };
    let video = run(
        "/relocated/media/bin/ffprobe",
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,width,height",
            "-of",
            "json",
            "/relocated/media/qualification/h264.mkv",
        ],
    )?;
    let video: Value = serde_json::from_slice(&video.stdout)?;
    ensure!(
        video["streams"] == json!([{"codec_name":"h264","width":128,"height":128}]),
        "Fresh container could not inspect the relocated H.264 fixture"
    );
    let subtitles = run(
        "/relocated/media/bin/ffmpeg",
        &["-hide_banner", "-h", "filter=subtitles"],
    )?;
    ensure!(
        subtitles.text()?.contains("wrap_unicode"),
        "Bundled libass has no Unicode-wrap support"
    );
    fs::write(
        delivery.join("qualification/shape.vgs"),
        b"rect 16 16 80 80\nsetcolor red\nfill\n",
    )?;
    fs::write(
        delivery.join("qualification/subtitles.srt"),
        "1\n00:00:00,000 --> 00:00:00,800\nسلام دنیا · Numera Wiz\n",
    )?;
    let render = |filter: Option<&str>| {
        let mut arguments = vec![
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=128x128:rate=4:duration=1",
        ];
        if let Some(filter) = filter {
            arguments.extend(["-vf", filter]);
        }
        arguments.extend([
            "-frames:v",
            "4",
            "-pix_fmt",
            "yuv420p",
            "-f",
            "framehash",
            "-hash",
            "sha256",
            "-",
        ]);
        run("/relocated/media/bin/ffmpeg", &arguments)
    };
    let baseline = render(None)?;
    let mut effects = serde_json::Map::new();
    for (name, filter) in [
        (
            "text",
            "drawtext=fontfile=/relocated/media/fonts/DejaVuSans.ttf:text=Numera:fontcolor=white:x=8:y=8",
        ),
        (
            "vector",
            "drawvg=file=/relocated/media/qualification/shape.vgs",
        ),
        (
            "subtitles",
            "subtitles=filename=/relocated/media/qualification/subtitles.srt:fontsdir=/relocated/media/fonts:force_style='FontName=DejaVu Sans':wrap_unicode=1",
        ),
    ] {
        let rendered = render(Some(filter))?;
        let frames = rendered
            .text()?
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect::<Vec<_>>();
        let baseline_frames = baseline
            .text()?
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        ensure!(
            frames.len() == 4 && !frames.iter().copied().eq(baseline_frames),
            "Fresh container produced no {name} pixels with the bundled component"
        );
        fs::write(
            delivery.join(format!("qualification/offline-{name}.framehash.txt")),
            &rendered.stdout,
        )?;
        effects.insert(
            name.into(),
            json!({"frames":frames.len(),"sha256":metadata::digest(&rendered.stdout)}),
        );
    }
    Ok(
        json!({"base":image,"network":"none","subtitles_wrap_unicode":true,"effects":effects,"probed":video}),
    )
}
