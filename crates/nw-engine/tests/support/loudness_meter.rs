//! Check that the metering insert observes the signal without normalizing it.
use super::*;

pub(super) fn check_passthrough(ffmpeg: &Path, policy: &GpuPolicy) {
    let meter = lower_effect(
        "nw.audio.analysis.loudness_meter",
        &BTreeMap::new(),
        policy,
        320,
        180,
    )
    .expect("lower loudness meter");
    let render = |filter: Option<&str>| {
        let mut command = Command::new(ffmpeg);
        command.args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "info",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=0.02*sin(2*PI*997*t):s=48000:d=4",
        ]);
        if let Some(filter) = filter {
            command.args(["-af", filter]);
        }
        let output = command
            .args(["-ar", "48000", "-c:a", "pcm_f32le", "-f", "f32le", "pipe:1"])
            .output()
            .expect("run synthetic metering fixture");
        assert!(
            output.status.success(),
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let original = render(None);
    let metered = render(Some(&meter.filter_chain));
    assert_eq!(original.stdout.len(), 192_000 * 4);
    assert!(
        original.stdout == metered.stdout,
        "meter changed the measured audio samples"
    );
    let log = String::from_utf8_lossy(&metered.stderr);
    for measurement in ["Integrated loudness", "Sample peak", "True peak"] {
        assert!(log.contains(measurement), "missing {measurement}: {log}");
    }
}
