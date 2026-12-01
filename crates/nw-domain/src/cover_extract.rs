//! Verified inline extraction of one registered attached picture.
use crate::{
    DomainError, Result,
    interchange::decode_binary_document,
    mux::{Stream, StreamKind},
    projects::{hash, validate_id},
    records::Asset,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "cover.extract";
pub const MAX_INLINE_BYTES: usize = 96 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub asset_id: String,
    pub stream_index: u32,
}

impl Input {
    pub fn format(&self, asset: &Asset) -> Result<ImageFormat> {
        validate_id(&self.asset_id)?;
        if self.asset_id != asset.id {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The captured cover asset identity differs",
            ));
        }
        asset
            .probe
            .streams
            .iter()
            .find(|stream| stream.index == self.stream_index)
            .and_then(|stream| ImageFormat::for_extraction(&asset.probe.format, stream))
            .ok_or_else(|| {
                DomainError::new(
                    "COVER_UNSUPPORTED",
                    "Select a PNG or JPEG attached picture in a registered Matroska or MP4-family source",
                )
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    /// The cover editing route admits only Matroska sources.
    pub fn for_stream(container: &str, stream: &Stream) -> Option<Self> {
        if !matches!(container, "matroska" | "matroska,webm") {
            return None;
        }
        Self::attached_image(stream)
    }

    pub fn for_extraction(container: &str, stream: &Stream) -> Option<Self> {
        if matches!(container, "mov" | "mov,mp4,m4a,3gp,3g2,mj2") {
            Self::attached_image(stream)
        } else {
            Self::for_stream(container, stream)
        }
    }

    fn attached_image(stream: &Stream) -> Option<Self> {
        if stream.kind != StreamKind::Video || !stream.attached_picture() {
            return None;
        }
        match stream.codec.as_str() {
            "png" => Some(Self::Png),
            "mjpeg" => Some(Self::Jpeg),
            _ => None,
        }
    }

    pub fn filename(self) -> &'static str {
        match self {
            Self::Png => "cover.png",
            Self::Jpeg => "cover.jpg",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    pub fn matches_bytes(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => {
                bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    && bytes.ends_with(b"\x00\x00\x00\x00IEND\xaeB\x60\x82")
            }
            Self::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub selection: Input,
    pub format: ImageFormat,
    pub mime_type: String,
    pub source_sha256: String,
    pub component_sha256: String,
    #[schemars(extend("minimum" = 1, "maximum" = MAX_INLINE_BYTES))]
    pub encoded_bytes: usize,
    pub encoded_sha256: String,
    pub image_base64: String,
}

impl Export {
    pub fn captured(
        selection: Input,
        format: ImageFormat,
        source_sha256: String,
        component_sha256: String,
        bytes: &[u8],
    ) -> Result<Self> {
        let result = Self {
            schema_version: 1,
            selection,
            format,
            mime_type: format.mime_type().into(),
            source_sha256,
            component_sha256,
            encoded_bytes: bytes.len(),
            encoded_sha256: hash(bytes),
            image_base64: STANDARD.encode(bytes),
        };
        result.verify(bytes)?;
        Ok(result)
    }

    pub fn bytes(&self) -> Result<Vec<u8>> {
        let bytes = decode_binary_document(&self.image_base64, MAX_INLINE_BYTES)?;
        self.verify(&bytes)?;
        Ok(bytes)
    }

    fn verify(&self, bytes: &[u8]) -> Result<()> {
        validate_id(&self.selection.asset_id)?;
        if self.schema_version != 1
            || self.mime_type != self.format.mime_type()
            || self.encoded_bytes != bytes.len()
            || bytes.len() > MAX_INLINE_BYTES
            || !self.format.matches_bytes(bytes)
            || self.encoded_sha256 != hash(bytes)
            || !digest(&self.source_sha256)
            || !digest(&self.component_sha256)
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Cover bytes differ from their image type or verified attachment identity",
            ));
        }
        Ok(())
    }
}

fn digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
