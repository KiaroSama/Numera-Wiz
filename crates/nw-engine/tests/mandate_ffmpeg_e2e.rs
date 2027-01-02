//! Real FFmpeg 9.1 end-to-end verification across `mandate_media`, all 6 Annex B
//! effect families (`effect_lowering`), and `FFmWiz`/`MuxCls` multi-track stream cleanup.
use nw_domain::gpu_accel::{GpuBackend, GpuPolicy};
use nw_engine::{
    effect_lowering::lower_effect,
    mandate_media::{audio_mix, visual_ops},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn locate_tool(name: &str) -> Option<PathBuf> {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let filename = format!("{name}{suffix}");
    if let Ok(dir) = std::env::var("NW_COMPONENTS_DIR") {
        let candidate = Path::new(&dir).join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let repo_bin = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bin")
        .join(&filename);
    if repo_bin.is_file() {
        return Some(repo_bin);
    }
    let probe = Command::new(&filename).arg("-version").output().ok()?;
    probe.status.success().then(|| PathBuf::from(filename))
}

fn require_media_tools() -> Option<(PathBuf, PathBuf)> {
    let ffmpeg = locate_tool("ffmpeg");
    let ffprobe = locate_tool("ffprobe");
    if let (Some(ff), Some(fp)) = (ffmpeg, ffprobe) {
        return Some((ff, fp));
    }
    if std::env::var_os("CI").is_some() || std::env::var_os("NW_COMPONENTS_DIR").is_some() {
        panic!("CI/NW_COMPONENTS_DIR is set, but ffmpeg/ffprobe binaries could not be located");
    }
    eprintln!("Skipping mandate_ffmpeg_e2e locally: ffmpeg/ffprobe not found on PATH");
    None
}

fn run_ffmpeg(ffmpeg: &Path, args: &[String], label: &str) {
    let out = Command::new(ffmpeg)
        .arg("-hide_banner")
        .arg("-nostdin")
        .arg("-y")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn ffmpeg for {label}: {e}"));
    assert!(
        out.status.success(),
        "ffmpeg failed for {label}:\nargs={args:?}\nstderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn ffprobe_json(ffprobe: &Path, path: &Path) -> Value {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
        ])
        .arg(path)
        .output()
        .expect("spawn ffprobe");
    assert!(
        out.status.success(),
        "ffprobe failed for {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid ffprobe json")
}

fn has_filter(ffmpeg: &Path, name: &str) -> bool {
    let Ok(out) = Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let needle = format!(" {name} ");
    text.lines().any(|line| line.contains(&needle))
}

fn make_source_mp4(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let out = dir.join("source.mp4");
    run_ffmpeg(
        ffmpeg,
        &[
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc2=size=320x180:rate=25:duration=1.2".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=1.2".into(),
            "-c:v".into(),
            "libx264".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-c:a".into(),
            "aac".into(),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
            "-shortest".into(),
            out.to_string_lossy().into_owned(),
        ],
        "make_source_mp4",
    );
    out
}

fn assert_has_streams(info: &Value, expected_v: usize, expected_a: usize, expected_s: usize) {
    let streams = info["streams"].as_array().expect("streams array");
    let v = streams
        .iter()
        .filter(|s| s["codec_type"] == "video")
        .count();
    let a = streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .count();
    let s = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .count();
    assert_eq!(
        (v, a, s),
        (expected_v, expected_a, expected_s),
        "unexpected stream counts: {streams:?}"
    );
    let dur: f64 = info["format"]["duration"]
        .as_str()
        .unwrap_or("0")
        .parse()
        .unwrap_or(0.0);
    assert!(dur > 0.2, "expected positive duration, got {dur}");
}

#[test]
fn mandate_audio_mix_and_captions_execute_on_real_ffmpeg() {
    let Some((ffmpeg, ffprobe)) = require_media_tools() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src = make_source_mp4(&ffmpeg, dir.path());

    // 1. Mixer graph (gain + pan + pre/post sends)
    let mixer_raw = audio_mix::lower_mixer_graph(-3.0, 0.25, false, &[]).expect("mixer graph");
    let mixer_graph = mixer_raw
        .replace("[in]", "[0:a]")
        .replace("[main_out]", "[aout]");
    let mixer_out = dir.path().join("mixer.m4a");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-filter_complex".into(),
            mixer_graph,
            "-map".into(),
            "[aout]".into(),
            "-c:a".into(),
            "aac".into(),
            mixer_out.to_string_lossy().into_owned(),
        ],
        "mixer_graph",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &mixer_out), 0, 1, 0);

    // 2. Sidechain ducking graph
    let duck_raw = audio_mix::lower_ducking_graph(-20.0, 4.0, 50, 400).expect("duck graph");
    let duck_graph = duck_raw
        .replace("[music]", "[0:a]")
        .replace("[trigger]", "[1:a]");
    let duck_out = dir.path().join("duck.m4a");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=880:duration=1.2".into(),
            "-filter_complex".into(),
            duck_graph,
            "-map".into(),
            "[ducked]".into(),
            "-c:a".into(),
            "aac".into(),
            duck_out.to_string_lossy().into_owned(),
        ],
        "ducking_graph",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &duck_out), 0, 1, 0);

    // 3. EBU R128 loudness match
    let loud_af = audio_mix::lower_loudness_match(-16.0, -1.0).expect("loudnorm");
    let loud_out = dir.path().join("loud.m4a");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-vn".into(),
            "-af".into(),
            loud_af,
            "-c:a".into(),
            "aac".into(),
            loud_out.to_string_lossy().into_owned(),
        ],
        "loudness_match",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &loud_out), 0, 1, 0);

    // 4. Music remix acrossfade
    let remix_graph = audio_mix::lower_music_remix(2, 200).expect("remix");
    let remix_out = dir.path().join("remix.m4a");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=5.0".into(),
            "-filter_complex".into(),
            remix_graph,
            "-map".into(),
            "[remix_out]".into(),
            "-c:a".into(),
            "aac".into(),
            remix_out.to_string_lossy().into_owned(),
        ],
        "music_remix",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &remix_out), 0, 1, 0);

    // 5. Caption burn-in (only execute when libass/subtitles filter is present)
    let srt = dir.path().join("captions.srt");
    fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nNumera Wiz test\n").expect("write srt");
    let srt_norm = srt.to_string_lossy().replace('\\', "/");
    let burn_vf = audio_mix::lower_caption_burn("srt", &srt_norm).expect("caption burn");
    if has_filter(&ffmpeg, "subtitles") {
        let burn_out = dir.path().join("burn.mp4");
        run_ffmpeg(
            &ffmpeg,
            &[
                "-i".into(),
                src.to_string_lossy().into_owned(),
                "-vf".into(),
                burn_vf,
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "ultrafast".into(),
                "-c:a".into(),
                "copy".into(),
                burn_out.to_string_lossy().into_owned(),
            ],
            "caption_burn",
        );
        assert_has_streams(&ffprobe_json(&ffprobe, &burn_out), 1, 1, 0);
    }

    // 6. Narration synthesis lowering validated (run only when flite is compiled in)
    let tts = audio_mix::lower_narration_synthesis("Numera Wiz ready", "kal").expect("tts");
    assert!(tts.starts_with("flite=text='"));
    if has_filter(&ffmpeg, "flite") {
        let tts_out = dir.path().join("tts.wav");
        run_ffmpeg(
            &ffmpeg,
            &[
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                tts,
                "-t".into(),
                "0.5".into(),
                tts_out.to_string_lossy().into_owned(),
            ],
            "narration_tts",
        );
        assert_has_streams(&ffprobe_json(&ffprobe, &tts_out), 0, 1, 0);
    }
}

