//! Freeze a single physical SubRip stream for a bounded standalone SRT.
use nw_domain::{
    DomainError, Result,
    mux::{self, CleanResolution, Stream, StreamKind},
    records::Asset,
};

pub(super) const SCOPE: &str = "Standalone UTF-8 SubRip up to 4 MiB from one original Matroska subtitle stream. The original packet payloads, millisecond cue timing, flags and exposed side data must match before publication.";

pub(super) fn resolve(streams: &[Stream], index: u32) -> Result<CleanResolution> {
    let mut resolution = mux::extract_one(streams, index)?;
    let [subtitle] = resolution.streams.as_mut_slice() else {
        return Err(unsupported());
    };
    if subtitle.kind != StreamKind::Subtitle || subtitle.codec != "subrip" {
        return Err(unsupported());
    }

    subtitle.tags.clear();
    subtitle.dispositions.clear();
    resolution.preservation.global_tags = false;
    resolution.preservation.stream_tags = false;
    resolution.preservation.dispositions = false;
    resolution.reasons = vec!["Extract one original SubRip stream to standalone SRT".into()];
    resolution
        .warnings
        .push("Standalone SRT omits container tags, subtitle track tags and dispositions".into());
    Ok(resolution)
}

pub(super) fn admit(source: &Asset, selection: &CleanResolution) -> Result<()> {
    let [subtitle] = selection.streams.as_slice() else {
        return Err(unsupported());
    };
    let exact_clock = source
        .probe
        .stream_details
        .get(&subtitle.index)
        .and_then(|details| details["time_base"].as_str())
        == Some("1/1000");
    if !matches!(source.probe.format.as_str(), "matroska" | "matroska,webm") || !exact_clock {
        return Err(unsupported());
    }

    let expected = resolve(&source.probe.streams, subtitle.index)?;
    if selection.action != expected.action
        || selection.streams != expected.streams
        || selection.outcomes != expected.outcomes
        || selection.reasons != expected.reasons
        || selection.warnings != expected.warnings
        || selection.preservation != expected.preservation
        || selection.metadata_patch.is_some()
        || selection.chapter_import.is_some()
    {
        return Err(unsupported());
    }
    Ok(())
}

fn unsupported() -> DomainError {
    DomainError::new(
        "INCOMPATIBLE_PRESERVATION",
        "Standalone SRT requires one original Matroska SubRip track on a millisecond clock",
    )
}
