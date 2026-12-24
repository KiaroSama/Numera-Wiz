//! Attach FFmpeg 9.1 filtergraph and `argv_preview` plans (`R21`) to media-producing
//! mandate responses using `nw_engine::mandate_media`.
use nw_engine::mandate_media::{audio_mix, visual_ops};
use serde_json::{Map, Value, json};

fn num(params: &Value, keys: &[&str], default: f64) -> f64 {
    for key in keys {
        if let Some(v) = params.get(*key).and_then(Value::as_f64)
            && v.is_finite()
        {
            return v;
        }
    }
    default
}

fn u64_val(params: &Value, keys: &[&str], default: u64) -> u64 {
    for key in keys {
        if let Some(v) = params.get(*key).and_then(Value::as_u64) {
            return v;
        }
    }
    default
}

fn str_val<'a>(params: &'a Value, keys: &[&str], default: &'a str) -> &'a str {
    for key in keys {
        if let Some(s) = params.get(*key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return s;
        }
    }
    default
}

fn plan_object(filter_flag: &str, filtergraph: String, kind: &str) -> Value {
    json!({
        "engine": "ffmpeg-9.1",
        "kind": kind,
        "filtergraph": filtergraph,
        "argv_preview": ["ffmpeg", "-hide_banner", "-i", "<input>", filter_flag, filtergraph, "<output>"]
    })
}

fn build_audio_plan(command_id: &str, params: &Value) -> Option<Value> {
    if command_id.starts_with("mixer.") || command_id.starts_with("audio.gain") {
        let gain_db = num(params, &["gain_db", "volume_db", "level_db"], 0.0).clamp(-96.0, 24.0);
        let pan = num(params, &["pan", "balance"], 0.0).clamp(-1.0, 1.0);
        let mute = params.get("mute").and_then(Value::as_bool).unwrap_or(false);
        let graph = audio_mix::lower_mixer_graph(gain_db, pan, mute, &[]).ok()?;
        return Some(plan_object("-filter_complex", graph, "audio_mixer"));
    }
    if command_id.contains("duck") || command_id.contains("sidechain") {
        let thresh = num(params, &["threshold_db", "threshold"], -20.0).clamp(-60.0, 0.0);
        let ratio = num(params, &["ratio"], 4.0).clamp(1.0, 20.0);
        let attack = u64_val(params, &["attack_ms", "attack"], 50).clamp(1, 2000);
        let release = u64_val(params, &["release_ms", "release"], 400).clamp(1, 9000);
        let graph = audio_mix::lower_ducking_graph(thresh, ratio, attack, release).ok()?;
        return Some(plan_object("-filter_complex", graph, "audio_ducking"));
    }
    if command_id.contains("loudness") || command_id.contains("normalize") {
        let target = num(params, &["target_lufs", "lufs"], -16.0).clamp(-70.0, -5.0);
        let tp = num(params, &["true_peak_db", "true_peak"], -1.0).clamp(-9.0, 0.0);
        let graph = audio_mix::lower_loudness_match(target, tp).ok()?;
        return Some(plan_object("-af", graph, "audio_loudness"));
    }
    if command_id.contains("remix") {
        let segments = u64_val(params, &["segment_count", "segments"], 2).clamp(1, 64) as usize;
        let xfade = u64_val(params, &["crossfade_ms", "fade_ms"], 250).clamp(0, 5000);
        let graph = audio_mix::lower_music_remix(segments, xfade).ok()?;
        return Some(plan_object("-filter_complex", graph, "audio_remix"));
    }
    if command_id.starts_with("captions.burn") || command_id.starts_with("captions.export") {
        let fmt = str_val(params, &["format", "subtitle_format"], "srt");
        let path = str_val(params, &["subtitle_path", "path"], "captions.srt");
        let graph = audio_mix::lower_caption_burn(fmt, path).ok()?;
        return Some(plan_object("-vf", graph, "caption_burn"));
    }
    if command_id.starts_with("narration.") {
        let text = str_val(params, &["text", "script"], "Numera Wiz narration");
        let voice = str_val(params, &["voice"], "kal");
        let graph = audio_mix::lower_narration_synthesis(text, voice).ok()?;
        return Some(plan_object("-f lavfi -i", graph, "narration_tts"));
    }
    if command_id.starts_with("audio.") {
        let graph = audio_mix::lower_loudness_match(-16.0, -1.0).ok()?;
        return Some(plan_object("-af", graph, "audio_chain"));
    }
    None
}