#[test]
fn mandate_visual_ops_execute_on_real_ffmpeg() {
    let Some((ffmpeg, ffprobe)) = require_media_tools() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src = make_source_mp4(&ffmpeg, dir.path());

    // 1. Color / exposure / contrast / temperature chain
    let color_vf = visual_ops::lower_lut_and_color_chain(None, 0.5, 1.15, 1.1, 5600.0);
    let color_out = dir.path().join("color.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-vf".into(),
            color_vf,
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-an".into(),
            color_out.to_string_lossy().into_owned(),
        ],
        "lut_and_color",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &color_out), 1, 0, 0);

    // 2. Graphic layer (drawbox always + drawtext when available)
    let rect_vf = visual_ops::lower_graphic_layer("rect", "", 8, 8, 80, 40, 12, "#00aaff");
    let rect_out = dir.path().join("rect.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-vf".into(),
            rect_vf,
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-an".into(),
            rect_out.to_string_lossy().into_owned(),
        ],
        "graphic_rect",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &rect_out), 1, 0, 0);
    if has_filter(&ffmpeg, "drawtext") {
        let text_vf =
            visual_ops::lower_graphic_layer("text", "Numera", 12, 12, 120, 40, 18, "#ffffff");
        let text_out = dir.path().join("text.mp4");
        run_ffmpeg(
            &ffmpeg,
            &[
                "-i".into(),
                src.to_string_lossy().into_owned(),
                "-vf".into(),
                text_vf,
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "ultrafast".into(),
                "-an".into(),
                text_out.to_string_lossy().into_owned(),
            ],
            "graphic_text",
        );
        assert_has_streams(&ffprobe_json(&ffprobe, &text_out), 1, 0, 0);
    }

    // 3. Mask composite
    let mask_graph = visual_ops::lower_mask_composite(2.0, false);
    let mask_out = dir.path().join("mask.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "color=c=blue:s=320x180:r=25:d=1.2".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "color=c=gray:s=320x180:r=25:d=1.2".into(),
            "-filter_complex".into(),
            mask_graph,
            "-c:v".into(),
            "libx264".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-an".into(),
            mask_out.to_string_lossy().into_owned(),
        ],
        "mask_composite",
    );
    assert_has_streams(&ffprobe_json(&ffprobe, &mask_out), 1, 0, 0);

    // 4. Proxy transcode (CPU route)
    let proxy_vf = visual_ops::lower_proxy_transcode(160, 90, false);
    let proxy_out = dir.path().join("proxy.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-vf".into(),
            proxy_vf,
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-an".into(),
            proxy_out.to_string_lossy().into_owned(),
        ],
        "proxy_transcode",
    );
    let proxy_info = ffprobe_json(&ffprobe, &proxy_out);
    assert_has_streams(&proxy_info, 1, 0, 0);
    assert_eq!(proxy_info["streams"][0]["width"], 160);
    assert_eq!(proxy_info["streams"][0]["height"], 90);

    // 5. Multicam 2x2 grid via xstack
    let grid_graph = visual_ops::lower_multicam_grid(2, 2, 160, 90);
    let grid_out = dir.path().join("grid.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-filter_complex".into(),
            grid_graph,
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-an".into(),
            grid_out.to_string_lossy().into_owned(),
        ],
        "multicam_grid",
    );
    let grid_info = ffprobe_json(&ffprobe, &grid_out);
    assert_has_streams(&grid_info, 1, 0, 0);
    assert_eq!(grid_info["streams"][0]["width"], 320);
    assert_eq!(grid_info["streams"][0]["height"], 180);

    // 6. Waveform PNG image via showwavespic
    let wave_vf = visual_ops::lower_waveform_image(512, 128, "#38bdf8");
    let wave_out = dir.path().join("wave.png");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-filter_complex".into(),
            wave_vf,
            "-frames:v".into(),
            "1".into(),
            wave_out.to_string_lossy().into_owned(),
        ],
        "waveform_image",
    );
    let png = fs::read(&wave_out).expect("read waveform png");
    assert!(
        png.len() > 256 && png.starts_with(&[137, 80, 78, 71]),
        "expected non-empty PNG"
    );
}

