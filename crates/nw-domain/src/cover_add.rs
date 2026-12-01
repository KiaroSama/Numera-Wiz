//! Reviewed attachment of one registered still to a new Matroska artifact.
use crate::{
    DomainError, Result,
    cover_extract::ImageFormat,
    mux::{Stream, StreamKind},
    records::Asset,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const COMMAND: &str = "cover.add";
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub asset_id: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub image_asset_id: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cover {
    pub source: Asset,
    pub format: ImageFormat,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub image_asset_id: String,
    pub image_sha256: String,
    pub output_index: u32,
    pub format: ImageFormat,
    pub filename: String,
    pub mime_type: String,
}

fn unsupported(message: &str) -> DomainError {
    DomainError::new("COVER_UNSUPPORTED", message)
}

pub(crate) fn retained_tracks_admitted(streams: &[Stream]) -> bool {
    streams
        .iter()
        .any(|stream| stream.kind == StreamKind::Video && !stream.attached_picture())
        && !streams.iter().any(|stream| {
            stream.attached_picture()
                || (stream.kind == StreamKind::Attachment
                    && (stream.codec != "ttf"
                        || !stream.dispositions.is_empty()
                        || stream.tags.get("mimetype").map(String::as_str)
                            != Some("application/x-truetype-font")))
        })
}

impl Cover {
    pub fn from_source(source: Asset) -> Result<Self> {
        let format = match (
            source.probe.format.as_str(),
            source.probe.streams.as_slice(),
        ) {
            ("png_pipe", [image]) if image.codec == "png" => ImageFormat::Png,
            ("jpeg_pipe", [image]) if image.codec == "mjpeg" => ImageFormat::Jpeg,
            _ => return Err(unsupported("Register one complete PNG or JPEG image")),
        };
        Ok(Self { source, format })
    }

    pub fn validate(&self, primary: &Asset, output: &str) -> Result<()> {
        crate::projects::validate_id(&self.source.id)?;
        crate::projects::validate_id(&primary.id)?;
        if !matches!(primary.probe.format.as_str(), "matroska" | "matroska,webm")
            || primary.probe.streams.len() >= 256
            || !retained_tracks_admitted(&primary.probe.streams)
        {
            return Err(unsupported(
                "Use a registered Matroska video without a cover and with only admitted TrueType attachments",
            ));
        }
        self.validate_image(primary, output)
    }

    pub(crate) fn validate_image(&self, primary: &Asset, output: &str) -> Result<()> {
        crate::projects::validate_id(&self.source.id)?;
        let source = &self.source;
        let expected = match self.format {
            ImageFormat::Png => ("png_pipe", "png"),
            ImageFormat::Jpeg => ("jpeg_pipe", "mjpeg"),
        };
        if source.id == primary.id
            || source.source_object.is_none()
            || source.source_object == primary.source_object
            || source.identity.path == primary.identity.path
            || source.identity.path == output
            || source.probe.format != expected.0
            || !matches!(source.probe.streams.as_slice(), [image] if image.index == 0
                && image.kind == StreamKind::Video && !image.attached_picture() && image.codec == expected.1)
        {
            return Err(unsupported(
                "Use a separately registered original PNG or JPEG image",
            ));
        }
        self.payload_bytes()?;
        Ok(())
    }

    pub fn payload_bytes(&self) -> Result<u64> {
        self.source
            .identity
            .bytes
            .parse::<u64>()
            .ok()
            .filter(|value| (1..=MAX_BYTES).contains(value))
            .ok_or_else(|| unsupported("A cover image must contain at most 32 MiB"))
    }

    pub fn stream(&self, index: u32) -> Stream {
        Stream {
            index,
            kind: StreamKind::Video,
            codec: match self.format {
                ImageFormat::Png => "png",
                ImageFormat::Jpeg => "mjpeg",
            }
            .into(),
            tags: BTreeMap::from([
                ("filename".into(), self.format.filename().into()),
                ("mimetype".into(), self.format.mime_type().into()),
            ]),
            dispositions: BTreeSet::from(["attached_pic".into()]),
        }
    }

    pub fn review(&self, output_index: u32) -> Review {
        Review {
            image_asset_id: self.source.id.clone(),
            image_sha256: self.source.identity.sha256.clone(),
            output_index,
            format: self.format,
            filename: self.format.filename().into(),
            mime_type: self.format.mime_type().into(),
        }
    }
}
