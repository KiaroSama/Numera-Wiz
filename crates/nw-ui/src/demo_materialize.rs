//! Materializes real playable FFmpeg 9.1 MP4/WAV files matching the built-in procedural Demo Project
//! scenes into `<cache_dir>/demo-media/` without blocking the UI thread.

use super::demo_video::{self, DemoScene};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn default_demo_dir(configured_cache: Option<&str>) -> PathBuf {
    if let Some(dir) = configured_cache.filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(dir.trim()).join("demo-media");
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("Numera Wiz").join("demo-media");
        }
    }
    std::env::temp_dir().join("numera-wiz-demo-media")
}

pub(super) fn resolve_ffmpeg(configured: Option<&str>) -> String {
    if let Some(p) = configured.filter(|s| !s.trim().is_empty()) {
        let path = Path::new(p.trim());
        if path.is_file() {
            return p.trim().to_owned();
        }
    }
    "ffmpeg".to_owned()
}

pub(super) fn spawn_materialize_all(out_dir: PathBuf, ffmpeg_opt: Option<String>) -> String {
    let ffmpeg = resolve_ffmpeg(ffmpeg_opt.as_deref());
    let display = out_dir.display().to_string();
    std::thread::Builder::new()
        .name("nw-demo-materialize".into())
        .spawn(move || {
            let _ = std::fs::create_dir_all(&out_dir);
            for scene in DemoScene::ALL {
                let target = out_dir.join(scene.file_name());
                if target.is_file() {
                    continue;
                }
                let _ = encode_scene_mp4(&ffmpeg, scene, &target, 320, 180, 24, 3);
            }
            let wav = out_dir.join("Ambient_Score.wav");
            if !wav.is_file() {
                let _ = encode_ambient_wav(&ffmpeg, &wav, 6);
            }
        })
        .ok();
    format!("Encoding Demo Project media files to {display} in background…")
}

fn encode_scene_mp4(
    ffmpeg: &str,
    scene: DemoScene,
    target: &Path,
    w: usize,
    h: usize,
    fps: usize,
    secs: usize,
) -> std::io::Result<()> {
    let mut child = Command::new(ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
            "-c:v",
            if scene == DemoScene::Plasma {
                "mpeg4"
            } else {
                "libx264"
            },
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(target)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        let frames = fps * secs;
        let mut raw = Vec::with_capacity(w * h * 4);
        for f in 0..frames {
            let t = f as f32 / fps as f32;
            let img = demo_video::render_scene_image(scene, w, h, t);
            raw.clear();
            for px in img.pixels() {
                raw.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]);
            }
            if stdin.write_all(&raw).is_err() {
                break;
            }
        }
    }
    let _ = child.wait()?;
    Ok(())
}

fn encode_ambient_wav(ffmpeg: &str, target: &Path, secs: usize) -> std::io::Result<()> {
    let status = Command::new(ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=220:sample_rate=48000:duration={secs}"),
            "-af",
            "volume=0.18",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("ffmpeg audio generation failed"))
    }
}