// Rounded crop and wipe are alpha masks, not opaque fills of retained pixels.
fn alpha_masks_preserve_source_samples(ffmpeg: &Path, dir: &Path, policy: &GpuPolicy) {
    let rgb_planes: Vec<u8> = (0..256)
        .map(|i| 60 + (i / 16) as u8)
        .chain((0..256).map(|_| 90))
        .chain((0..256).map(|i| 30 + (i % 16) as u8))
        .collect();
    let varying_alpha: Vec<u8> = (0..256).map(|i| [0, 64, 128, 255][i % 4]).collect();

    for (pix_fmt, source_alpha) in [("gbrap", varying_alpha), ("gbrp", vec![255; 256])] {
        let input = dir.join(format!("alpha-{pix_fmt}.raw"));
        let mut bytes = rgb_planes.clone();
        if pix_fmt == "gbrap" {
            bytes.extend(&source_alpha);
        }
        fs::write(&input, bytes).expect("write synthetic planar pixels");

        for (id, parameter, value) in [
            ("nw.video.mask.rounded_crop", "radius", 0.0),
            ("nw.video.mask.rounded_crop", "radius", 4.0),
            ("nw.video.mask.rounded_crop", "radius", 8.0),
            ("nw.video.mask.linear_wipe", "progress", 0.0),
            ("nw.video.mask.linear_wipe", "progress", 0.5),
            ("nw.video.mask.linear_wipe", "progress", 1.0),
        ] {
            let lowered = lower_effect(
                id,
                &BTreeMap::from([(parameter.into(), value)]),
                policy,
                16,
                16,
            )
            .expect("lower alpha mask");
            let output = dir.join("alpha-mask-output.raw");
            run_ffmpeg(
                ffmpeg,
                &[
                    "-f".into(),
                    "rawvideo".into(),
                    "-pixel_format".into(),
                    pix_fmt.into(),
                    "-video_size".into(),
                    "16x16".into(),
                    "-i".into(),
                    input.to_string_lossy().into_owned(),
                    "-vf".into(),
                    lowered.filter_chain,
                    "-frames:v".into(),
                    "1".into(),
                    "-pix_fmt".into(),
                    "gbrap".into(),
                    "-threads".into(),
                    "1".into(),
                    "-f".into(),
                    "rawvideo".into(),
                    output.to_string_lossy().into_owned(),
                ],
                id,
            );
            let mut expected = rgb_planes.clone();
            for (i, &alpha) in source_alpha.iter().enumerate() {
                let x = (i % 16) as f64;
                let y = (i / 16) as f64;
                let keep = if parameter == "radius" {
                    ((x - 8.0).abs() - (8.0 - value))
                        .max(0.0)
                        .hypot(((y - 8.0).abs() - (8.0 - value)).max(0.0))
                        <= value
                } else {
                    x < 16.0 * value
                };
                expected.push(if keep { alpha } else { 0 });
            }
            let actual = fs::read(output).expect("read alpha-mask pixels");
            assert!(
                actual == expected,
                "{id} {parameter}={value} ({pix_fmt}) changed retained alpha or RGB"
            );
        }
    }
}

