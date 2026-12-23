//! Sequence marker CSV with exact captured clock fields and reversible text escaping.
use super::{
    EntityId, MarkerColor, MarkerKind, ProjectId, Revision, SequenceMarker, grid_tick, hash,
    invalid, label, limit, views::MarkerSummary,
};
use crate::{DomainError, Result, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const COMMAND: &str = "markers.export";
pub const MAX_MARKERS: usize = 128;
pub const MAX_DOCUMENT_BYTES: usize = 96 * 1024;
const HEADER: &str = concat!(
    "sequence_id,sequence,marker_id,name,comment,kind,color,",
    "start_seconds,end_seconds,duration_seconds,start_frame,end_frame,duration_frames,",
    "frame_rate,nominal_frame_rate,start_timecode,end_timecode\r\n",
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Csv,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_MARKERS), extend("uniqueItems" = true))]
    pub marker_ids: Vec<EntityId>,
    #[serde(default)]
    pub format: Format,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if self.marker_ids.len() > MAX_MARKERS {
            return Err(limit(
                "Select up to 128 sequence markers for one CSV export",
            ));
        }
        if self.marker_ids.iter().collect::<BTreeSet<_>>().len() != self.marker_ids.len() {
            return Err(invalid("Marker export IDs must be distinct"));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub project_id: ProjectId,
    pub selection: Input,
    pub frame_rate: Rational,
    pub nominal_frame_rate: u64,
    #[schemars(length(max = MAX_MARKERS), extend("uniqueItems" = true))]
    pub marker_ids: Vec<EntityId>,
    pub encoded_bytes: usize,
    pub document_sha256: String,
    pub document: String,
}

impl Export {
    pub fn verify(&self) -> Result<()> {
        self.selection.validate()?;
        let actual: BTreeSet<_> = self.marker_ids.iter().collect();
        let requested: BTreeSet<_> = self.selection.marker_ids.iter().collect();
        if self.marker_ids.len() > MAX_MARKERS
            || actual.len() != self.marker_ids.len()
            || (!requested.is_empty() && requested != actual)
            || self.nominal_frame_rate != nominal_rate(self.frame_rate)?
            || self.document.len() != self.encoded_bytes
            || self.document.len() > MAX_DOCUMENT_BYTES
            || !self.document.starts_with(HEADER)
            || self.document_sha256 != hash(self.document.as_bytes())
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "The marker CSV differs from its verified scope or document identity",
            ));
        }
        Ok(())
    }
}

pub fn export(
    project_id: ProjectId,
    selection: Input,
    sequence_name: &str,
    frame_rate: Rational,
    mut markers: Vec<MarkerSummary>,
) -> Result<Export> {
    selection.validate()?;
    if markers.len() > MAX_MARKERS {
        return Err(limit(
            "Select a smaller set of up to 128 markers for CSV export",
        ));
    }
    label(sequence_name)?;
    let nominal_frame_rate = nominal_rate(frame_rate)?;
    markers.sort_unstable_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    let mut document = HEADER.to_owned();
    let mut marker_ids = Vec::with_capacity(markers.len());
    for marker in markers {
        label(&marker.name)?;
        let payload = SequenceMarker {
            at: marker.at,
            length: marker.length,
            color: marker.color,
            kind: marker.kind,
            comment: marker.comment,
        };
        let start = payload.position_on(frame_rate)?;
        let end_time = payload.at.checked_add(payload.length)?;
        let end = grid_tick(end_time, frame_rate)?;
        let fields = [
            selection.sequence_id.to_string(),
            sequence_name.to_owned(),
            marker.id.to_string(),
            marker.name,
            payload.comment.unwrap_or_default(),
            marker_kind(payload.kind).into(),
            marker_color(payload.color).into(),
            fraction(payload.at),
            fraction(end_time),
            fraction(payload.length),
            start.to_string(),
            end.to_string(),
            (end - start).to_string(),
            fraction(frame_rate),
            nominal_frame_rate.to_string(),
            timecode(start, nominal_frame_rate),
            timecode(end, nominal_frame_rate),
        ];
        for (index, field) in fields.iter().enumerate() {
            if index != 0 {
                document.push(',');
            }
            cell(&mut document, field, matches!(index, 1 | 3 | 4));
        }
        document.push_str("\r\n");
        if document.len() > MAX_DOCUMENT_BYTES {
            return Err(limit(
                "Marker CSV exceeds 96 KiB; select a smaller set of markers",
            ));
        }
        marker_ids.push(marker.id);
    }
    let result = Export {
        project_id,
        selection,
        frame_rate,
        nominal_frame_rate,
        marker_ids,
        encoded_bytes: document.len(),
        document_sha256: hash(document.as_bytes()),
        document,
    };
    result.verify()?;
    Ok(result)
}

fn nominal_rate(rate: Rational) -> Result<u64> {
    if rate <= Rational::ZERO || rate > Rational::new(1000, 1)? {
        return Err(invalid(
            "Marker export requires an admitted sequence frame rate",
        ));
    }
    let (num, den) = (rate.numerator(), rate.denominator());
    Ok(num.div_euclid(den) as u64 + u64::from(num.rem_euclid(den) != 0))
}

fn timecode(frame: u64, nominal_rate: u64) -> String {
    let second = frame / nominal_rate;
    let width = if nominal_rate > 100 { 3 } else { 2 };
    let index = frame % nominal_rate;
    format!(
        "{:02}:{:02}:{:02}:{index:0width$}",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

fn fraction(value: Rational) -> String {
    format!("{}/{}", value.numerator(), value.denominator())
}

fn marker_kind(kind: MarkerKind) -> &'static str {
    match kind {
        MarkerKind::Standard => "standard",
        MarkerKind::Cue => "cue",
    }
}

fn marker_color(color: MarkerColor) -> &'static str {
    match color {
        MarkerColor::Blue => "blue",
        MarkerColor::Green => "green",
        MarkerColor::Orange => "orange",
        MarkerColor::Red => "red",
        MarkerColor::Violet => "violet",
    }
}

fn cell(output: &mut String, text: &str, user_text: bool) {
    output.push('"');
    if user_text
        && (text.starts_with(['\'', '\t', '\r', '\n'])
            || text
                .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                .starts_with(['=', '+', '-', '@']))
    {
        output.push('\'');
    }
    for character in text.chars() {
        if character == '"' {
            output.push('"');
        }
        output.push(character);
    }
    output.push('"');
}
