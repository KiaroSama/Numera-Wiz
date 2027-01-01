//! Unit tests verifying full catalog lowering coverage, syntax invariants, and GPU routing.
use super::*;
use nw_domain::{
    effect_catalog::{EffectDisposition, catalog},
    gpu_accel::{GpuBackend, GpuPolicy, GpuTuningMode},
};
use std::collections::BTreeMap;

fn balanced_single_quotes(s: &str) -> bool {
    s.chars().filter(|&c| c == '\'').count().is_multiple_of(2)
}

#[test]
fn all_481_catalog_entries_lower_with_expected_disposition_contracts() {
    let entries = catalog();
    assert_eq!(entries.len(), 481, "expected 481 canonical catalog entries");

    let params = BTreeMap::new();
    let policy = GpuPolicy::default();
    let mut admitted_count = 0usize;
    let mut media_count = 0usize;
    let mut app_count = 0usize;
    let mut unsupported_count = 0usize;

    for desc in entries {
        let result = lower_effect(desc.capability_id, &params, &policy, 1920, 1080);
        match desc.disposition {
            EffectDisposition::Unsupported => {
                unsupported_count += 1;
                let err = result.expect_err("unsupported capability must fail");
                assert_eq!(
                    err.code, "CAPABILITY_UNAVAILABLE",
                    "wrong error code for {}",
                    desc.capability_id
                );
            }
            EffectDisposition::Application => {
                app_count += 1;
                admitted_count += 1;
                let lowered = result.expect("application record must succeed");
                assert_eq!(lowered.media_kind, "application");
                assert!(
                    lowered.filter_chain.is_empty(),
                    "application record {} must not emit filter chain",
                    desc.capability_id
                );
            }
            _ => {
                media_count += 1;
                admitted_count += 1;
                let lowered = result.unwrap_or_else(|e| {
                    panic!(
                        "media capability {} failed to lower: {e}",
                        desc.capability_id
                    )
                });
                assert!(
                    !lowered.filter_chain.is_empty(),
                    "media capability {} emitted empty filter chain",
                    desc.capability_id
                );
                assert!(
                    !lowered.filter_chain.contains('\n') && !lowered.filter_chain.contains('\r'),
                    "media capability {} contains newline: {:?}",
                    desc.capability_id,
                    lowered.filter_chain
                );
                assert!(
                    balanced_single_quotes(&lowered.filter_chain),
                    "media capability {} has unbalanced single quotes: {}",
                    desc.capability_id,
                    lowered.filter_chain
                );
                assert!(lowered.estimated_mem_mib > 0);
            }
        }
    }

    assert_eq!(admitted_count, 461);
    assert_eq!(media_count, 450);
    assert_eq!(app_count, 11);
    assert_eq!(unsupported_count, 20);
}

#[test]
fn stereo_width_and_expander_lower_narrowing_and_widening_within_ffmpeg_bounds() {
    let cpu = GpuPolicy {
        mode: GpuTuningMode::CpuOnly,
        ..Default::default()
    };
    for id in ["nw.audio.stereo.width", "nw.audio.stereo.expand_pan"] {
        for (width, expected) in [
            (-1.0, "stereotools=base=-1"),
            (0.0, "stereotools=base=-1"),
            (0.00001, "stereotools=base=-1"),
            (0.005, "stereotools=base=-0.995"),
            (0.015625, "stereotools=base=-0.9844"),
            (0.25, "stereotools=base=-0.75"),
            (0.5, "stereotools=base=-0.5"),
            (0.99999, "stereotools=base=0"),
            (1.0, "stereotools=slev=1"),
            (1.5, "stereotools=slev=1.5"),
            (4.0, "stereotools=slev=4"),
            (5.0, "stereotools=slev=4"),
        ] {
            let effect = lower_effect(
                id,
                &BTreeMap::from([("width".into(), width)]),
                &cpu,
                1920,
                1080,
            )
            .unwrap();
            assert_eq!(effect.filter_chain, expected, "{id}, width={width}");
            assert_eq!(effect.media_kind, "audio");
            assert!(!effect.gpu_accelerated);
        }
        let default = lower_effect(id, &BTreeMap::new(), &cpu, 1920, 1080).unwrap();
        assert_eq!(default.filter_chain, "stereotools=slev=1.5");
        for width in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = lower_effect(
                id,
                &BTreeMap::from([("width".into(), width)]),
                &cpu,
                1920,
                1080,
            )
            .unwrap_err();
            assert_eq!(err.code, "VALIDATION_ERROR");
        }
    }
}

#[test]
fn unknown_capability_returns_unknown_command() {
    let err = lower_effect(
        "nw.video.nonexistent.effect",
        &BTreeMap::new(),
        &GpuPolicy::default(),
        1280,
        720,
    )
    .unwrap_err();
    assert_eq!(err.code, "UNKNOWN_COMMAND");
}

