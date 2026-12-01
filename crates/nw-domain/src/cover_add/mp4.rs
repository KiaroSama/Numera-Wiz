//! Admission for the MP4 cover writer's proved timed-media profile.
use super::unsupported;
use crate::{
    Result,
    mux::{Stream, StreamKind},
    records::Asset,
};
use serde_json::Value;
use std::path::Path;

pub(super) fn filename_has_mp4(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("mp4"))
}

pub(super) fn source_timescale(source: &Asset) -> Result<u32> {
    let unqualified = || {
        unsupported(
            "MP4 cover addition requires an original isom MP4 with default H.264 High and optional stereo AAC LC, no chapters or covers, and supported tags",
        )
    };
    let probe = &source.probe;
    if !filename_has_mp4(&source.identity.path)
        || !matches!(probe.format.as_str(), "mov" | "mov,mp4,m4a,3gp,3g2,mj2")
        || !probe.chapters.as_array().is_some_and(Vec::is_empty)
        || ![
            ("major_brand", "isom"),
            ("minor_version", "512"),
            ("compatible_brands", "isomiso2avc1mp41"),
        ]
        .into_iter()
        .all(|(name, value)| probe.global_tags.get(name).map(String::as_str) == Some(value))
        || probe.global_tags.keys().any(|key| {
            !matches!(
                key.as_str(),
                "major_brand"
                    | "minor_version"
                    | "compatible_brands"
                    | "creation_time"
                    | "encoder"
                    | "title"
                    | "artist"
                    | "date"
                    | "comment"
            )
        })
        || probe
            .global_tags
            .get("creation_time")
            .is_some_and(|value| value.contains(';'))
    {
        return Err(unqualified());
    }
    let video = match probe.streams.as_slice() {
        [video] => video,
        [video, audio] => {
            let aac = probe.stream_details.get(&1).ok_or_else(unqualified)?;
            if !matches_track(audio, 1, StreamKind::Audio, "aac")
                || aac["id"] != "0x2"
                || aac["codec_tag_string"] != "mp4a"
                || !matches_profile(&aac["profile"], "LC", 1)
                || aac["sample_rate"] != "48000"
                || aac["channels"] != 2
                || aac["channel_layout"] != "stereo"
                || aac["time_base"] != "1/48000"
            {
                return Err(unqualified());
            }
            video
        }
        _ => return Err(unqualified()),
    };
    let avc = probe.stream_details.get(&0).ok_or_else(unqualified)?;
    if !matches_track(video, 0, StreamKind::Video, "h264")
        || avc["id"] != "0x1"
        || avc["codec_tag_string"] != "avc1"
        || !matches_profile(&avc["profile"], "High", 100)
        || avc["pix_fmt"] != "yuv420p"
        || !(avc["is_avc"] == true || avc["is_avc"] == "true")
        || !(avc["nal_length_size"] == "4" || avc["nal_length_size"] == 4)
    {
        return Err(unqualified());
    }
    avc["time_base"]
        .as_str()
        .and_then(|value| value.strip_prefix("1/"))
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|value| (1..=i32::MAX as u32).contains(value))
        .ok_or_else(|| unsupported("The original MP4 video clock has no exact supported timescale"))
}

fn matches_profile(value: &Value, name: &str, number: u64) -> bool {
    value
        .as_str()
        .is_some_and(|value| value == name || value.parse::<u64>() == Ok(number))
        || value.as_u64() == Some(number)
}

fn matches_track(stream: &Stream, index: u32, kind: StreamKind, codec: &str) -> bool {
    stream.index == index
        && stream.kind == kind
        && stream.codec == codec
        && stream.dispositions.len() == 1
        && stream.dispositions.contains("default")
        && stream.tags.get("language").is_some_and(|lang| {
            lang.len() == 3 && lang.bytes().all(|byte| byte.is_ascii_lowercase())
        })
        && stream.tags.keys().all(|name| {
            matches!(
                name.as_str(),
                "creation_time" | "language" | "handler_name" | "encoder"
            )
        })
}
