//! Explicit development mux routes. Actual verification remains mandatory.
use crate::admission;
use nw_domain::{
    DomainError, Result,
    mux::{CleanAction, CleanResolution, StreamKind},
    records::Asset,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputProfile {
    Matroska,
    WavePcm,
    SubRip,
    AvcMp4,
    QuickTimeMpeg4,
    IsoMp4Mpeg4,
    IsoMp4AvcAppend,
    IsoMp4Cover,
}
impl OutputProfile {
    pub fn from_output(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("mkv" | "mka") => Ok(Self::Matroska),
            Some("wav") => Ok(Self::WavePcm),
            Some("srt") => Ok(Self::SubRip),
            Some("mov") => Ok(Self::QuickTimeMpeg4),
            Some("mp4" | "m4v") => Ok(Self::IsoMp4Mpeg4),
            _ => Err(DomainError::new(
                "CONTAINER_UNQUALIFIED",
                "No admitted development preservation profile for this output container",
            )),
        }
    }
    pub fn muxer(self) -> &'static str {
        match self {
            Self::Matroska => "matroska",
            Self::WavePcm => "wav",
            Self::SubRip => "srt",
            Self::QuickTimeMpeg4 => "mov",
            Self::IsoMp4Mpeg4 | Self::IsoMp4AvcAppend | Self::AvcMp4 | Self::IsoMp4Cover => "mp4",
        }
    }
    pub fn scope(self) -> &'static str {
        match self {
            Self::Matroska => crate::preservation::SCOPE,
            Self::WavePcm => crate::audio_edit::SCOPE,
            Self::SubRip => crate::subrip_extract::SCOPE,
            Self::AvcMp4 => crate::avc_export::SCOPE,
            Self::IsoMp4Cover => crate::cover_add::mp4::SCOPE,
            Self::IsoMp4AvcAppend => crate::track_append::AVC_SCOPE,
            Self::QuickTimeMpeg4 | Self::IsoMp4Mpeg4 => ISO_SCOPE,
        }
    }
    pub fn admit(self, source: &Asset, outcome: &CleanResolution) -> Result<()> {
        if let Some(import) = &outcome.chapter_import {
            if self != Self::Matroska
                || !outcome.preservation.chapters
                || outcome.metadata_patch.is_some()
            {
                return Err(incompatible(
                    "Chapter import requires a Matroska output and one metadata policy",
                ));
            }
            let extent = source.probe.container_duration.ok_or_else(|| DomainError::new(
                "INVALID_CHAPTERS",
                "Register the source with a finite container duration before importing chapters",
            ))?;
            import.validate(Some(extent))?;
        }
        if let Some(patch) = &outcome.metadata_patch {
            patch.validate()?;
            if self != Self::Matroska {
                return Err(incompatible(
                    "This metadata patch route requires a Matroska output",
                ));
            }
        }
        if self == Self::AvcMp4 {
            return crate::avc_export::admit(source, outcome, "yuv420p");
        }
        if self == Self::IsoMp4Cover {
            return crate::cover_add::mp4::admit(source, outcome);
        }
        if self == Self::IsoMp4AvcAppend {
            nw_domain::track_append::avc_mp4_source_timescale(source)?;
            if outcome.streams != source.probe.streams || outcome.preservation != Default::default()
            {
                return Err(incompatible(
                    "The AVC append profile preserves the original picture, metadata and disposition",
                ));
            }
            return Ok(());
        }
        if self == Self::Matroska {
            if outcome.action == CleanAction::Remux
                && outcome.preservation.global_tags
                && source
                    .probe
                    .global_tags
                    .keys()
                    .any(|key| key.eq_ignore_ascii_case("duration"))
            {
                return Err(incompatible(
                    "Matroska remux cannot retain the authored global DURATION tag. Use an exact byte copy or explicitly strip global tags.",
                ));
            }
            return Ok(());
        }
        if self == Self::SubRip {
            return crate::subrip_extract::admit(source, outcome);
        }
        if self == Self::WavePcm {
            return if matches!(
                admission::frozen_demuxer(&source.probe.format)?,
                "matroska" | "wav" | "flac"
            ) && matches!(outcome.streams.as_slice(), [stream] if stream.kind == StreamKind::Audio && stream.codec == "pcm_s16le")
                && !outcome.preservation.global_tags
                && !outcome.preservation.stream_tags
                && !outcome.preservation.dispositions
                && !outcome.preservation.chapters
            {
                Ok(())
            } else {
                Err(incompatible(
                    "WAVE output requires the reviewed sample-domain PCM route",
                ))
            };
        }
        if admission::frozen_demuxer(&source.probe.format)? != "mov" {
            return Err(incompatible(
                "This MOV/MP4 route requires an original self-contained MOV-family source",
            ));
        }
        let extension = Path::new(&source.identity.path)
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        let same_family = match self {
            Self::QuickTimeMpeg4 => extension.as_deref() == Some("mov"),
            Self::IsoMp4Mpeg4 => matches!(extension.as_deref(), Some("mp4" | "m4v")),
            Self::Matroska
            | Self::WavePcm
            | Self::SubRip
            | Self::AvcMp4
            | Self::IsoMp4AvcAppend
            | Self::IsoMp4Cover => unreachable!(),
        };
        if !same_family {
            return Err(incompatible(
                "Review an output in the original MOV/MP4 container family; cross-family conversion is not admitted by this profile",
            ));
        }
        let (brand, compatible, vendor) = match self {
            Self::QuickTimeMpeg4 => ("qt  ", "qt  ", Some("FFMP")),
            Self::IsoMp4Mpeg4 => ("isom", "isomiso2mp41", None),
            Self::Matroska
            | Self::WavePcm
            | Self::SubRip
            | Self::AvcMp4
            | Self::IsoMp4AvcAppend
            | Self::IsoMp4Cover => unreachable!(),
        };
        let tags = &source.probe.global_tags;
        for (key, expected) in [
            ("major_brand", brand),
            ("minor_version", "512"),
            ("compatible_brands", compatible),
        ] {
            if tags.get(key).map(String::as_str) != Some(expected) {
                return Err(incompatible(
                    "Original brand/version metadata is outside this exact MOV/MP4 profile",
                ));
            }
        }
        if !outcome.preservation.global_tags || !outcome.preservation.stream_tags {
            return Err(incompatible(
                "This MOV/MP4 profile retains required original tags; metadata stripping requires a separately admitted technical-metadata policy",
            ));
        }
        if source
            .probe
            .chapters
            .as_array()
            .is_none_or(|chapters| !chapters.is_empty())
        {
            return Err(incompatible(
                "Nonempty MOV/MP4 chapter preservation requires its own qualified route",
            ));
        }
        if tags.keys().any(|key| {
            ![
                "major_brand",
                "minor_version",
                "compatible_brands",
                "encoder",
                "creation_time",
                "title",
                "artist",
                "album",
                "comment",
                "copyright",
                "date",
                "description",
                "genre",
                "composer",
            ]
            .contains(&key.as_str())
        }) {
            return Err(incompatible(
                "An authored global tag has no admitted MOV/MP4 preservation mapping",
            ));
        }
        if outcome.streams.is_empty() {
            return Err(incompatible("A retained ordinary video stream is required"));
        }
        for stream in &outcome.streams {
            if stream.kind != StreamKind::Video
                || stream.attached_picture()
                || stream.codec != "mpeg4"
            {
                return Err(incompatible(
                    "This initial MOV/MP4 packet-copy profile admits ordinary MPEG-4 Part 2 video; retained audio, covers, subtitles, attachments, data and other codecs require their own preservation routes",
                ));
            }
            if stream.dispositions.iter().any(|value| value != "default") {
                return Err(incompatible(
                    "A retained disposition has no admitted MOV/MP4 preservation mapping",
                ));
            }
            if stream.tags.keys().any(|key| {
                !["language", "title", "handler_name", "vendor_id", "encoder"]
                    .contains(&key.as_str())
            }) {
                return Err(incompatible(
                    "An authored stream tag has no admitted MOV/MP4 preservation mapping",
                ));
            }
            let language = stream.tags.get("language").ok_or_else(|| {
                incompatible("The retained MOV/MP4 stream requires an explicit original language")
            })?;
            if language.len() != 3 || !language.bytes().all(|byte| byte.is_ascii_lowercase()) {
                return Err(incompatible(
                    "MOV/MP4 language requires an admitted lowercase three-letter code",
                ));
            }
            if stream.tags.get("title").is_some_and(String::is_empty) {
                return Err(incompatible(
                    "An empty MOV/MP4 title cannot be retained as an authored value; choose an explicit clear",
                ));
            }
            if stream.tags.get("vendor_id").map(String::as_str) != vendor
                || stream
                    .tags
                    .get("encoder")
                    .is_some_and(|value| value.len() > 31)
                || stream
                    .tags
                    .get("handler_name")
                    .is_some_and(|value| value.len() > 255)
            {
                return Err(incompatible(
                    "A required MOV/MP4 vendor or length-limited label cannot be reproduced exactly",
                ));
            }
        }
        if !outcome.streams[0].dispositions.contains("default") {
            return Err(incompatible(
                "This MOV/MP4 route requires the original retained primary video default; it never silently promotes another track",
            ));
        }
        Ok(())
    }
}
const ISO_SCOPE: &str = "Original-family MOV/MP4 MPEG-4 Part 2 ordinary video packet-copy profile. Full per-stream packet payload, exact original-clock timestamps, flags, codec/extradata, exposed side data and all authored stream/global tags must match before publication. Reviewed source brands/vendor/default dispositions remain exact. Unambiguous MOV/MP4 track name metadata is the canonical title; raw tags remain in the source probe details and dual name/title records are incompatible. No undefined-language omission or duration-tag rewrite is admitted for this profile. Generated container encoder metadata is permitted only where no authored value is retained. Nonempty chapters, metadata stripping, other codecs/stream categories, cross-family conversion and decoded reframing require separate preservation routes.";
fn incompatible(message: &str) -> DomainError {
    DomainError::new("INCOMPATIBLE_PRESERVATION", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nw_domain::{mux::*, records::*};
    use std::collections::{BTreeMap, BTreeSet};
    fn fixture() -> (Asset, CleanResolution) {
        let streams = vec![Stream {
            index: 0,
            kind: StreamKind::Video,
            codec: "mpeg4".into(),
            tags: BTreeMap::from([
                ("language".into(), "und".into()),
                ("encoder".into(), "Preserved encoder".into()),
            ]),
            dispositions: BTreeSet::from(["default".into()]),
        }];
        let source = Asset {
            source_object: None,
            display_name: "source.mp4".into(),
            id: "a".into(),
            creator: "owner".into(),
            identity: FileIdentity {
                path: "/source.mp4".into(),
                bytes: "1".into(),
                sha256: "0".repeat(64),
            },
            probe: MediaProbe {
                probe_timeout: None,
                streams: streams.clone(),
                stream_details: BTreeMap::new(),
                format: "mov,mp4,m4a,3gp,3g2,mj2".into(),
                container_duration: None,
                global_tags: BTreeMap::from([
                    ("major_brand".into(), "isom".into()),
                    ("minor_version".into(), "512".into()),
                    ("compatible_brands".into(), "isomiso2mp41".into()),
                ]),
                chapters: serde_json::json!([]),
                verification_scope: "Synthetic profile admission only".into(),
            },
        };
        let resolution = CleanResolution {
            action: CleanAction::Remux,
            streams,
            outcomes: vec![],
            reasons: vec![],
            warnings: vec![],
            preservation: Preservation::default(),
            metadata_patch: None,
            chapter_import: None,
        };
        (source, resolution)
    }
    fn check_standalone_subrip() {
        let (mut source, _) = fixture();
        source.probe.format = "matroska,webm".into();
        let subtitle = &mut source.probe.streams[0];
        subtitle.kind = StreamKind::Subtitle;
        subtitle.codec = "subrip".into();
        source
            .probe
            .stream_details
            .insert(0, serde_json::json!({"time_base": "1/1000"}));
        let standalone = OutputProfile::from_output(Path::new("/output.srt")).unwrap();
        let review = crate::subrip_extract::resolve(&source.probe.streams, 0).unwrap();
        standalone.admit(&source, &review).unwrap();
        let standard = extract_one(&source.probe.streams, 0).unwrap();
        assert!(standalone.admit(&source, &standard).is_err());

        source.probe.stream_details.get_mut(&0).unwrap()["time_base"] =
            serde_json::json!("1/90000");
        assert!(standalone.admit(&source, &review).is_err());
        for codec in ["ass", "hdmv_pgs_subtitle"] {
            source.probe.streams[0].codec = codec.into();
            let result = crate::subrip_extract::resolve(&source.probe.streams, 0);
            assert_eq!(result.unwrap_err().code, "INCOMPATIBLE_PRESERVATION");
        }
    }

    #[test]
    fn iso_profile_refuses_unrepresentable_tags_streams_defaults_and_brand_changes() {
        check_standalone_subrip();
        let profile = OutputProfile::from_output(Path::new("/output.mp4")).unwrap();
        let (source, resolution) = fixture();
        profile.admit(&source, &resolution).unwrap();
        let mut changed = resolution.clone();
        changed.streams[0]
            .tags
            .insert("review_note".into(), "Must not disappear".into());
        assert_eq!(
            profile.admit(&source, &changed).unwrap_err().code,
            "INCOMPATIBLE_PRESERVATION"
        );
        changed = resolution.clone();
        changed.streams[0]
            .tags
            .insert("name".into(), "Original name".into());
        changed.streams[0]
            .tags
            .insert("title".into(), "Separate title".into());
        assert!(profile.admit(&source, &changed).is_err());
        changed = resolution.clone();
        changed.streams[0]
            .tags
            .insert("vendor_id".into(), "[0][0][0][0]".into());
        assert!(profile.admit(&source, &changed).is_err());
        changed = resolution.clone();
        changed.streams[0].codec = "h264".into();
        assert!(profile.admit(&source, &changed).is_err());
        changed = resolution.clone();
        changed.streams[0].dispositions.clear();
        assert!(profile.admit(&source, &changed).is_err());
        let mut changed_source = source.clone();
        changed_source
            .probe
            .global_tags
            .insert("major_brand".into(), "avc1".into());
        assert!(profile.admit(&changed_source, &resolution).is_err());
        changed_source = source.clone();
        changed_source.identity.path = "/source.mov".into();
        assert!(profile.admit(&changed_source, &resolution).is_err());
        changed = resolution;
        changed.preservation.stream_tags = false;
        assert!(profile.admit(&source, &changed).is_err());
    }
}
