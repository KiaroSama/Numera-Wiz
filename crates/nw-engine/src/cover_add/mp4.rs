//! Review and verify MP4 edits through the muxer's cover-art stream disposition.
use super::{IMAGE, OutputProfile, lower_remux};
use crate::{admission, registered_object};
use nw_domain::{
    DomainError, Result,
    cover_add::{self, Target, mp4_source_timescale},
    cover_edit,
    cover_extract::ImageFormat,
    mux::{CleanResolution, Preservation},
    records::{Asset, FileIdentity, MediaProbe, Plan},
};
use nw_platform::files::SourceStamp;
use std::{fs::File, path::Path};
use tokio_util::sync::CancellationToken;

pub(crate) const SCOPE: &str = "Preserve the original MP4 timed tracks, complete reported codec metadata, packet payloads and clocks, dispositions and supported tags. Verify one new trailing attached picture with the exact registered encoded image bytes.";

pub(crate) fn admit(source: &Asset, resolution: &CleanResolution) -> Result<()> {
    if let Some((cover, timed)) = source.probe.streams.split_last()
        && cover.attached_picture()
    {
        cover_edit::covered_mp4_source_timescale(source)?;
        let keep = Preservation {
            attached_pictures: false,
            ..Preservation::default()
        };
        if resolution.streams.as_slice() == timed && resolution.preservation == keep {
            return Ok(());
        }
        return Err(DomainError::new(
            "COVER_UNSUPPORTED",
            "MP4 cover editing must preserve the timed tracks, tags and dispositions",
        ));
    }
    mp4_source_timescale(source)?;
    if resolution.streams != source.probe.streams || resolution.preservation != Default::default() {
        return Err(DomainError::new(
            "COVER_UNSUPPORTED",
            "MP4 cover addition must preserve every original track, tag and disposition",
        ));
    }
    Ok(())
}

pub(crate) fn original_format(source: &Asset) -> Result<ImageFormat> {
    source
        .probe
        .streams
        .last()
        .and_then(|stream| ImageFormat::for_extraction(&source.probe.format, stream))
        .ok_or_else(unsupported_original)
}

pub(crate) fn review_source(
    source: &Asset,
    expected: Option<ImageFormat>,
    cancel: &CancellationToken,
) -> Result<()> {
    let stamp = SourceStamp::capture_resolved(Path::new(&source.identity.path))?;
    stamp.require_object(registered_object(source)?)?;
    verify_source(&mut stamp.try_clone_file()?, expected, cancel)?;
    stamp.revalidate()
}

pub(crate) fn verify_source(
    file: &mut File,
    expected: Option<ImageFormat>,
    cancel: &CancellationToken,
) -> Result<()> {
    let observed = admission::mp4_cover::inspect(file, cancel)?;
    if observed.map(|atom| atom.format) != expected {
        return Err(unsupported_original());
    }
    Ok(())
}

pub(crate) fn verify_source_identity(
    stamp: &SourceStamp,
    expected: &FileIdentity,
    cancel: &CancellationToken,
) -> Result<()> {
    let bytes = stamp.byte_len()?;
    if bytes.to_string() != expected.bytes || stamp.identity_with_limit(cancel, bytes)? != *expected
    {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "The held MP4 bytes no longer match the registered source",
        ));
    }
    Ok(())
}

fn unsupported_original() -> DomainError {
    DomainError::new(
        "COVER_UNSUPPORTED",
        "The original MP4 cover atoms differ from the reviewed trailing picture",
    )
}

pub(crate) fn expected_cover(plan: &Plan) -> Result<Option<admission::mp4_cover::CoverAtom>> {
    plan.cover_to_attach()
        .map(|cover| {
            Ok(admission::mp4_cover::CoverAtom {
                format: cover.format,
                bytes: cover.payload_bytes()?,
                sha256: cover.source.identity.sha256.clone(),
            })
        })
        .transpose()
}

pub(crate) fn verify_output(
    mut file: File,
    expected: Option<admission::mp4_cover::CoverAtom>,
    cancel: &CancellationToken,
) -> Result<admission::Input> {
    let invalid = || {
        DomainError::new(
            "VERIFICATION_FAILED",
            "The staged MP4 cover atoms differ from the exact reviewed output",
        )
    };
    let observed = admission::mp4_cover::inspect(&mut file, cancel).map_err(|error| {
        if error.code == "COVER_UNSUPPORTED" {
            invalid()
        } else {
            error
        }
    })?;
    if observed != expected {
        return Err(invalid());
    }
    let input = admission::from_file(file, cancel)?;
    if input.demuxer != "mov" {
        return Err(invalid());
    }
    Ok(input)
}

