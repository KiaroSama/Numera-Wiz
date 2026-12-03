//! Shared editor keymap settings. Actions retain the canonical command they invoke.
use crate::{DomainError, Result, projects::Revision};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod defaults;
pub use defaults::DEFAULTS;

pub const INSPECT: &str = "shortcuts.inspect";
pub const UPDATE: &str = "shortcuts.update";
const MAX_BINDINGS: usize = DEFAULTS.len();

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Undo,
    Redo,
    CopyClips,
    PasteClips,
    Lift,
    LiftDelete,
    SelectAtPlayhead,
    SplitAtPlayhead,
    PreviousEdit,
    NextEdit,
    PreviousAnyEdit,
    NextAnyEdit,
    PreviousMarker,
    NextMarker,
    PreviousGap,
    NextGap,
    BackFrame,
    ForwardFrame,
    BackFiveFrames,
    ForwardFiveFrames,
    SelectedStart,
    SelectedEnd,
    MoveLeft,
    MoveRight,
    MoveLeftFive,
    MoveRightFive,
    SlipLeft,
    SlipRight,
    SlipLeftFive,
    SlipRightFive,
    TrackUp,
    TrackDown,
    MarkIn,
    MarkOut,
    InsertSource,
    OverwriteSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Project,
    Timeline,
    Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    Comma,
    Period,
    Semicolon,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chord {
    pub key: Key,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub command: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
}

impl Chord {
    pub fn label(self) -> String {
        let mut label = String::new();
        for (active, prefix) in [
            (self.command, "Ctrl/Command+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if active {
                label.push_str(prefix);
            }
        }
        label.push_str(&format!("{:?}", self.key));
        label
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub action: Action,
    pub label: String,
    pub scope: Scope,
    pub chord: Option<Chord>,
    pub browser_alternative: Option<Chord>,
    pub canonical_command: Option<String>,
}

pub struct DefaultBinding {
    pub action: Action,
    pub label: &'static str,
    pub scope: Scope,
    pub chord: Chord,
    pub browser_alternative: Option<Chord>,
    pub canonical_command: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Override {
    pub action: Action,
    pub chord: Option<Chord>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Keymap {
    #[schemars(length(max = MAX_BINDINGS))]
    pub overrides: Vec<Override>,
}
impl Keymap {
    pub fn binding(&self, action: Action) -> (Option<Chord>, Option<Chord>) {
        if let Some(row) = self.overrides.iter().find(|row| row.action == action) {
            return (row.chord, None);
        }
        let default = default_binding(action);
        // Preserve explicit assignments when a release adds timeline defaults.
        if matches!(
            action,
            Action::CopyClips
                | Action::PasteClips
                | Action::PreviousMarker
                | Action::NextMarker
                | Action::PreviousGap
                | Action::NextGap
        ) {
            let available = |chord: &Chord| {
                !self.overrides.iter().any(|row| {
                    row.chord.as_ref() == Some(chord)
                        && default_binding(row.action).scope != Scope::Source
                })
            };
            return (
                Some(default.chord).filter(available),
                default.browser_alternative.filter(available),
            );
        }
        (Some(default.chord), default.browser_alternative)
    }

    pub fn validate(&self) -> Result<()> {
        if self.overrides.len() > MAX_BINDINGS {
            return Err(crate::projects::limit(
                "Shortcut override count exceeds the action table",
            ));
        }
        let mut seen = BTreeSet::new();
        for row in &self.overrides {
            if !seen.insert(row.action) {
                return Err(DomainError::new(
                    "SHORTCUT_CONFLICT",
                    "A shortcut action is assigned more than once",
                ));
            }
        }
        let mut effective: Vec<(&DefaultBinding, Chord)> = Vec::new();
        for row in DEFAULTS {
            let (chosen, alternative) = self.binding(row.action);
            for chord in [chosen, alternative].into_iter().flatten() {
                if let Some((other, _)) = effective.iter().copied().find(|(other, existing)| {
                    *existing == chord
                        && (other.scope == row.scope
                            || other.scope == Scope::Project
                            || row.scope == Scope::Project)
                }) {
                    return Err(DomainError::new(
                        "SHORTCUT_CONFLICT",
                        format!(
                            "{} overlaps {} and {}",
                            chord.label(),
                            other.label,
                            row.label
                        ),
                    ));
                }
                effective.push((row, chord));
            }
        }
        Ok(())
    }
}

fn default_binding(action: Action) -> &'static DefaultBinding {
    DEFAULTS
        .iter()
        .find(|entry| entry.action == action)
        .expect("Every action has a binding")
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub expected_revision: Revision,
    pub keymap: Keymap,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub revision: Revision,
    pub keymap: Keymap,
    #[schemars(length(max = MAX_BINDINGS))]
    pub effective: Vec<Binding>,
}
impl View {
    pub fn new(revision: Revision, keymap: Keymap) -> Self {
        let effective = DEFAULTS
            .iter()
            .map(|row| {
                let (chord, browser_alternative) = keymap.binding(row.action);
                Binding {
                    action: row.action,
                    label: row.label.into(),
                    scope: row.scope,
                    chord,
                    browser_alternative,
                    canonical_command: row.canonical_command.map(str::to_owned),
                }
            })
            .collect();
        Self {
            revision,
            keymap,
            effective,
        }
    }
}
