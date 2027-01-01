//! FFmpeg 9.1 lowering for all `nw.audio.*`, `nw.clip.audio_*`, and `nw.clip.channel_gain` capabilities.
use super::{fmt_num, param, param_int};
use std::collections::BTreeMap;

pub(super) fn lower(
    id: &str,
    _owner: &str,
    params: &BTreeMap<String, f64>,
    notes: &mut Vec<String>,
) -> String {
    match id {
        // Gain, Mute, Polarity, Pan & Channels
        "nw.audio.gain"
        | "nw.audio.gain_insert"
        | "nw.clip.audio_gain"
        | "nw.audio.channel_gain"
        | "nw.clip.channel_gain" => {
            let db = param(params, "gain_db", 0.0, -60.0, 24.0);
            format!("volume={}dB", fmt_num(db))
        }
        "nw.audio.mute" => "volume=0".to_owned(),
        "nw.audio.polarity.invert" => "volume=-1".to_owned(),
        "nw.clip.audio_pan" | "nw.audio.stereo.balance" => {
            let pan = param(params, "pan", 0.0, -1.0, 1.0);
            let left = ((1.0 - pan) * 0.5).clamp(0.0, 1.0);
            let right = ((1.0 + pan) * 0.5).clamp(0.0, 1.0);
            format!(
                "pan=stereo|c0={}*c0|c1={}*c1",
                fmt_num(left * 2.0),
                fmt_num(right * 2.0)
            )
        }
        "nw.audio.channel_matrix" => "pan=stereo|c0=c0|c1=c1".to_owned(),
        "nw.audio.channels.left_to_both" => "pan=stereo|c0=c0|c1=c0".to_owned(),
        "nw.audio.channels.right_to_both" => "pan=stereo|c0=c1|c1=c1".to_owned(),
        "nw.audio.channels.swap_stereo" => "pan=stereo|c0=c1|c1=c0".to_owned(),
        "nw.audio.stereo.width" | "nw.audio.stereo.expand_pan" => {
            let width = param(params, "width", 1.5, 0.0, 4.0);
            format!("stereotools=slev={}", fmt_num(width))
        }
        "nw.audio.spatial.binaural" => "earwax".to_owned(),
        "nw.audio.spatial.virtual_stereo_pan" => {
            let delay = param(params, "delay_ms", 12.0, 1.0, 40.0);
            format!("haas=middle_phase=0:right_delay={}", fmt_num(delay))
        }

        // Metering & Transitions & Time & Generate
        "nw.audio.analysis.loudness_meter" => {
            "loudnorm=print_format=json:I=-16:TP=-1.5:LRA=11".to_owned()
        }
        "nw.audio.transition.equal_power" => {
            let d = param(params, "duration_sec", 0.5, 0.05, 10.0);
            format!("acrossfade=d={}:c1=qsin:c2=qsin", fmt_num(d))
        }
        "nw.audio.transition.linear" => {
            let d = param(params, "duration_sec", 0.5, 0.05, 10.0);
            format!("acrossfade=d={}:c1=tri:c2=tri", fmt_num(d))
        }
        "nw.audio.transition.shaped" => {
            let d = param(params, "duration_sec", 0.5, 0.05, 10.0);
            format!("acrossfade=d={}:c1=exp:c2=exp", fmt_num(d))
        }
        "nw.audio.time.reverse" => "areverse".to_owned(),
        "nw.audio.generate.tone" => {
            let freq = param(params, "frequency_hz", 440.0, 20.0, 20_000.0);
            let dur = param(params, "duration_sec", 1.0, 0.05, 3600.0);
            format!("sine=frequency={}:duration={}", fmt_num(freq), fmt_num(dur))
        }

        // EQ & Filtering
        "nw.audio.eq.bandpass" => {
            let f = param(params, "frequency_hz", 1000.0, 20.0, 20_000.0);
            let w = param(params, "width", 1.0, 0.1, 10.0);
            format!("bandpass=f={}:width_type=q:w={}", fmt_num(f), fmt_num(w))
        }
        "nw.audio.eq.bass_treble" => {
            let bass = param(params, "bass_db", 0.0, -20.0, 20.0);
            let treble = param(params, "treble_db", 0.0, -20.0, 20.0);
            format!("bass=g={},treble=g={}", fmt_num(bass), fmt_num(treble))
        }
        "nw.audio.eq.low_shelf" => {
            let g = param(params, "gain_db", 0.0, -20.0, 20.0);
            let f = param(params, "frequency_hz", 100.0, 20.0, 2000.0);
            format!("bass=g={}:f={}", fmt_num(g), fmt_num(f))
        }
        "nw.audio.eq.high_shelf" => {
            let g = param(params, "gain_db", 0.0, -20.0, 20.0);
            let f = param(params, "frequency_hz", 4000.0, 500.0, 18_000.0);
            format!("treble=g={}:f={}", fmt_num(g), fmt_num(f))
        }
        "nw.audio.eq.highpass" => {
            let f = param(params, "frequency_hz", 120.0, 10.0, 18_000.0);
            format!("highpass=f={}", fmt_num(f))
        }
        "nw.audio.eq.lowpass" => {
            let f = param(params, "frequency_hz", 8000.0, 100.0, 20_000.0);
            format!("lowpass=f={}", fmt_num(f))
        }
        "nw.audio.eq.high_low_pass" => {
            let hp = param(params, "highpass_hz", 80.0, 10.0, 10_000.0);
            let lp = param(params, "lowpass_hz", 12_000.0, hp + 50.0, 20_000.0);
            format!("highpass=f={},lowpass=f={}", fmt_num(hp), fmt_num(lp))
        }
        "nw.audio.eq.notch" | "nw.audio.eq.notch_bank" => {
            let f = param(params, "frequency_hz", 60.0, 20.0, 18_000.0);
            format!("bandreject=f={}:width_type=q:w=10", fmt_num(f))
        }
        "nw.audio.eq.parametric_band" => {
            let f = param(params, "frequency_hz", 1000.0, 20.0, 20_000.0);
            let q = param(params, "q", 1.0, 0.1, 20.0);
            let g = param(params, "gain_db", 0.0, -24.0, 24.0);
            format!(
                "equalizer=f={}:width_type=q:width={}:g={}",
                fmt_num(f),
                fmt_num(q),
                fmt_num(g)
            )
        }
        "nw.audio.eq.parametric_full"
        | "nw.audio.eq.graphic_10"
        | "nw.audio.eq.graphic_20"
        | "nw.audio.eq.graphic_30"
        | "nw.audio.eq.response_curve"
        | "nw.audio.eq.classical_iir" => {
            let low = param(params, "low_db", 0.0, -18.0, 18.0);
            let mid = param(params, "mid_db", 0.0, -18.0, 18.0);
            let high = param(params, "high_db", 0.0, -18.0, 18.0);
            format!(
                "equalizer=f=125:t=q:w=1:g={},equalizer=f=1000:t=q:w=1:g={},equalizer=f=8000:t=q:w=1:g={}",
                fmt_num(low),
                fmt_num(mid),
                fmt_num(high)
            )
        }

        // Dynamics
        "nw.audio.dynamics.compressor"
        | "nw.audio.dynamics.compressor_hard_knee"
        | "nw.audio.dynamics.multiband"
        | "nw.audio.dynamics.rack"
        | "nw.audio.dynamics.tube_style" => {
            let threshold = param(params, "threshold_db", -18.0, -60.0, 0.0);
            let ratio = param(params, "ratio", 4.0, 1.0, 20.0);
            let attack = param(params, "attack_ms", 10.0, 0.1, 2000.0);
            let release = param(params, "release_ms", 150.0, 1.0, 5000.0);
            format!(
                "acompressor=threshold={}dB:ratio={}:attack={}:release={}",
                fmt_num(threshold),
                fmt_num(ratio),
                fmt_num(attack),
                fmt_num(release)
            )
        }
        "nw.audio.dynamics.gate" => {
            let threshold = param(params, "threshold_db", -40.0, -80.0, 0.0);
            format!("agate=threshold={}dB:ratio=4:attack=5:release=100", fmt_num(threshold))
        }
        "nw.audio.dynamics.limiter" => {
            let limit = param(params, "limit_db", -1.0, -24.0, 0.0);
            // FFmpeg enables automatic makeup gain by default, undoing the selected ceiling.
            format!("alimiter=limit={}dB:level=0", fmt_num(limit))
        }

        // Cleanup
        "nw.audio.cleanup.declick" => "adeclick".to_owned(),
        "nw.audio.cleanup.deess" => "equalizer=f=6500:t=q:w=3:g=-4".to_owned(),
        "nw.audio.cleanup.dehum" => {
            let hz = param(params, "hum_hz", 60.0, 45.0, 65.0);
            format!(
                "bandreject=f={h}:t=q:w=15,bandreject=f={h2}:t=q:w=15",
                h = fmt_num(hz),
                h2 = fmt_num(hz * 2.0)
            )
        }
        "nw.audio.cleanup.denoise" => {
            let nr = param(params, "reduction_db", 12.0, 0.0, 48.0);
            format!("afftdn=nr={}", fmt_num(nr))
        }

        // Delay, Reverb & Modulation
        "nw.audio.delay.echo" | "nw.audio.delay.colored_echo" | "nw.audio.delay.multitap" => {
            let ms = param_int(params, "delay_ms", 250, 1, 5000);
            let decay = param(params, "decay", 0.4, 0.0, 0.95);
            format!("aecho=0.8:0.88:{ms}:{}", fmt_num(decay))
        }
        "nw.audio.reverb.studio" | "nw.audio.reverb.surround" => {
            "aecho=0.8:0.85:60|120|240:0.45|0.3|0.2".to_owned()
        }
        "nw.audio.reverb.convolution" => {
            notes.push("Convolution reverb requires a verified user impulse-response WAV input.".to_owned());
            "afir=dry=10:wet=5".to_owned()
        }
        "nw.audio.modulation" | "nw.audio.modulation.chorus_flanger" => {
            "chorus=0.6:0.9:50|60:0.4|0.32:0.25|0.4:2|2.3".to_owned()
        }
        "nw.audio.modulation.flanger" => "flanger=delay=2:depth=2:regen=0:speed=0.5".to_owned(),
        "nw.audio.modulation.phaser" => "aphaser=in_gain=0.4:out_gain=0.74:delay=3:decay=0.4:speed=0.5".to_owned(),

        // Distortion, Pitch & Presets
        "nw.audio.distortion" | "nw.audio.distortion.waveshaper" => {
            "asoftclip=type=tanh".to_owned()
        }
        "nw.audio.pitch.shift" => {
            let semitones = param(params, "semitones", 0.0, -24.0, 24.0);
            let pitch = 2.0_f64.powf(semitones / 12.0);
            format!("rubberband=pitch={}", fmt_num(pitch))
        }
        "nw.audio.preset.guitar_suite" => {
            "highpass=f=80,asoftclip=type=tanh,equalizer=f=2400:t=q:w=1.5:g=3,aecho=0.8:0.85:180:0.25".to_owned()
        }
        "nw.audio.preset.mastering" => {
            "acompressor=threshold=-18dB:ratio=2.5:attack=15:release=180,alimiter=limit=-1dB,loudnorm=I=-14:TP=-1:LRA=9".to_owned()
        }
        "nw.audio.preset.speech_enhance" => {
            "highpass=f=90,afftdn=nr=10,acompressor=threshold=-20dB:ratio=3:attack=10:release=150,loudnorm=I=-16:TP=-1.5:LRA=7".to_owned()
        }
        "nw.audio.preset.vocal_voicing" => {
            "highpass=f=85,equalizer=f=3200:t=q:w=1.2:g=2.5,acompressor=threshold=-18dB:ratio=3:attack=8:release=120".to_owned()
        }

        _ => "anull".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use crate::effect_lowering::lower_effect;
    use nw_domain::gpu_accel::GpuPolicy;
    use std::collections::BTreeMap;

    #[test]
    fn hard_limiter_retains_the_selected_sample_peak_ceiling() {
        let policy = GpuPolicy::default();
        let default = lower_effect(
            "nw.audio.dynamics.limiter",
            &BTreeMap::new(),
            &policy,
            1920,
            1080,
        )
        .unwrap();
        assert_eq!(default.filter_chain, "alimiter=limit=-1dB:level=0");
        for (requested, expected) in [
            (-12.0, "-12"),
            (-24.0, "-24"),
            (-40.0, "-24"),
            (0.0, "0"),
            (3.0, "0"),
        ] {
            let got = lower_effect(
                "nw.audio.dynamics.limiter",
                &BTreeMap::from([("limit_db".into(), requested)]),
                &policy,
                1920,
                1080,
            )
            .unwrap();
            assert_eq!(
                got.filter_chain,
                format!("alimiter=limit={expected}dB:level=0")
            );
            assert_eq!(got.media_kind, "audio");
            assert!(!got.gpu_accelerated);
        }
    }
}
