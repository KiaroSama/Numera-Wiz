//! One bounded SubRip caption set stored with an exact sequence revision.
use super::*;
use std::fmt::Write;

mod webvtt;

pub const EXPORT: &str = "captions.export_srt";
pub const EXPORT_VTT: &str = "captions.export_vtt";
pub const UPDATE: &str = "captions.update_srt";
pub const SPLIT: &str = "captions.split";
pub const RETIME: &str = "captions.update";
pub const MERGE: &str = "captions.merge";
pub const REMOVE: &str = "captions.remove";
pub const ADD: &str = "captions.add";
pub const MOVE: &str = "captions.move";
pub const MAX_BYTES: usize = 12 * 1024;
pub const MAX_CUES: usize = 128;
pub const MAX_TIME_MS: u32 = 359_999_999;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportInput {
    pub sequence_id: EntityId,
    pub revision: Revision,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    pub sequence_id: EntityId,
    #[schemars(length(min = 2, max = 35))]
    pub language: String,
    #[schemars(length(max = 12288))]
    pub document: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CueTarget {
    /// One-based number in the verified sidecar at the expected project revision.
    #[schemars(range(min = 1, max = 128))]
    pub number: u16,
    #[schemars(range(max = 359999999))]
    pub start_ms: u32,
    #[schemars(range(max = 359999999))]
    pub end_ms: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextSplitPolicy {
    Duplicate,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitInput {
    pub sequence_id: EntityId,
    pub cue: CueTarget,
    #[schemars(range(max = 359999999))]
    pub at_ms: u32,
    pub text_split_policy: TextSplitPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetimeInput {
    pub sequence_id: EntityId,
    pub cue: CueTarget,
    #[schemars(range(max = 359999999))]
    pub start_ms: u32,
    #[schemars(range(max = 359999999))]
    pub end_ms: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JoinTextPolicy {
    #[default]
    Newline,
    Space,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GapPolicy {
    #[default]
    RequireContiguous,
    IncludeGaps,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeInput {
    pub sequence_id: EntityId,
    #[schemars(length(min = 2, max = 128))]
    pub cues: Vec<CueTarget>,
    pub join_text_policy: JoinTextPolicy,
    pub gap_policy: GapPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveInput {
    pub sequence_id: EntityId,
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub cues: Vec<CueTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddInput {
    pub sequence_id: EntityId,
    #[schemars(range(max = 359999999))]
    pub start_ms: u32,
    #[schemars(range(max = 359999999))]
    pub end_ms: u32,
    #[schemars(length(min = 1, max = 12288))]
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveInput {
    pub sequence_id: EntityId,
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub cues: Vec<CueTarget>,
    #[schemars(range(min = -359999999, max = 359999999))]
    pub delta_ms: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionTrack {
    pub language: String,
    pub cues: Vec<Cue>,
}

impl Default for CaptionTrack {
    fn default() -> Self {
        Self {
            language: "und".into(),
            cues: Vec::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct SequenceField {
    #[serde(default, rename = "numera_sequence_captions_v1")]
    pub track: CaptionTrack,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub project_id: ProjectId,
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub language: String,
    pub cue_count: usize,
    pub document: String,
    pub document_sha256: String,
}

impl Sidecar {
    pub fn from_track(
        project_id: ProjectId,
        input: ExportInput,
        track: &CaptionTrack,
    ) -> Result<Self> {
        Ok(Self::from_document(
            project_id,
            input,
            track,
            track.document()?,
        ))
    }

    fn from_document(
        project_id: ProjectId,
        input: ExportInput,
        track: &CaptionTrack,
        document: String,
    ) -> Self {
        Self {
            project_id,
            sequence_id: input.sequence_id,
            revision: input.revision,
            language: track.language.clone(),
            cue_count: track.cues.len(),
            document_sha256: hash(document.as_bytes()),
            document,
        }
    }

    pub fn verify(&self) -> Result<()> {
        let parsed = parse_srt(&self.language, &self.document)?;
        if parsed.cues.len() != self.cue_count
            || parsed.document()? != self.document
            || hash(self.document.as_bytes()) != self.document_sha256
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Caption cues or document digest differ",
            ));
        }
        Ok(())
    }
}

impl CaptionTrack {
    pub(super) fn split(
        &mut self,
        target: &CueTarget,
        at_ms: u32,
        text_split_policy: TextSplitPolicy,
    ) -> Result<()> {
        let index = self.cue_index(target)?;
        let cue = &mut self.cues[index];
        if !(cue.start_ms < at_ms && at_ms < cue.end_ms) {
            return Err(invalid("Split time must be inside the captured cue"));
        }
        let text = match text_split_policy {
            TextSplitPolicy::Duplicate => cue.text.clone(),
        };
        let right = Cue {
            start_ms: at_ms,
            end_ms: cue.end_ms,
            text,
        };
        cue.end_ms = at_ms;
        self.cues.insert(index + 1, right);
        self.cues.sort_by_key(|cue| cue.start_ms);
        Ok(())
    }

    pub(super) fn retime(&mut self, target: &CueTarget, start_ms: u32, end_ms: u32) -> Result<()> {
        let index = self.cue_index(target)?;
        if start_ms >= end_ms || end_ms > MAX_TIME_MS {
            return Err(invalid(
                "Use a positive caption interval with two-digit hours",
            ));
        }
        let cue = &mut self.cues[index];
        cue.start_ms = start_ms;
        cue.end_ms = end_ms;
        self.cues.sort_by_key(|cue| cue.start_ms);
        Ok(())
    }

    pub(super) fn merge(&mut self, input: &MergeInput) -> Result<()> {
        if !(2..=MAX_CUES).contains(&input.cues.len()) {
            return Err(invalid("Select between 2 and 128 captured caption cues"));
        }
        let start = self.cue_index(&input.cues[0])?;
        for (offset, target) in input.cues.iter().enumerate().skip(1) {
            if self.cue_index(target)? != start + offset {
                return Err(invalid("Select consecutive caption cues in sidecar order"));
            }
        }
        let end = start + input.cues.len();
        let cues = &self.cues[start..end];
        for pair in cues.windows(2) {
            if pair[0].end_ms > pair[1].start_ms {
                return Err(invalid("Overlapping caption cues cannot be merged"));
            }
            if pair[0].end_ms < pair[1].start_ms && input.gap_policy == GapPolicy::RequireContiguous
            {
                return Err(DomainError::new(
                    "CAPTION_GAP_REQUIRES_POLICY",
                    "Choose Include gaps to display the merged caption during gaps",
                ));
            }
        }
        let separator = match input.join_text_policy {
            JoinTextPolicy::Newline => "\n",
            JoinTextPolicy::Space => " ",
        };
        let merged = Cue {
            start_ms: cues[0].start_ms,
            end_ms: cues[cues.len() - 1].end_ms,
            text: cues
                .iter()
                .map(|cue| cue.text.as_str())
                .collect::<Vec<_>>()
                .join(separator),
        };
        drop(self.cues.splice(start..end, std::iter::once(merged)));
        Ok(())
    }

    pub(super) fn remove(&mut self, targets: &[CueTarget]) -> Result<()> {
        for index in self.cue_indices(targets)?.into_iter().rev() {
            self.cues.remove(index);
        }
        Ok(())
    }

    pub(super) fn move_cues(&mut self, targets: &[CueTarget], delta: i32) -> Result<()> {
        if delta == 0 {
            return Err(invalid("Use a nonzero caption move offset"));
        }
        let shift = |time: u32| {
            time.checked_add_signed(delta)
                .filter(|value| *value <= MAX_TIME_MS)
                .ok_or_else(|| invalid("A moved caption would be outside SubRip time limits"))
        };
        let moved = self
            .cue_indices(targets)?
            .into_iter()
            .map(|index| {
                let cue = &self.cues[index];
                Ok((index, shift(cue.start_ms)?, shift(cue.end_ms)?))
            })
            .collect::<Result<Vec<_>>>()?;
        for (index, start, end) in moved {
            self.cues[index].start_ms = start;
            self.cues[index].end_ms = end;
        }
        self.cues.sort_by_key(|cue| cue.start_ms);
        Ok(())
    }

    fn cue_indices(&self, targets: &[CueTarget]) -> Result<std::collections::BTreeSet<usize>> {
        if !(1..=MAX_CUES).contains(&targets.len()) {
            return Err(invalid("Select between 1 and 128 captured caption cues"));
        }
        let mut indices = std::collections::BTreeSet::new();
        for target in targets {
            if !indices.insert(self.cue_index(target)?) {
                return Err(invalid("Select each caption cue only once"));
            }
        }
        Ok(indices)
    }

    fn cue_index(&self, target: &CueTarget) -> Result<usize> {
        let index = usize::from(
            target
                .number
                .checked_sub(1)
                .ok_or_else(|| invalid("Caption cue numbers start at one"))?,
        );
        if self
            .cues
            .get(index)
            .is_none_or(|cue| cue.start_ms != target.start_ms || cue.end_ms != target.end_ms)
        {
            return Err(DomainError::new(
                "STALE_CAPTION_CUE",
                "Caption cue number or interval differs from the captured sidecar",
            ));
        }
        Ok(index)
    }

    fn validate(&self) -> Result<()> {
        validate_language(&self.language)?;
        if self.cues.len() > MAX_CUES {
            return Err(limit("Caption track exceeds 128 cues"));
        }
        let mut last_start = 0;
        let mut text_bytes = 0usize;
        for cue in &self.cues {
            text_bytes = text_bytes.saturating_add(cue.text.len());
            if text_bytes > MAX_BYTES {
                return Err(limit("Caption track exceeds 12 KiB"));
            }
            if cue.start_ms < last_start || cue.start_ms >= cue.end_ms || cue.end_ms > MAX_TIME_MS {
                return Err(invalid(
                    "Use ordered, positive caption intervals with two-digit hours",
                ));
            }
            if cue.text.trim().is_empty()
                || cue.text.lines().any(str::is_empty)
                || cue.text.ends_with('\n')
                || cue
                    .text
                    .chars()
                    .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
            {
                return Err(invalid(
                    "Caption text is empty or contains invalid line or control characters",
                ));
            }
            last_start = cue.start_ms;
        }
        Ok(())
    }

    pub fn document(&self) -> Result<String> {
        self.validate()?;
        let mut document = String::new();
        for (index, cue) in self.cues.iter().enumerate() {
            if index > 0 {
                document.push('\n');
            }
            write!(
                document,
                "{}\n{} --> {}\n{}\n",
                index + 1,
                format_clock(cue.start_ms),
                format_clock(cue.end_ms),
                cue.text
            )
            .expect("Write SubRip to a string");
        }
        if document.len() > MAX_BYTES {
            return Err(limit("Canonical SubRip document exceeds 12 KiB"));
        }
        Ok(document)
    }
}

fn validate_language(language: &str) -> Result<()> {
    let mut subtags = language.split('-');
    let valid_primary = subtags.next().is_some_and(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphabetic())
    });
    if !valid_primary
        || language.len() > 35
        || subtags.any(|part| {
            part.is_empty()
                || part.len() > 8
                || !part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
    {
        return Err(invalid("Use a language tag such as en, fa-IR or und"));
    }
    Ok(())
}

fn parse_clock(clock: &str) -> Result<u32> {
    let bad_clock = || invalid("Use SubRip timestamps in HH:MM:SS,mmm format");
    let mut parts = clock.trim().split(':');
    let decimal = |part: Option<&str>, width| -> Result<u32> {
        part.filter(|part| part.len() == width && part.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|part| part.parse().ok())
            .ok_or_else(bad_clock)
    };
    let hour = decimal(parts.next(), 2)?;
    let minute = decimal(parts.next(), 2)?;
    let (second, millis) = parts
        .next()
        .and_then(|part| part.split_once(','))
        .ok_or_else(bad_clock)?;
    let second = decimal(Some(second), 2)?;
    let millis = decimal(Some(millis), 3)?;
    if parts.next().is_some() || minute > 59 || second > 59 {
        return Err(bad_clock());
    }
    Ok(((hour * 60 + minute) * 60 + second) * 1000 + millis)
}

fn format_clock(ms: u32) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn parse_srt(language: &str, document: &str) -> Result<CaptionTrack> {
    validate_language(language)?;
    if document.len() > MAX_BYTES {
        return Err(limit("SubRip document exceeds 12 KiB"));
    }
    let normalized = document
        .strip_prefix('\u{feff}')
        .unwrap_or(document)
        .replace("\r\n", "\n");
    if normalized.contains('\r') {
        return Err(invalid("Use LF or CRLF SubRip line endings"));
    }
    let mut lines = normalized.lines().peekable();
    let mut cues = Vec::new();
    while let Some(number) = lines.find(|line| !line.is_empty()) {
        if cues.len() >= MAX_CUES {
            return Err(limit("Caption track exceeds 128 cues"));
        }
        if !number.bytes().all(|byte| byte.is_ascii_digit())
            || number.parse::<u32>().ok().is_none_or(|number| number == 0)
        {
            return Err(invalid(
                "Each SubRip cue starts with a positive decimal number",
            ));
        }
        let (start, end) = lines
            .next()
            .and_then(|line| line.split_once("-->"))
            .ok_or_else(|| invalid("Each SubRip cue requires a start and an end"))?;
        let mut text = String::new();
        while let Some(line) = lines.next_if(|line| !line.is_empty()) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(line);
        }
        cues.push(Cue {
            start_ms: parse_clock(start)?,
            end_ms: parse_clock(end)?,
            text,
        });
    }
    let track = CaptionTrack {
        language: language.into(),
        cues,
    };
    track.document()?;
    Ok(track)
}

#[cfg(test)]
#[path = "captions_coverage_tests.rs"]
mod captions_coverage_tests;