#[test]
fn annex_b_six_families_and_unsupported_capabilities_match_ffmpeg() {
    let Some((ffmpeg, ffprobe)) = require_media_tools() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src = make_source_mp4(&ffmpeg, dir.path());

    let cpu_policy = GpuPolicy {
        preferred_backend: GpuBackend::CpuFallback,
        filter_offload: false,
        encode_hwaccel: false,
        decode_hwaccel: false,
        ..GpuPolicy::default()
    };

    alpha_masks_preserve_source_samples(&ffmpeg, dir.path(), &cpu_policy);

    // Representative admitted effects across all 6 families
    let cases = [
        ("nw.audio.eq.bandpass", false),
        ("nw.audio.dynamics.gate", false),
        ("nw.video.blur.box", true),
        ("nw.video.bounds.expand", true),
        ("nw.video.blur.bilateral", true),
        ("nw.video.analysis.alpha_align", true),
    ];
    for (cap_id, is_video) in cases {
        let lowered = lower_effect(cap_id, &BTreeMap::new(), &cpu_policy, 320, 180)
            .unwrap_or_else(|e| panic!("lower_effect failed for {cap_id}: {e}"));
        assert!(!lowered.filter_chain.is_empty(), "empty chain for {cap_id}");
        let out = dir.path().join(format!("{}.mp4", cap_id.replace('.', "_")));
        if is_video {
            run_ffmpeg(
                &ffmpeg,
                &[
                    "-i".into(),
                    src.to_string_lossy().into_owned(),
                    "-vf".into(),
                    lowered.filter_chain,
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    "ultrafast".into(),
                    "-an".into(),
                    out.to_string_lossy().into_owned(),
                ],
                cap_id,
            );
            assert_has_streams(&ffprobe_json(&ffprobe, &out), 1, 0, 0);
        } else {
            run_ffmpeg(
                &ffmpeg,
                &[
                    "-i".into(),
                    src.to_string_lossy().into_owned(),
                    "-vn".into(),
                    "-af".into(),
                    lowered.filter_chain,
                    "-c:a".into(),
                    "aac".into(),
                    out.to_string_lossy().into_owned(),
                ],
                cap_id,
            );
            assert_has_streams(&ffprobe_json(&ffprobe, &out), 0, 1, 0);
        }
    }

    // Unsupported Annex B entries must return structured CAPABILITY_UNAVAILABLE
    for unsupported in [
        "nw.audio.cleanup.dereverb",
        "nw.video.deform.puppet_solver",
        "nw.video.analysis.camera_solve",
    ] {
        let err = lower_effect(unsupported, &BTreeMap::new(), &cpu_policy, 320, 180)
            .expect_err("must reject unsupported capability");
        assert_eq!(
            err.code, "CAPABILITY_UNAVAILABLE",
            "wrong code for {unsupported}"
        );
    }
}

