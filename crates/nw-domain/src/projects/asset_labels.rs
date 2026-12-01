//! Project-local color labels for bin items and timeline occurrences.
use super::{EntityEnvelope, EntityId, invalid, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::value::to_raw_value;
use std::collections::BTreeSet;

pub const UPDATE: &str = "assets.labels.update";
pub const MAX_TARGETS: usize = 64;
pub(crate) const KEY: &str = "numera_asset_label_v1";

macro_rules! palette {
    ($( $label:ident => ($name:literal, $display:literal) ),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum LabelId {
            #[default]
            None,
            $( $label ),+
        }

        impl LabelId {
            pub const ALL: &[Self] = &[ Self::None, $( Self::$label ),+ ];
            pub const SCHEMA_NAMES: &[&str] = &[ "none", $( $name ),+ ];

            pub fn name(self) -> &'static str {
                match self {
                    Self::None => "None",
                    $( Self::$label => $display ),+
                }
            }

            pub fn parse(name: &str) -> Result<Self> {
                Self::SCHEMA_NAMES.iter().position(|choice| *choice == name)
                    .map(|index| Self::ALL[index])
                    .ok_or_else(|| invalid("Choose a project color label from the supported palette"))
            }
        }
    };
}

palette! {
    Violet => ("violet", "Violet"), Iris => ("iris", "Iris"), Caribbean => ("caribbean", "Caribbean"), Lavender => ("lavender", "Lavender"),
    Cerulean => ("cerulean", "Cerulean"), Forest => ("forest", "Forest"), Rose => ("rose", "Rose"), Mango => ("mango", "Mango"),
    Purple => ("purple", "Purple"), Blue => ("blue", "Blue"), Teal => ("teal", "Teal"), Magenta => ("magenta", "Magenta"), Tan => ("tan", "Tan"),
    Green => ("green", "Green"), Brown => ("brown", "Brown"), Yellow => ("yellow", "Yellow"),
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    pub target_ids: Vec<EntityId>,
    pub label_id: LabelId,
}

impl UpdateInput {
    pub fn validate(&self) -> Result<()> {
        if self.target_ids.is_empty() || self.target_ids.len() > MAX_TARGETS {
            return Err(limit(
                "Choose between 1 and 64 explicit project label targets",
            ));
        }
        let distinct = self.target_ids.iter().collect::<BTreeSet<_>>();
        if distinct.len() != self.target_ids.len() {
            return Err(invalid("Project label target IDs must be distinct"));
        }
        Ok(())
    }
}

pub fn supported_kind(kind: &str) -> bool {
    matches!(kind, "bin" | "sequence" | "source_binding" | "clip")
}

pub fn read(entity: &EntityEnvelope) -> Result<Option<LabelId>> {
    if !entity.known() || !supported_kind(&entity.kind) {
        return Ok(None);
    }
    entity
        .extensions
        .get(KEY)
        .map(|stored| {
            serde_json::from_str::<LabelId>(stored.get())
                .map_err(|_| invalid("Malformed project color label"))
        })
        .transpose()
        .map(|label| label.filter(|label| *label != LabelId::None))
}

pub(super) fn set(entity: &mut EntityEnvelope, label: LabelId) -> Result<()> {
    if label == LabelId::None {
        entity.extensions.remove(KEY);
    } else {
        entity.extensions.insert(
            KEY.into(),
            to_raw_value(&label).map_err(|e| invalid(e.to_string()))?,
        );
    }
    Ok(())
}
