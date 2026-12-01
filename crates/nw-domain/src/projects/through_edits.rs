//! Bounded discovery of cuts the canonical through-edit resolver can join.
use super::*;
use crate::time::TimeRange;
use edit::{AllocatedIds, ProjectEditIntent, ProjectRead, resolve_edit};
use std::collections::VecDeque;

pub const COMMAND: &str = "timeline.through_edits.list";
pub const MAX_SCANNED_CLIPS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub revision: Revision,
    pub range: TimeRange,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub left_id: EntityId,
    pub right_id: EntityId,
    pub boundary: Rational,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Matches {
    pub project_id: ProjectId,
    pub selection: Input,
    pub candidates: Vec<Candidate>,
}

pub fn list<R: ProjectRead>(
    read: &R,
    input: Input,
    mut check_cancelled: impl FnMut() -> Result<()>,
) -> Result<Matches> {
    input.range.validate()?;
    if read.header().revision != input.revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "Through-edit scan revision changed",
        ));
    }
    read.header().writable()?;
    let _: Sequence = read.entity(&input.sequence_id)?.payload("sequence")?;
    let track: Track = read.entity(&input.track_id)?.payload("track")?;
    if track.sequence_id != input.sequence_id {
        return Err(invalid(
            "Through-edit track is outside the selected sequence",
        ));
    }

    // The boundary at range start includes a left clip ending there, so start
    // one edit tick earlier without changing the requested half-open search.
    let tick = Rational::new(track.grid.denominator(), track.grid.numerator())?;
    let scan_start = if input.range.start > tick {
        input.range.start.checked_sub(tick)?
    } else {
        Rational::ZERO
    };
    check_cancelled()?;
    let rows = read
        .intersecting(
            &input.sequence_id,
            &input.track_id,
            scan_start,
            input.range.end,
            MAX_SCANNED_CLIPS,
        )
        .map_err(|error| {
            if error.code == "RESOURCE_LIMIT" {
                limit("Through-edit search covers at most 64 clips; narrow the timeline range")
            } else {
                error
            }
        })?;
    let mut inspected = Vec::with_capacity(rows.len());
    for row in rows {
        let clip: Clip = row.payload("clip")?;
        if clip.sequence_id != input.sequence_id || clip.track_id != input.track_id {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Clip index points outside the selected sequence track",
            ));
        }
        inspected.push((row.id, clip));
    }
    inspected.sort_unstable_by_key(|(_, clip)| clip.sequence_start);
    let mut candidates = Vec::new();
    for pair in inspected.windows(2) {
        check_cancelled()?;
        let [(left_id, left), (right_id, right)] = pair else {
            unreachable!("Two adjacent clips")
        };
        if !input.range.contains(right.sequence_start)
            || left.end()? != right.sequence_start
            || left.source_id != right.source_id
        {
            continue;
        }
        let target = JoinThroughEditInput {
            left_id: left_id.clone(),
            right_id: right_id.clone(),
        };
        match resolve_edit(
            read,
            ProjectEditIntent::JoinThroughEdit(target.clone()),
            AllocatedIds(VecDeque::new()),
        ) {
            Ok(_) => candidates.push(Candidate {
                left_id: target.left_id,
                right_id: target.right_id,
                boundary: right.sequence_start,
            }),
            Err(error)
                if matches!(
                    error.code.as_str(),
                    "THROUGH_EDIT_REQUIRED"
                        | "ENTITY_LOCKED"
                        | "UNSUPPORTED_SEMANTIC_NODE"
                        | "OFF_GRID"
                        | "CLIP_COLLISION"
                        | "VALIDATION_ERROR"
                ) => {}
            Err(error) => return Err(error),
        }
    }
    check_cancelled()?;
    Ok(Matches {
        project_id: read.header().id.clone(),
        selection: input,
        candidates,
    })
}