#[test]
fn muxcls_multitrack_mkv_cleanup_preserves_video_tags_and_chapters() {
    let Some((ffmpeg, ffprobe)) = require_media_tools() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let srt = dir.path().join("en.srt");
    fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nSample subtitle\n").expect("write srt");
    let meta = dir.path().join("chapters.ffmeta");
    fs::write(
        &meta,
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1200\ntitle=Intro\n",
    )
    .expect("write ffmeta");

    let multi_mkv = dir.path().join("multi.mkv");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc2=size=320x180:rate=25:duration=1.2".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=1.2".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=660:duration=1.2".into(),
            "-i".into(),
            srt.to_string_lossy().into_owned(),
            "-i".into(),
            meta.to_string_lossy().into_owned(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-map".into(),
            "2:a:0".into(),
            "-map".into(),
            "3:s:0".into(),
            "-map_metadata".into(),
            "4".into(),
            "-map_chapters".into(),
            "4".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-c:a".into(),
            "aac".into(),
            "-c:s".into(),
            "srt".into(),
            "-metadata:s:a:0".into(),
            "language=eng".into(),
            "-metadata:s:a:1".into(),
            "language=fas".into(),
            multi_mkv.to_string_lossy().into_owned(),
        ],
        "build_multi_mkv",
    );
    let before = ffprobe_json(&ffprobe, &multi_mkv);
    assert_has_streams(&before, 1, 2, 1);

    // MuxCls cleanup: keep 2nd audio only, strip subtitle, lossless video copy, set default & title
    let clean_mkv = dir.path().join("clean.mkv");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-i".into(),
            multi_mkv.to_string_lossy().into_owned(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "0:a:1".into(),
            "-map_chapters".into(),
            "0".into(),
            "-c".into(),
            "copy".into(),
            "-disposition:a:0".into(),
            "default".into(),
            "-metadata".into(),
            "title=Numera Wiz Cleaned".into(),
            "-metadata:s:a:0".into(),
            "title=Persian Primary".into(),
            clean_mkv.to_string_lossy().into_owned(),
        ],
        "muxcls_cleanup",
    );
    let after = ffprobe_json(&ffprobe, &clean_mkv);
    assert_has_streams(&after, 1, 1, 0);
    assert_eq!(after["format"]["tags"]["title"], "Numera Wiz Cleaned");
    let audio = after["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "audio")
        .unwrap();
    assert_eq!(audio["disposition"]["default"], 1);
    assert_eq!(audio["tags"]["title"], "Persian Primary");
    assert_eq!(after["chapters"].as_array().unwrap().len(), 1);
    assert_eq!(after["chapters"][0]["tags"]["title"], "Intro");
}
