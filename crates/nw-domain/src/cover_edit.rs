//! Explicit edit of one original trailing cover in an admitted container.
use crate::{
    DomainError, Result,
    cover_add::{self, Cover, Target},
    cover_extract::ImageFormat,
    mux::{self, CleanIntent, CleanResolution},
    records::Asset,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const REMOVE: &str = "cover.remove";
pub const REPLACE: &str = "cover.replace";

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveInput {
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub asset_id: String,
    pub stream_index: u32,
    pub output: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceInput {
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub asset_id: String,
    pub stream_index: u32,
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub image_asset_id: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Remove {
        stream_index: u32,
    },
    Replace {
        stream_index: u32,
        #[serde(deserialize_with = "crate::records::deserialize_tagged_asset_payload")]
        image: Box<Cover>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Review {
    Remove {
        stream_index: u32,
    },
    Replace {
        stream_index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement: Option<cover_add::Review>,
    },
}

const MATROSKA_SELECTION: &str =
    "Select the sole trailing PNG or JPEG cover in a registered Matroska video";
const MP4_SELECTION: &str = "Select the sole trailing PNG or JPEG cover in a registered MP4 video";

fn is_matroska(source: &Asset) -> bool {
    matches!(source.probe.format.as_str(), "matroska" | "matroska,webm")
}

fn matroska_cover_index(source: &Asset) -> Option<u32> {
    let (cover, retained) = source.probe.streams.split_last()?;
    ImageFormat::for_stream(&source.probe.format, cover)?;
    (cover.index as usize == retained.len() && cover_add::retained_tracks_admitted(retained))
        .then_some(cover.index)
}

pub fn trailing_cover_index(source: &Asset) -> Option<u32> {
    if is_matroska(source) {
        matroska_cover_index(source)
    } else {
        cover_add::covered_mp4_source(source)
            .ok()
            .map(|(index, _)| index)
    }
}

pub fn covered_mp4_source_timescale(source: &Asset) -> Result<u32> {
    cover_add::covered_mp4_source(source).map(|(_, timescale)| timescale)
}

pub fn target(source: &Asset, output: &str) -> Result<Target> {
    selected_target(source, output, None)
}

fn selected_target(source: &Asset, output: &str, requested: Option<u32>) -> Result<Target> {
    let (index, selection, target) = if is_matroska(source) {
        let index = matroska_cover_index(source)
            .ok_or_else(|| DomainError::new("COVER_UNSUPPORTED", MATROSKA_SELECTION))?;
        (index, MATROSKA_SELECTION, Target::Matroska)
    } else {
        let (index, video_timescale) = cover_add::covered_mp4_source(source)?;
        (index, MP4_SELECTION, Target::Mp4 { video_timescale })
    };
    if requested.is_some_and(|requested| requested != index) {
        return Err(DomainError::new("COVER_UNSUPPORTED", selection));
    }
    if matches!(target, Target::Mp4 { .. }) && !cover_add::filename_has_mp4(output) {
        return Err(DomainError::new(
            "COVER_UNSUPPORTED",
            "Choose a new .mp4 output for the original MP4",
        ));
    }
    Ok(target)
}

impl Edit {
    pub fn stream_index(&self) -> u32 {
        match self {
            Self::Remove { stream_index } | Self::Replace { stream_index, .. } => *stream_index,
        }
    }

    pub fn replacement(&self) -> Option<&Cover> {
        match self {
            Self::Remove { .. } => None,
            Self::Replace { image, .. } => Some(image.as_ref()),
        }
    }

    pub fn resolve(&self, source: &Asset, output: &str) -> Result<CleanResolution> {
        crate::projects::validate_id(&source.id)?;
        let stream_index = self.stream_index();
        selected_target(source, output, Some(stream_index))?;
        if let Some(image) = self.replacement() {
            image.validate_image(source, output)?;
        }
        let mut intent = CleanIntent::preserving_all();
        intent.preservation.attached_pictures = false;
        let mut resolution = mux::resolve(&source.probe.streams, &intent)?;
        let editing = match self {
            Self::Remove { .. } => "Remove the selected original cover",
            Self::Replace { .. } => "Replace the selected original cover with the reviewed image",
        };
        resolution.reasons = vec![editing.into()];
        if let Some(outcome) = resolution
            .outcomes
            .iter_mut()
            .find(|row| row.source_index == stream_index)
        {
            outcome.reason = editing.into();
        }
        Ok(resolution)
    }

    pub fn review(&self, image_visible: bool) -> Review {
        self.review_for(image_visible, Target::Matroska)
    }

    pub fn review_for(&self, image_visible: bool, target: Target) -> Review {
        match self {
            Self::Remove { stream_index } => Review::Remove {
                stream_index: *stream_index,
            },
            Self::Replace {
                stream_index,
                image,
            } => Review::Replace {
                stream_index: *stream_index,
                replacement: image_visible.then(|| image.review_for(*stream_index, target)),
            },
        }
    }
}
