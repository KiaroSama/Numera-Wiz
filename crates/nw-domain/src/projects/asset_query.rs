//! A filtered project item page at one captured revision.
use super::*;

pub const COMMAND: &str = "assets.query";
pub const PROJECTION: &str = "bin_page";
pub const MAX_CONDITIONS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    /// Omit the bin to search all project bins.
    #[serde(default)]
    pub bin_id: Option<EntityId>,
    #[serde(default)]
    pub filter: Option<Filter>,
    #[serde(default)]
    pub sort: Option<Sort>,
    #[serde(default)]
    pub preset_id: Option<EntityId>,
    #[serde(default)]
    pub revision: Option<Revision>,
    #[serde(default)]
    pub replace_snapshot: Option<String>,
    #[serde(default = "super::views::limit_default")]
    #[schemars(range(min = 1, max = 512))]
    pub limit: usize,
    #[serde(default)]
    #[schemars(length(max = 2048))]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    NameAsc,
    NameDesc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    #[schemars(length(min = 1, max = 8))]
    pub conditions: Vec<Condition>,
    pub match_all: bool,
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub field: Field,
    pub operator: Operator,
    #[schemars(length(min = 1, max = 128))]
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Contains,
    Equals,
    StartsWith,
    EndsWith,
    DoesNotContain,
}

impl Filter {
    pub fn validate(&self) -> Result<()> {
        if !(1..=MAX_CONDITIONS).contains(&self.conditions.len()) {
            return Err(invalid("Choose one to eight bin filter conditions"));
        }
        self.conditions.iter().try_for_each(|row| label(&row.text))
    }

    pub fn matcher(&self) -> impl Fn(&str, &str) -> bool {
        let conditions: Vec<_> = self
            .conditions
            .iter()
            .map(|row| {
                let text = if self.case_sensitive {
                    row.text.clone()
                } else {
                    row.text.to_lowercase()
                };
                (row.field, row.operator, text)
            })
            .collect();
        let (case_sensitive, match_all) = (self.case_sensitive, self.match_all);
        move |name, kind| {
            let folded;
            let (name, kind) = if case_sensitive {
                (name, kind)
            } else {
                folded = (name.to_lowercase(), kind.to_lowercase());
                (folded.0.as_str(), folded.1.as_str())
            };
            let mut matched = conditions.iter().map(|(field, operator, text)| {
                let value = match field {
                    Field::Name => name,
                    Field::Kind => kind,
                };
                match operator {
                    Operator::Contains => value.contains(text.as_str()),
                    Operator::Equals => value == text.as_str(),
                    Operator::StartsWith => value.starts_with(text.as_str()),
                    Operator::EndsWith => value.ends_with(text.as_str()),
                    Operator::DoesNotContain => !value.contains(text.as_str()),
                }
            });
            if match_all {
                matched.all(|item| item)
            } else {
                matched.any(|item| item)
            }
        }
    }
}
