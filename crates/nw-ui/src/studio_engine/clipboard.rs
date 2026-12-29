//! Clipboard helpers (Cut, Copy, Paste, Paste Attributes, Remove Attributes).

use super::{ClipProps, StudioEditState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AttributeMask {
    pub(crate) motion: bool,
    pub(crate) opacity: bool,
    pub(crate) speed: bool,
    pub(crate) color: bool,
    pub(crate) effects: bool,
    pub(crate) audio: bool,
}

impl Default for AttributeMask {
    fn default() -> Self {
        Self {
            motion: true,
            opacity: true,
            speed: false,
            color: true,
            effects: true,
            audio: true,
        }
    }
}

impl StudioEditState {
    pub(crate) fn copy_selected_clip(&mut self) -> bool {
        let Some(id) = self.primary_selected() else {
            return false;
        };
        let props = self.props_of(id);
        self.clipboard = Some((id, props));
        true
    }

    pub(crate) fn apply_paste_attributes(&mut self, mask: AttributeMask) -> usize {
        let Some((_, src)) = self.clipboard.clone() else {
            return 0;
        };
        let targets = self.data.selected_ids.clone();
        for id in &targets {
            let dst = self.props_mut(*id);
            if mask.motion {
                dst.pos_x = src.pos_x;
                dst.pos_y = src.pos_y;
                dst.scale = src.scale;
                dst.scale_width = src.scale_width;
                dst.uniform_scale = src.uniform_scale;
                dst.rotation = src.rotation;
                dst.anchor_x = src.anchor_x;
                dst.anchor_y = src.anchor_y;
            }
            if mask.opacity {
                dst.opacity = src.opacity;
                dst.blend = src.blend;
            }
            if mask.speed {
                dst.speed_pct = src.speed_pct;
                dst.reverse = src.reverse;
                dst.time_interp = src.time_interp;
            }
            if mask.color {
                dst.color_grade_attached = src.color_grade_attached;
                dst.grade = src.grade.clone();
            }
            if mask.effects {
                dst.effects = src.effects.clone();
            }
            if mask.audio {
                dst.gain_db = src.gain_db;
                dst.pan = src.pan;
            }
        }
        if !targets.is_empty() {
            self.record("Paste Attributes");
        }
        targets.len()
    }

    pub(crate) fn apply_remove_attributes(&mut self, mask: AttributeMask) -> usize {
        let targets = self.data.selected_ids.clone();
        let def = ClipProps::default();
        for id in &targets {
            let dst = self.props_mut(*id);
            if mask.motion {
                dst.pos_x = def.pos_x;
                dst.pos_y = def.pos_y;
                dst.scale = def.scale;
                dst.scale_width = def.scale_width;
                dst.rotation = def.rotation;
            }
            if mask.opacity {
                dst.opacity = def.opacity;
                dst.blend = def.blend;
            }
            if mask.speed {
                dst.speed_pct = def.speed_pct;
                dst.reverse = def.reverse;
            }
            if mask.color {
                dst.color_grade_attached = false;
                dst.grade = def.grade.clone();
            }
            if mask.effects {
                dst.effects.clear();
            }
            if mask.audio {
                dst.gain_db = def.gain_db;
                dst.pan = def.pan;
            }
        }
        if !targets.is_empty() {
            self.record("Remove Attributes");
        }
        targets.len()
    }
}