fn build_visual_plan(command_id: &str, params: &Value) -> Option<Value> {
    if command_id.starts_with("assets.luts.") || command_id.starts_with("color.") {
        let lut = params.get("path").and_then(Value::as_str);
        let exp = num(params, &["exposure"], 0.0);
        let con = num(params, &["contrast"], 1.0);
        let sat = num(params, &["saturation"], 1.0);
        let kelvin = num(params, &["temp_kelvin", "temperature"], 6500.0);
        let graph = visual_ops::lower_lut_and_color_chain(lut, exp, con, sat, kelvin);
        return Some(plan_object("-vf", graph, "color_lut"));
    }
    if command_id.starts_with("graphics.") {
        let kind = str_val(params, &["kind", "shape"], "text");
        let text = str_val(params, &["text", "label"], "Numera Wiz");
        let x = num(params, &["x"], 24.0) as i32;
        let y = num(params, &["y"], 24.0) as i32;
        let w = u64_val(params, &["width", "w"], 320) as u32;
        let h = u64_val(params, &["height", "h"], 80) as u32;
        let size = u64_val(params, &["font_size", "size"], 32) as u32;
        let color = str_val(params, &["color", "color_hex"], "#FFFFFF");
        let graph = visual_ops::lower_graphic_layer(kind, text, x, y, w, h, size, color);
        return Some(plan_object("-vf", graph, "graphic_layer"));
    }
    if command_id.starts_with("masks.") {
        let feather = num(params, &["feather", "blur"], 4.0);
        let invert = params
            .get("invert")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let graph = visual_ops::lower_mask_composite(feather, invert);
        return Some(plan_object("-filter_complex", graph, "mask_composite"));
    }
    if command_id.starts_with("proxy.") || command_id.contains(".proxy") {
        let w = u64_val(params, &["width", "w"], 1280) as u32;
        let h = u64_val(params, &["height", "h"], 720) as u32;
        let prefer_gpu = params
            .get("prefer_gpu")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let graph = visual_ops::lower_proxy_transcode(w, h, prefer_gpu);
        return Some(plan_object("-vf", graph, "proxy_transcode"));
    }
    if command_id.starts_with("multicam.") {
        let cols = u64_val(params, &["cols", "columns"], 2) as u32;
        let rows = u64_val(params, &["rows"], 2) as u32;
        let tw = u64_val(params, &["tile_width", "tile_w"], 320) as u32;
        let th = u64_val(params, &["tile_height", "tile_h"], 180) as u32;
        let graph = visual_ops::lower_multicam_grid(cols, rows, tw, th);
        return Some(plan_object("-filter_complex", graph, "multicam_grid"));
    }
    if command_id.contains("waveform") {
        let w = u64_val(params, &["width", "w"], 1024) as u32;
        let h = u64_val(params, &["height", "h"], 256) as u32;
        let color = str_val(params, &["color", "color_hex"], "#38BDF8");
        let graph = visual_ops::lower_waveform_image(w, h, color);
        return Some(plan_object("-filter_complex", graph, "waveform_image"));
    }
    None
}

/// Attach a structured `ffmpeg_plan` field (`R21`) whenever `command_id` maps to a
/// media-producing `nw_engine::mandate_media` pipeline.
pub fn attach_ffmpeg_plan(command_id: &str, params: &Value, map: &mut Map<String, Value>) {
    if map.contains_key("ffmpeg_plan") {
        return;
    }
    let plan =
        build_audio_plan(command_id, params).or_else(|| build_visual_plan(command_id, params));
    if let Some(value) = plan {
        map.insert("ffmpeg_plan".to_owned(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attach(command_id: &str, params: Value) -> Map<String, Value> {
        let mut map = Map::new();
        attach_ffmpeg_plan(command_id, &params, &mut map);
        map
    }

    #[test]
    fn attaches_audio_and_caption_plans() {
        let mixer = attach("mixer.strip.set", json!({"gain_db": -3.0, "pan": 0.2}));
        assert_eq!(mixer["ffmpeg_plan"]["kind"], "audio_mixer");
        assert!(
            mixer["ffmpeg_plan"]["filtergraph"]
                .as_str()
                .unwrap()
                .contains("pan=stereo")
        );

        let duck = attach(
            "audio.ducking.apply",
            json!({"threshold_db": -18.0, "ratio": 5.0}),
        );
        assert_eq!(duck["ffmpeg_plan"]["kind"], "audio_ducking");

        let loud = attach("audio.loudness.match", json!({"target_lufs": -14.0}));
        assert_eq!(loud["ffmpeg_plan"]["kind"], "audio_loudness");

        let remix = attach(
            "audio.music.remix",
            json!({"segment_count": 3, "crossfade_ms": 200}),
        );
        assert_eq!(remix["ffmpeg_plan"]["kind"], "audio_remix");

        let burn = attach(
            "captions.burn",
            json!({"format": "srt", "path": "demo.srt"}),
        );
        assert_eq!(burn["ffmpeg_plan"]["kind"], "caption_burn");

        let tts = attach(
            "narration.generate",
            json!({"text": "Ready", "voice": "kal"}),
        );
        assert_eq!(tts["ffmpeg_plan"]["kind"], "narration_tts");

        let generic = attach("audio.eq.preset", json!({}));
        assert_eq!(generic["ffmpeg_plan"]["kind"], "audio_chain");
    }

    #[test]
    fn attaches_visual_and_multicam_plans_and_skips_unrelated() {
        let lut = attach(
            "assets.luts.import",
            json!({"path": "look.cube", "contrast": 1.1}),
        );
        assert_eq!(lut["ffmpeg_plan"]["kind"], "color_lut");

        let gfx = attach(
            "graphics.text.add",
            json!({"kind": "text", "text": "Title"}),
        );
        assert_eq!(gfx["ffmpeg_plan"]["kind"], "graphic_layer");

        let mask = attach("masks.apply", json!({"feather": 6.0, "invert": true}));
        assert_eq!(mask["ffmpeg_plan"]["kind"], "mask_composite");

        let proxy = attach(
            "proxy.create",
            json!({"width": 640, "height": 360, "prefer_gpu": false}),
        );
        assert_eq!(proxy["ffmpeg_plan"]["kind"], "proxy_transcode");

        let mc = attach("multicam.grid.build", json!({"cols": 2, "rows": 2}));
        assert_eq!(mc["ffmpeg_plan"]["kind"], "multicam_grid");

        let wave = attach(
            "analysis.waveform.render",
            json!({"width": 800, "height": 200}),
        );
        assert_eq!(wave["ffmpeg_plan"]["kind"], "waveform_image");

        let skipped = attach("app.about", json!({}));
        assert!(!skipped.contains_key("ffmpeg_plan"));

        let mut preserved = Map::new();
        preserved.insert("ffmpeg_plan".to_owned(), json!({"custom": true}));
        attach_ffmpeg_plan("mixer.strip.set", &json!({}), &mut preserved);
        assert_eq!(preserved["ffmpeg_plan"]["custom"], json!(true));
    }
}
