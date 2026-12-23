//! FFmWiz's original-container preflight for stream-copy track additions.

#![forbid(unsafe_code)]

const MP4_LIKE: &[&str] = &["mp4", "m4a", "m4v", "mov", "ismv"];
const MATROSKA: &[&str] = &["mkv", "mk3d", "mka"];
const MPEG_TS: &[&str] = &["ts", "m2ts", "mts"];

fn supported_audio(extension: &str) -> Option<&'static [&'static str]> {
    if MATROSKA.contains(&extension) {
        return None;
    }
    if MP4_LIKE.contains(&extension) {
        return Some(&["aac", "mp3", "mp4a", "ac3", "eac3", "alac", "flac", "opus"]);
    }
    if MPEG_TS.contains(&extension) {
        return Some(&["aac", "ac3", "eac3", "mp2", "mp3", "dts", "truehd"]);
    }
    match extension {
        "webm" => Some(&["opus", "vorbis"]),
        "avi" => Some(&[
            "aac",
            "ac3",
            "eac3",
            "mp2",
            "mp3",
            "pcm_s16le",
            "pcm_s24le",
            "pcm_u8",
        ]),
        _ => None,
    }
}

fn supported_subtitles(extension: &str) -> Option<&'static [&'static str]> {
    if MATROSKA.contains(&extension) {
        return None;
    }
    if MP4_LIKE.contains(&extension) {
        return Some(&["mov_text", "tx3g"]);
    }
    if MPEG_TS.contains(&extension) {
        return Some(&["dvb_subtitle", "dvbsub", "hdmv_pgs_subtitle", "pgs"]);
    }
    Some(if extension == "webm" {
        &["webvtt"]
    } else {
        &[]
    })
}

pub fn preflight_track_additions(
    extension: String,
    first_audio: Vec<String>,
    first_subtitle: Vec<String>,
    second_audio: Vec<String>,
    second_subtitle: Vec<String>,
) -> Result<Vec<String>, String> {
    let tracks = [
        (&first_audio, &first_subtitle),
        (&second_audio, &second_subtitle),
    ];
    let groups = [
        &first_audio,
        &first_subtitle,
        &second_audio,
        &second_subtitle,
    ];
    if extension.len() > 12
        || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        || groups.iter().map(|list| list.len()).sum::<usize>() > 32
        || groups.into_iter().flatten().any(|codec| {
            codec.len() > 64
                || !codec
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        })
    {
        return Ok(vec!["Invalid compatibility input".into()]);
    }
    let extension = if extension.is_empty() {
        "mkv".to_owned()
    } else {
        extension.to_ascii_lowercase()
    };
    let allowed_audio = supported_audio(&extension);
    let allowed_subtitles = supported_subtitles(&extension);
    let mut errors = Vec::new();
    for (name, (audio, subtitles)) in ["first.m4a", "second.mkv"].into_iter().zip(tracks) {
        for (kind, codecs, allowed) in [
            ("audio", audio, allowed_audio),
            ("subtitle", subtitles, allowed_subtitles),
        ] {
            if let Some(allowed) = allowed {
                for codec in codecs {
                    let codec = if codec.is_empty() {
                        "unknown".to_owned()
                    } else {
                        codec.to_ascii_lowercase()
                    };
                    if !allowed.contains(&codec.as_str()) {
                        errors.push(format!(
                            "{name}: {kind} codec {codec} cannot be safely stream-copied into .{extension}."
                        ));
                    }
                }
            }
        }
    }
    Ok(errors)
}
