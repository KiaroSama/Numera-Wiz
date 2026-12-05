use super::{MediaProbe, Result, canonical, invalid, packet_sha256};

pub(crate) fn verify_codec(
    source: &MediaProbe,
    source_index: u32,
    output: &MediaProbe,
    output_index: u32,
    source_name: &str,
) -> Result<()> {
    verify_codec_fields(
        source,
        source_index,
        output,
        output_index,
        source_name,
        CodecChange::Unchanged,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CodecChange {
    Unchanged,
    Range,
    SampleAspectRatio,
}

pub(super) fn verify_codec_fields(
    source: &MediaProbe,
    source_index: u32,
    output: &MediaProbe,
    output_index: u32,
    source_name: &str,
    change: CodecChange,
) -> Result<()> {
    let left = source
        .stream_details
        .get(&source_index)
        .ok_or_else(|| invalid("Missing frozen source codec parameters"))?;
    let right = output
        .stream_details
        .get(&output_index)
        .ok_or_else(|| invalid("Missing output codec parameters"))?;
    for field in [
        "codec_name",
        "codec_type",
        "profile",
        "level",
        "width",
        "height",
        "pix_fmt",
        "sample_aspect_ratio",
        "sample_fmt",
        "sample_rate",
        "channels",
        "channel_layout",
        "bits_per_sample",
        "color_range",
        "color_space",
        "color_transfer",
        "color_primaries",
        "chroma_location",
        "extradata_hash",
        "side_data_list",
    ] {
        match (change, field) {
            (CodecChange::SampleAspectRatio, "sample_aspect_ratio") => continue,
            (CodecChange::Range | CodecChange::SampleAspectRatio, "extradata_hash") => {
                let before = packet_sha256(&left[field])?;
                let after = packet_sha256(&right[field])?;
                if before == after {
                    return Err(invalid(
                        "The selected AVC decoder configuration did not change",
                    ));
                }
                continue;
            }
            (CodecChange::Range, _) => match field {
                "color_range" => continue,
                "pix_fmt"
                    if [left, right]
                        .into_iter()
                        .all(|row| matches!(row[field].as_str(), Some("yuv420p" | "yuvj420p"))) =>
                {
                    continue;
                }
                _ => {}
            },
            _ => {}
        }
        if canonical(left[field].clone()) != canonical(right[field].clone()) {
            return Err(invalid(&format!(
                "{source_name} codec parameter {field} changed; no decoded reframing oracle is admitted"
            )));
        }
    }
    Ok(())
}
