//! Marker CRUD, CSV export, and clip manipulation helpers.

use super::{AppliedEffect, StudioEditState, StudioMarker};
use eframe::egui::Color32;

pub(crate) fn default_studio_markers() -> Vec<StudioMarker> {
    vec![
        StudioMarker {
            id: 1,
            frame: 5,
            duration_frames: 0,
            name: "Open".into(),
            comment: "Opening sunrise reflection".into(),
            color: Color32::from_rgb(76, 175, 80),
            kind: "Comment",
        },
        StudioMarker {
            id: 2,
            frame: 156,
            duration_frames: 0,
            name: "Cutaway".into(),
            comment: "Misty forest enters on V2".into(),
            color: Color32::from_rgb(230, 81, 0),
            kind: "Comment",
        },
        StudioMarker {
            id: 3,
            frame: 396,
            duration_frames: 0,
            name: "Midpoint".into(),
            comment: "Desert dunes peak".into(),
            color: Color32::from_rgb(220, 56, 56),
            kind: "Comment",
        },
        StudioMarker {
            id: 4,
            frame: 518,
            duration_frames: 0,
            name: "Closing shot".into(),
            comment: "Neon loop finale".into(),
            color: Color32::from_rgb(66, 148, 240),
            kind: "Chapter",
        },
    ]
}

impl StudioEditState {
    pub(crate) fn add_marker(
        &mut self,
        frame: i64,
        name: String,
        comment: String,
        kind: &'static str,
        color: Color32,
        duration_frames: i64,
    ) {
        let id = self.alloc_id();
        self.data.markers.push(StudioMarker {
            id,
            frame: frame.max(0),
            duration_frames: duration_frames.max(0),
            name,
            comment,
            color,
            kind,
        });
        self.data.markers.sort_by_key(|m| m.frame);
        self.record("Add Marker");
    }

    pub(crate) fn next_marker_frame(&self, current: i64) -> Option<i64> {
        self.data
            .markers
            .iter()
            .filter(|m| m.frame > current)
            .map(|m| m.frame)
            .min()
    }

    pub(crate) fn prev_marker_frame(&self, current: i64) -> Option<i64> {
        self.data
            .markers
            .iter()
            .filter(|m| m.frame < current)
            .map(|m| m.frame)
            .max()
    }

    pub(crate) fn export_markers_csv(&self, fps: f64) -> String {
        let mut out = String::from("Name,Time,Duration,Type,Comment\n");
        for m in &self.data.markers {
            let t = m.frame as f64 / fps.max(1.0);
            let d = m.duration_frames as f64 / fps.max(1.0);
            out.push_str(&format!(
                "\"{}\",{t:.3},{d:.3},{},\"{}\"\n",
                m.name.replace('"', "\"\""),
                m.kind,
                m.comment.replace('"', "\"\"")
            ));
        }
        out
    }

    pub(crate) fn attach_effect(
        &mut self,
        clip_id: u32,
        name: impl Into<String>,
        is_transition: bool,
    ) {
        let n = name.into();
        let props = self.props_mut(clip_id);
        props.effects.push(AppliedEffect {
            name: n.clone(),
            enabled: true,
            is_transition,
            intensity: 100.0,
        });
        self.record(format!("Apply {n}"));
    }

    pub(crate) fn apply_color_grade_to_selected(&mut self) -> bool {
        let Some(id) = self.primary_selected() else {
            return false;
        };
        self.props_mut(id).color_grade_attached = true;
        self.record("Add Color Grading");
        true
    }
}