#[test]
fn spot_checks_color_blur_key_geometry_vr_transition_and_audio() {
    let cpu_policy = GpuPolicy {
        mode: GpuTuningMode::CpuOnly,
        ..Default::default()
    };

    let color = lower_effect(
        "nw.video.color.brightness_contrast",
        &BTreeMap::from([("brightness".into(), 0.25), ("contrast".into(), 1.2)]),
        &cpu_policy,
        1920,
        1080,
    )
    .unwrap();
    assert!(
        color
            .filter_chain
            .contains("eq=brightness=0.25:contrast=1.2")
    );
    assert!(!color.gpu_accelerated);
    assert!(color.fallback_reason.is_some());

    let blur = lower_effect(
        "nw.video.blur.gaussian",
        &BTreeMap::from([("sigma".into(), 6.0)]),
        &cpu_policy,
        1920,
        1080,
    )
    .unwrap();
    assert_eq!(blur.filter_chain, "gblur=sigma=6");

    let key = lower_effect(
        "nw.video.key.advanced_chroma",
        &BTreeMap::from([("similarity".into(), 0.3)]),
        &cpu_policy,
        1920,
        1080,
    )
    .unwrap();
    assert!(key.filter_chain.contains("chromakey="));
    assert!(key.filter_chain.contains("despill="));

    let geom = lower_effect(
        "nw.video.geometry.flip_horizontal",
        &BTreeMap::new(),
        &cpu_policy,
        1920,
        1080,
    )
    .unwrap();
    assert_eq!(geom.filter_chain, "hflip");

    let vr = lower_effect(
        "nw.video.vr.tiny_planet",
        &BTreeMap::new(),
        &cpu_policy,
        3840,
        1920,
    )
    .unwrap();
    assert!(vr.filter_chain.contains("v360=e:stereographic"));

    let xfade = lower_effect(
        "nw.transition.wipe.iris",
        &BTreeMap::from([("duration_sec".into(), 1.0)]),
        &cpu_policy,
        1920,
        1080,
    )
    .unwrap();
    assert!(
        xfade
            .filter_chain
            .contains("xfade=transition=circleopen:duration=1")
    );
    assert_eq!(xfade.media_kind, "transition");

    let eq = lower_effect(
        "nw.audio.eq.parametric_band",
        &BTreeMap::from([("frequency_hz".into(), 2000.0), ("gain_db".into(), 3.0)]),
        &GpuPolicy::default(),
        1920,
        1080,
    )
    .unwrap();
    assert!(eq.filter_chain.contains("equalizer=f=2000"));
    assert_eq!(eq.media_kind, "audio");
    assert!(!eq.gpu_accelerated);

    let comp = lower_effect(
        "nw.audio.dynamics.compressor",
        &BTreeMap::new(),
        &GpuPolicy::default(),
        1920,
        1080,
    )
    .unwrap();
    assert!(comp.filter_chain.contains("acompressor="));

    let echo = lower_effect(
        "nw.audio.delay.echo",
        &BTreeMap::new(),
        &GpuPolicy::default(),
        1920,
        1080,
    )
    .unwrap();
    assert!(echo.filter_chain.contains("aecho="));

    let pitch = lower_effect(
        "nw.audio.pitch.shift",
        &BTreeMap::from([("semitones".into(), 12.0)]),
        &GpuPolicy::default(),
        1920,
        1080,
    )
    .unwrap();
    assert_eq!(pitch.filter_chain, "rubberband=pitch=2");
}

#[test]
fn gpu_routing_upgrades_supported_filters_and_falls_back_cleanly() {
    let vulkan_policy = GpuPolicy {
        preferred_backend: GpuBackend::Vulkan,
        zero_copy: true,
        filter_offload: true,
        ..Default::default()
    };
    let hflip = lower_effect(
        "nw.video.geometry.flip_horizontal",
        &BTreeMap::new(),
        &vulkan_policy,
        1920,
        1080,
    )
    .unwrap();
    assert!(hflip.gpu_accelerated);
    assert_eq!(hflip.gpu_backend, Some(GpuBackend::Vulkan));
    assert_eq!(hflip.filter_chain, "hflip_vulkan");
    assert!(hflip.fallback_reason.is_none());

    let non_zero_copy = GpuPolicy {
        preferred_backend: GpuBackend::Vulkan,
        zero_copy: false,
        filter_offload: true,
        ..Default::default()
    };
    let wrapped = lower_effect(
        "nw.video.geometry.flip_horizontal",
        &BTreeMap::new(),
        &non_zero_copy,
        1920,
        1080,
    )
    .unwrap();
    assert!(wrapped.gpu_accelerated);
    assert!(wrapped.filter_chain.contains("hwupload"));
    assert!(wrapped.filter_chain.contains("hwdownload"));

    let offload_off = GpuPolicy {
        preferred_backend: GpuBackend::Cuda,
        filter_offload: false,
        ..Default::default()
    };
    let cpu = lower_effect(
        "nw.video.geometry.flip_horizontal",
        &BTreeMap::new(),
        &offload_off,
        1920,
        1080,
    )
    .unwrap();
    assert!(!cpu.gpu_accelerated);
    assert_eq!(cpu.gpu_backend, Some(GpuBackend::CpuFallback));
    assert_eq!(cpu.filter_chain, "hflip");
    assert!(cpu.fallback_reason.is_some());
}
