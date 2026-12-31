use crate::{
    color_grade::{ColorGrade, DisplayMode},
    demo_scene::{DemoScene, render_demo_rgba},
    renderer::{
        SurfaceBackend, ViewportRect, build_surface_config, select_present_mode,
        select_surface_format,
    },
    scopes::{ScopeMode, ScopesSnapshot},
};

#[test]
fn color_grade_identity_uniform_and_ffmpeg_lowering() {
    let mut g = ColorGrade::default();
    assert!(g.is_identity());
    assert!(g.to_ffmpeg_filters().is_empty());
    let u0 = g.to_uniform(DisplayMode::Composite);
    assert_eq!(u0.basic0, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(u0.highs_mode[3], 0.0);

    let h0 = g.hash_key();
    g.exposure = 1.25;
    g.contrast = 20.0;
    g.saturation = 130.0;
    g.vibrance = 25.0;
    g.temperature = 35.0;
    g.tint = -10.0;
    g.faded_film = 15.0;
    g.sharpen = 20.0;
    g.vignette_amount = 1.5;
    g.shadows_tint = [0.05, -0.02, 0.01];
    g.midtones_tint = [0.02, 0.01, -0.03];
    g.highlights_tint = [-0.02, 0.04, 0.05];
    assert!(!g.is_identity());
    assert_ne!(g.hash_key(), h0);

    let filters = g.to_ffmpeg_filters();
    assert!(filters.iter().any(|f| f.starts_with("eq=")));
    assert!(filters.iter().any(|f| f.starts_with("vibrance=")));
    assert!(filters.iter().any(|f| f.starts_with("colorbalance=")));
    assert!(filters.iter().any(|f| f.starts_with("unsharp=")));
    assert!(filters.iter().any(|f| f.starts_with("vignette=")));

    g.enabled = false;
    assert!(g.is_identity());
    assert_eq!(
        g.to_uniform(DisplayMode::Alpha).highs_mode[3],
        DisplayMode::Alpha.as_u32() as f32
    );
}

#[test]
fn color_grade_modifies_demo_rgba_and_scopes_compute_all_modes() {
    let mut img = render_demo_rgba(DemoScene::OceanSunset, 96, 54, 4.25);
    assert_eq!(img.len(), 96 * 54 * 4);
    let before = img[0..4].to_vec();

    let g = ColorGrade {
        exposure: 1.0,
        vignette_amount: 2.0,
        saturation: 140.0,
        ..Default::default()
    };
    g.apply_to_rgba(&mut img, 96, 54);
    assert_ne!(&img[0..4], &before[..]);

    let snap = ScopesSnapshot::from_rgba(&img, 96, 54, true);
    assert_eq!(snap.cols, 96);
    assert_eq!(snap.r_parade.len(), 96);
    assert_eq!(snap.g_parade.len(), 96);
    assert_eq!(snap.b_parade.len(), 96);
    assert_eq!(snap.luma_min_max.len(), 96);
    assert!(snap.hist_r.iter().sum::<u32>() > 0);
    assert!(!snap.uv_points.is_empty());

    let empty = ScopesSnapshot::from_rgba(&[], 0, 0, false);
    assert_eq!(empty.hist_r.iter().sum::<u32>(), 0);

    for scene in [
        DemoScene::Aurora,
        DemoScene::CityNight,
        DemoScene::DesertDunes,
        DemoScene::MistyForest,
        DemoScene::NeonLoop,
    ] {
        let px = render_demo_rgba(scene, 32, 18, 1.0);
        assert_eq!(px.len(), 32 * 18 * 4);
    }

    assert_ne!(ScopeMode::RgbParade, ScopeMode::Vectorscope);
}

#[test]
fn viewport_clamping_and_surface_backend_labels_hold() {
    let vp = ViewportRect {
        x: 100.0,
        y: 50.0,
        width: 5000.0,
        height: 3000.0,
    };
    let (x, y, w, h) = vp.clamped_to(1920, 1080);
    assert_eq!((x, y, w, h), (100.0, 50.0, 1820.0, 1030.0));
    assert!(!SurfaceBackend::Auto.label().is_empty());
    assert!(!SurfaceBackend::Dx12.label().is_empty());
    assert!(!SurfaceBackend::Vulkan.label().is_empty());
    assert!(!SurfaceBackend::Gl.label().is_empty());
    assert_eq!(DisplayMode::Red.as_u32(), 1);
    assert_eq!(DisplayMode::Green.as_u32(), 2);
    assert_eq!(DisplayMode::Blue.as_u32(), 3);

    assert_eq!(
        SurfaceBackend::Auto.resolve_from_env(Some("vulkan")),
        wgpu::Backends::VULKAN
    );
    assert_eq!(
        SurfaceBackend::Auto.resolve_from_env(Some("dx12")),
        wgpu::Backends::DX12
    );
    assert_eq!(
        SurfaceBackend::Auto.resolve_from_env(Some("gl")),
        wgpu::Backends::GL
    );
    assert_eq!(
        SurfaceBackend::Dx12.candidate_backends_with_env(None),
        vec![wgpu::Backends::DX12]
    );
    assert_eq!(
        SurfaceBackend::Vulkan.candidate_backends_with_env(None),
        vec![wgpu::Backends::VULKAN]
    );
    let auto_cands = SurfaceBackend::Auto.candidate_backends_with_env(None);
    assert!(!auto_cands.is_empty());
    if cfg!(windows) {
        assert_eq!(auto_cands[0], wgpu::Backends::DX12);
    }

    let fmt = select_surface_format(&[
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ]);
    assert_eq!(fmt, wgpu::TextureFormat::Bgra8UnormSrgb);
    assert_eq!(
        select_present_mode(&[wgpu::PresentMode::Immediate, wgpu::PresentMode::Fifo]),
        wgpu::PresentMode::Fifo
    );
    let cfg = build_surface_config(
        fmt,
        wgpu::PresentMode::Fifo,
        wgpu::CompositeAlphaMode::Opaque,
        0,
        0,
    );
    assert_eq!((cfg.width, cfg.height), (1, 1));
    assert_eq!(cfg.desired_maximum_frame_latency, 2);
}

#[test]
fn mailbox_and_repaint_context_handle_publish_deadline_and_cancel() {
    use crate::mailbox::{NativePictureFrame, NativePictureMailbox, RepaintContext};
    use nw_domain::time::Rational;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::{Duration, Instant};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    let ctx = RepaintContext::with_notifier(move || {
        hits_clone.fetch_add(1, Ordering::Relaxed);
    });
    ctx.request_repaint();
    ctx.request_repaint_after(Duration::from_millis(16));
    assert_eq!(hits.load(Ordering::Relaxed), 2);

    let mb = NativePictureMailbox::default();
    assert_eq!(mb.generation(), 1);
    assert!(mb.display_allowed());
    assert!(!mb.cancelled());
    mb.publish(NativePictureFrame {
        width: 2,
        height: 2,
        at: Rational::new(1, 24).unwrap(),
        rgba: vec![255; 16],
    });
    mb.finish(Ok(()));
    let (frame, outcome) = mb.take();
    assert_eq!(frame.unwrap().width, 2);
    assert_eq!(outcome, Some(Ok(())));

    mb.set_display_deadline(Instant::now() + Duration::from_secs(5));
    assert!(mb.display_allowed());
    mb.publish(NativePictureFrame {
        width: 1,
        height: 1,
        at: Rational::new(0, 1).unwrap(),
        rgba: vec![0; 4],
    });
    mb.set_display_deadline(Instant::now() - Duration::from_secs(1));
    assert!(!mb.display_allowed());
    assert!(mb.take().0.is_none());

    mb.cancel();
    assert!(mb.cancelled());
    mb.publish(NativePictureFrame {
        width: 1,
        height: 1,
        at: Rational::new(0, 1).unwrap(),
        rgba: vec![0; 4],
    });
    assert!(mb.take().0.is_none());
}
