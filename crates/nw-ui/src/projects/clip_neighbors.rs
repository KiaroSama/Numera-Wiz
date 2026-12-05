//! Keep neighboring edit targets in the same captured clip inspection.
use super::*;

pub(super) fn decode(result: &Value, clip: &Value) -> Result<Option<ClipNeighbors>, String> {
    let Some(neighbors) = result.get("adjacent_clips") else {
        return Ok(None);
    };
    let neighbors: ClipNeighbors =
        serde_json::from_value(neighbors.clone()).map_err(|error| error.to_string())?;
    let left = neighbors.left.as_ref().map(|id| id.as_str());
    let right = neighbors.right.as_ref().map(|id| id.as_str());
    let selected = clip["id"].as_str();
    if [left, right]
        .into_iter()
        .flatten()
        .any(|id| Some(id) == selected)
        || (left.is_some() && left == right)
    {
        return Err("Adjacent clip projection repeats a clip identity".into());
    }
    Ok(Some(neighbors))
}

impl Group {
    pub(super) fn adjacent_edit_targets(&self) -> (Option<&str>, Option<&str>) {
        let Some(clip) = &self.clip else {
            return (None, None);
        };
        if let Some(neighbors) = &self.clip_neighbors {
            return (
                neighbors.left.as_ref().map(|id| id.as_str()),
                neighbors.right.as_ref().map(|id| id.as_str()),
            );
        }
        let Ok(end) = clip.end() else {
            return (None, None);
        };
        let left = self.viewport.items.iter().find(|neighbor| {
            neighbor.track_id == clip.track_id
                && neighbor.sequence_start.checked_add(neighbor.duration).ok()
                    == Some(clip.sequence_start)
        });
        let right =
            self.viewport.items.iter().find(|neighbor| {
                neighbor.track_id == clip.track_id && neighbor.sequence_start == end
            });
        (
            left.map(|neighbor| neighbor.id.as_str()),
            right.map(|neighbor| neighbor.id.as_str()),
        )
    }
}