pub(super) fn invocation(plan: &Plan) -> Result<Vec<String>> {
    let target = if plan.cover_edit.is_some() {
        cover_edit::target(&plan.source, &plan.output)
    } else {
        cover_add::target(&plan.source, &plan.output)
    }?;
    let Target::Mp4 { video_timescale } = target else {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "Missing reviewed MP4 cover target",
        ));
    };
    let mut args = lower_remux(&plan.source, &plan.resolution, OutputProfile::IsoMp4Cover)?;
    if let Some(cover) = plan.cover_to_attach() {
        attach(&mut args, cover.format, plan.resolution.streams.len());
    } else if plan.cover_edit.is_none() {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "Missing reviewed MP4 cover addition",
        ));
    }
    let footer = args.len() - 3;
    args.splice(
        footer..footer,
        [
            "-use_editlist".into(),
            "1".into(),
            "-video_track_timescale".into(),
            video_timescale.to_string(),
        ],
    );
    Ok(args)
}

fn attach(args: &mut Vec<String>, format: ImageFormat, output_index: usize) {
    let demuxer = match format {
        ImageFormat::Png => "png_pipe",
        ImageFormat::Jpeg => "jpeg_pipe",
    };
    let image_input = args
        .iter()
        .position(|arg| arg == "fd:")
        .expect("Held primary input")
        + 1;
    args.splice(
        image_input..image_input,
        [
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            demuxer,
            "-f",
            demuxer,
            "-i",
            IMAGE,
        ]
        .map(str::to_owned),
    );
    let map_end = args
        .iter()
        .position(|arg| arg == "-c")
        .expect("Primary stream-copy map");
    args.splice(map_end..map_end, ["-map", "1:0"].map(str::to_owned));
    let footer = args.len() - 3;
    args.splice(
        footer..footer,
        [
            format!("-map_metadata:s:{output_index}"),
            "-1".into(),
            format!("-disposition:{output_index}"),
            "attached_pic".into(),
        ],
    );
}

fn canonical_stream_details(value: &serde_json::Value) -> serde_json::Value {
    let mut normalized = value.clone();
    if let Some(map) = normalized.as_object_mut() {
        // Derived ffprobe display estimates can shift by 1 stts tick on non-exact timescales
        // even when time_base, duration_ts, nb_frames, r_frame_rate, and every packet match.
        map.remove("avg_frame_rate");
        map.remove("bit_rate");
    }
    normalized
}

pub(crate) fn verify_original(source: &MediaProbe, output: &MediaProbe) -> Result<()> {
    if output.format != source.format
        || output.global_tags != source.global_tags
        || source
            .streams
            .iter()
            .filter(|stream| !stream.attached_picture())
            .any(|stream| {
                source
                    .stream_details
                    .get(&stream.index)
                    .is_none_or(|original| {
                        output
                            .stream_details
                            .get(&stream.index)
                            .map(canonical_stream_details)
                            != Some(canonical_stream_details(original))
                    })
            })
    {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Original MP4 tags, codec parameters or exact track time base changed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nw_domain::mux::{Stream, StreamKind};
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    fn sample_probe(
        avg_rate: &str,
        bit_rate: &str,
        time_base: &str,
        duration_ts: i64,
    ) -> MediaProbe {
        let mut details = BTreeMap::new();
        details.insert(
            0,
            json!({
                "index": 0,
                "codec_name": "h264",
                "time_base": time_base,
                "duration_ts": duration_ts,
                "nb_frames": "30",
                "r_frame_rate": "30000/1001",
                "avg_frame_rate": avg_rate,
                "bit_rate": bit_rate,
                "tags": { "language": "eng" },
            }),
        );
        MediaProbe {
            format: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            streams: vec![Stream {
                index: 0,
                kind: StreamKind::Video,
                codec: "h264".into(),
                tags: BTreeMap::from([("language".into(), "eng".into())]),
                dispositions: BTreeSet::from(["default".into()]),
            }],
            global_tags: BTreeMap::from([("title".into(), "demo".into())]),
            chapters: json!([]),
            container_duration: None,
            stream_details: details,
            probe_timeout: None,
            verification_scope: "test".into(),
        }
    }

    #[test]
    fn verify_original_allows_only_derived_rate_estimate_shift() {
        let src = sample_probe("30000/1001", "131852", "1/1000", 1001);
        let derived_shift = sample_probe("5000/167", "131720", "1/1000", 1001);
        assert!(verify_original(&src, &derived_shift).is_ok());

        let changed_tb = sample_probe("30000/1001", "131852", "1/30000", 1001);
        assert!(verify_original(&src, &changed_tb).is_err());

        let changed_dur = sample_probe("30000/1001", "131852", "1/1000", 1002);
        assert!(verify_original(&src, &changed_dur).is_err());
    }
}
