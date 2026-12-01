//! Attach one verified still via the MP4 muxer's cover-art stream disposition.
use super::{IMAGE, OutputProfile, lower_remux};
use nw_domain::{
    DomainError, Result,
    cover_add::{Target, mp4_source_timescale, target},
    cover_extract::ImageFormat,
    mux::CleanResolution,
    records::{Asset, MediaProbe, Plan},
};

pub(crate) const SCOPE: &str = "Preserve the original MP4 timed tracks, complete reported codec metadata, packet payloads and clocks, dispositions and supported tags. Verify one new trailing attached picture with the exact registered encoded image bytes.";

pub(crate) fn admit(source: &Asset, resolution: &CleanResolution) -> Result<()> {
    mp4_source_timescale(source)?;
    if resolution.streams != source.probe.streams || resolution.preservation != Default::default() {
        return Err(DomainError::new(
            "COVER_UNSUPPORTED",
            "MP4 cover addition must preserve every original track, tag and disposition",
        ));
    }
    Ok(())
}

pub(super) fn invocation(plan: &Plan) -> Result<Vec<String>> {
    let (Some(cover), Target::Mp4 { video_timescale }) =
        (&plan.cover_add, target(&plan.source, &plan.output)?)
    else {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "Missing reviewed MP4 cover addition",
        ));
    };
    let demuxer = match cover.format {
        ImageFormat::Png => "png_pipe",
        ImageFormat::Jpeg => "jpeg_pipe",
    };
    let mut args = lower_remux(&plan.source, &plan.resolution, OutputProfile::IsoMp4Cover)?;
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
    let index = plan.resolution.streams.len();
    let footer = args.len() - 3;
    args.splice(
        footer..footer,
        [
            format!("-map_metadata:s:{index}"),
            "-1".into(),
            format!("-disposition:{index}"),
            "attached_pic".into(),
            "-use_editlist".into(),
            "1".into(),
            "-video_track_timescale".into(),
            video_timescale.to_string(),
        ],
    );
    Ok(args)
}

pub(crate) fn verify_original(source: &MediaProbe, output: &MediaProbe) -> Result<()> {
    if output.format != source.format
        || output.global_tags != source.global_tags
        || source.streams.iter().any(|stream| {
            source
                .stream_details
                .get(&stream.index)
                .is_none_or(|original| output.stream_details.get(&stream.index) != Some(original))
        })
    {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Original MP4 tags, codec parameters or exact track time base changed",
        ));
    }
    Ok(())
}
