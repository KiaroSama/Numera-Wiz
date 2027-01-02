use nw_domain::gpu_accel::GpuPolicy;
use nw_engine::effect_lowering::lower_effect;
use std::{collections::BTreeMap, path::Path, process::Command};

pub(super) fn check_frame_brightness(ffmpeg: &Path, cpu_policy: &GpuPolicy) {
    // Strobe brightness depends on the timestamp of each incoming frame.
    // Check the lowered filter on constant gray without displaying any frames.
    let frame_bytes = 16 * 16 * 3 / 2;
    for frequency in [1.0_f64, 2.0, 4.0] {
        let lowered = lower_effect(
            "nw.video.light.strobe",
            &BTreeMap::from([("frequency".into(), frequency)]),
            cpu_policy,
            16,
            16,
        )
        .expect("lower strobe effect");
        let out = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=gray:s=16x16:r=32:d=2",
                "-vf",
                &lowered.filter_chain,
                "-frames:v",
                "64",
                "-pix_fmt",
                "yuv420p",
                "-f",
                "rawvideo",
                "-threads",
                "1",
                "-",
            ])
            .output()
            .expect("run strobe fixture");
        assert!(
            out.status.success(),
            "strobe filter failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout.len(), 64 * frame_bytes);
        for (index, frame) in out.stdout.chunks_exact(frame_bytes).enumerate() {
            let timestamp = index as f64 / 32.0;
            let expected_bright =
                (2.0 * std::f64::consts::PI * timestamp * frequency).sin() > 0.7;
            // The original gray luma is below 200; the brightened luma is above.
            assert_eq!(
                frame[0] > 200,
                expected_bright,
                "strobe at {frequency} Hz, frame {index}"
            );
        }
    }
}
