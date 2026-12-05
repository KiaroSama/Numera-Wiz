//! One captured time rail for all visible tracks. A drag sends one canonical edit on release.
use super::*;
use nw_domain::projects::{
    PlaceInput, PlacePatchedInput, PlaceSource, PlaceSourceClock, SourcePatchCollision, SourceSpan,
    grid_tick,
};

#[derive(Clone)]
struct SingleSource {
    source: PlaceSource,
    range: SourceSpan,
    clock: Option<PlaceSourceClock>,
    track_kind: TrackKind,
}

#[derive(Clone)]
pub(super) struct ArmedSource {
    label: String,
    edit: LaneEdit,
}
impl ArmedSource {
    pub(super) fn patched(label: String, input: PlacePatchedInput) -> Self {
        Self {
            label,
            edit: LaneEdit::SourcePatch(input),
        }
    }
}

#[derive(Clone)]
struct LaneDrag {
    key: GroupKey,
    sequence: String,
    edit: LaneEdit,
}

#[derive(Clone)]
enum LaneEdit {
    Source(SingleSource),
    SourcePatch(PlacePatchedInput),
    Move {
        track: String,
        kind: TrackKind,
        ids: Vec<String>,
        pointer_start: f32,
    },
}

pub(super) fn cancel_lane_drag(ctx: &egui::Context) {
    if egui::DragAndDrop::has_payload_of_type::<LaneDrag>(ctx) {
        drop(egui::DragAndDrop::take_payload::<LaneDrag>(ctx));
    }
}

fn seconds(time: Rational) -> f64 {
    time.numerator() as f64 / time.denominator() as f64
}

fn width_in_seconds(range: TimeRange) -> Result<f64, String> {
    range
        .end
        .checked_sub(range.start)
        .map(seconds)
        .map_err(|error| error.message)
}

fn snap_to_grid(time: f64, rate: Rational) -> Result<Rational, String> {
    let ticks = time * seconds(rate);
    if rate <= Rational::ZERO || !ticks.is_finite() || ticks.abs() > 9_007_199_254_740_991.0 {
        return Err("Choose a shorter visible range for exact pointer edits.".into());
    }
    Rational::new(ticks.round() as i64, 1)
        .and_then(|tick| tick.checked_mul(Rational::new(rate.denominator(), rate.numerator())?))
        .map_err(|error| error.message)
}

pub(super) fn snap_time(
    range: TimeRange,
    rate: Rational,
    fraction: f64,
) -> Result<Rational, String> {
    if !(0.0..1.0).contains(&fraction) {
        return Err("Drop inside the visible time rail.".into());
    }
    let at = snap_to_grid(
        seconds(range.start) + fraction * width_in_seconds(range)?,
        rate,
    )?;
    if at < range.start || at >= range.end {
        return Err("The nearest track tick lies outside the visible range.".into());
    }
    Ok(at)
}

pub(super) fn drag_delta(
    range: TimeRange,
    rate: Rational,
    fraction: f64,
) -> Result<Rational, String> {
    snap_to_grid(fraction * width_in_seconds(range)?, rate)
}

pub(super) fn snap_patched_drop(
    group: &Group,
    input: &PlacePatchedInput,
    fraction: f64,
) -> Result<Rational, String> {
    if !(0.0..1.0).contains(&fraction) {
        return Err("Drop inside the visible time rail.".into());
    }
    let settings = &group.sequence.as_ref().ok_or("Select a sequence")?.settings;
    let audio = Rational::new(i64::from(settings.sample_rate), 1).map_err(|error| error.message)?;
    let rate = |id: &nw_domain::projects::EntityId| {
        group
            .tracks
            .items
            .iter()
            .find(|track| track.id == *id)
            .map(|track| match track.kind {
                TrackKind::Video => settings.frame_rate,
                TrackKind::Audio => audio,
            })
            .ok_or("A patched lane is outside this captured sequence")
    };
    let mut windows = Vec::new();
    let mut max_end = Rational::ZERO;
    for patch in &input.patches {
        let duration = patch
            .source_range
            .duration()
            .map_err(|error| error.message)?;
        let end = patch
            .offset
            .checked_add(duration)
            .map_err(|error| error.message)?;
        windows.push((rate(&patch.track_id)?, patch.offset, end));
        max_end = max_end.max(end);
    }
    if input.collision == SourcePatchCollision::Insert {
        let insert_rates = input
            .patches
            .iter()
            .map(|patch| &patch.track_id)
            .chain(&input.sync_track_ids);
        for id in insert_rates {
            windows.push((rate(id)?, Rational::ZERO, max_end));
        }
    }
    let (anchor_rate, anchor, _) = windows
        .iter()
        .min_by_key(|(rate, _, _)| *rate)
        .copied()
        .ok_or("Patch a source before dragging")?;
    let requested =
        seconds(group.view.range.start) + fraction * width_in_seconds(group.view.range)?;
    let anchor_position = requested + seconds(anchor);
    let center = snap_to_grid(anchor_position, anchor_rate)?;
    let tick = Rational::new(anchor_rate.denominator(), anchor_rate.numerator())
        .map_err(|error| error.message)?;
    let admitted = |at: Rational| {
        at >= group.view.range.start
            && at < group.view.range.end
            && windows.iter().all(|(rate, start, end)| {
                [start, end].into_iter().all(|offset| {
                    at.checked_add(*offset)
                        .and_then(|time| grid_tick(time, *rate))
                        .is_ok()
                })
            })
    };
    // Try the nearest common grid, then the bounded neighboring ticks.
    let preferred_side = if anchor_position < seconds(center) {
        -1
    } else {
        1
    };
    for distance in 0..=64 {
        for signed in [distance * preferred_side, -distance * preferred_side] {
            let at = Rational::new(signed, 1)
                .and_then(|distance| center.checked_add(distance.checked_mul(tick)?))
                .and_then(|at| at.checked_sub(anchor))
                .map_err(|error| error.message)?;
            if admitted(at) {
                return Ok(at);
            }
        }
    }
    Err("Choose an exact position that aligns all patched tracks.".into())
}

impl LaneDrag {
    fn capture(group: &Group, edit: LaneEdit) -> Option<Self> {
        Some(Self {
            key: group.key.clone(),
            sequence: group.view.sequence.clone()?,
            edit,
        })
    }

    fn targets(&self, group: &Group, track: &TrackSummary) -> bool {
        self.key.generation == group.key.generation
            && self.key.project == group.key.project
            && self.key.revision == group.key.revision
            && self.key.snapshot == group.key.snapshot
            && Some(self.sequence.as_str()) == group.view.sequence.as_deref()
            && !track.locked
            && match &self.edit {
                LaneEdit::Source(source) => source.track_kind == track.kind,
                LaneEdit::SourcePatch(input) => {
                    input.patches.iter().any(|patch| patch.track_id == track.id)
                }
                LaneEdit::Move {
                    track: origin,
                    kind,
                    ids,
                    ..
                } => *kind == track.kind && (origin == track.id.as_str() || ids.len() == 1),
            }
    }

    fn intent(
        &self,
        group: &Group,
        track: &TrackSummary,
        rail: egui::Rect,
        x: f32,
    ) -> Result<(&'static str, Value), String> {
        if !self.targets(group, track) {
            return Err("Drop on a compatible unlocked track in this captured sequence.".into());
        }
        let settings = &group.sequence.as_ref().ok_or("Select a sequence")?.settings;
        let rate = match track.kind {
            TrackKind::Video => settings.frame_rate,
            TrackKind::Audio => {
                Rational::new(i64::from(settings.sample_rate), 1).map_err(|error| error.message)?
            }
        };
        let width = f64::from(rail.width());
        match &self.edit {
            LaneEdit::Source(source) => {
                let at = snap_time(group.view.range, rate, f64::from(x - rail.left()) / width)?;
                let mut params = json!({"sequence_id":self.sequence,"track_id":track.id,
                    "source":source.source,"source_range":source.range,"sequence_start":at,"collision":"reject"});
                if let Some(clock) = source.clock {
                    params["source_clock"] = json!(clock);
                }
                Ok(("clips.place", params))
            }
            LaneEdit::SourcePatch(input) => {
                let mut input = input.clone();
                input.sequence_start =
                    snap_patched_drop(group, &input, f64::from(x - rail.left()) / width)?;
                let params = serde_json::to_value(input).map_err(|error| error.to_string())?;
                Ok(("clips.place_patched", params))
            }
            LaneEdit::Move {
                track: origin,
                ids,
                pointer_start,
                ..
            } => {
                let delta = drag_delta(
                    group.view.range,
                    rate,
                    f64::from(x - *pointer_start) / width,
                )?;
                let mut params = json!({"clip_ids":ids,"delta":delta,"collision":"reject","link_policy":"expand"});
                if origin != track.id.as_str() {
                    params["target_track_id"] = json!(track.id);
                }
                Ok(("clips.move", params))
            }
        }
    }
}

impl Group {
    pub(super) fn current_track_query(&self) -> Option<(Phase, &'static str, Value)> {
        self.view.track.as_ref().map(|track| {
            (
                Phase::Track,
                "projects.inspect",
                json!({"projection":"entity","entity_id":track,"limit":PAGE}),
            )
        })
    }

    pub(super) fn current_clip_query(&mut self) -> Option<(Phase, &'static str, Value)> {
        if self.view.clip.is_none() {
            self.view.clip = self
                .viewport
                .items
                .iter()
                .find(|clip| Some(clip.track_id.as_str()) == self.view.track.as_deref())
                .map(|clip| clip.id.to_string());
        }
        self.view.clip.as_ref().map(|clip| {
            (
                Phase::Clip,
                "projects.inspect",
                json!({"projection":"entity","entity_id":clip,"limit":PAGE,"include_adjacent":true}),
            )
        })
    }

    pub(super) fn viewport_track_ids(&self) -> Result<Vec<&str>, String> {
        if self.view.show_lanes {
            if self.tracks.next.is_some()
                || self.tracks.accuracy != "exact"
                || self.tracks.items.len() != self.tracks.total
                || !(1..=64).contains(&self.tracks.items.len())
            {
                return Err("Track lanes require a complete captured track list.".into());
            }
            Ok(self
                .tracks
                .items
                .iter()
                .map(|track| track.id.as_str())
                .collect())
        } else {
            Ok(vec![self.view.track.as_deref().ok_or("Select a track")?])
        }
    }

    pub(super) fn viewport_params(&self) -> Result<Value, String> {
        Ok(
            json!({"projection":"viewport","sequence_id":self.view.sequence,
            "track_ids":self.viewport_track_ids()?,"range":self.view.range,"limit":PAGE}),
        )
    }

    pub(super) fn accepts_viewport(&self, viewport: &Page<ClipSummary>) -> Result<bool, String> {
        let tracks = self.viewport_track_ids()?;
        Ok(viewport.items.iter().all(|clip| {
            tracks.contains(&clip.track_id.as_str())
                && clip.sequence_start >= Rational::ZERO
                && clip.duration > Rational::ZERO
        }))
    }
}

impl WizApp {
    pub(super) fn toggle_project_lanes(&mut self, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let mut view = group.view.clone();
        view.show_lanes = !view.show_lanes;
        self.project_reselect(view, ctx);
    }

    pub(super) fn arm_project_source(&mut self) -> Result<(), String> {
        if !self.project_ready() {
            return Err("Refresh before preparing a source.".into());
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let asset = self.projects.asset.as_deref();
        let input: PlaceInput = serde_json::from_value(self.projects.forms.place(
            group,
            asset,
            self.projects.stream,
        )?)
        .map_err(|error| error.to_string())?;
        input
            .source_range
            .duration()
            .map_err(|error| error.message)?;
        let (label, track_kind) = match &input.source {
            PlaceSource::SolidColor { .. } => ("Solid color".to_owned(), TrackKind::Video),
            PlaceSource::Registered { stream_index, .. } => {
                let asset = asset.ok_or("Select a registered source")?;
                let stream = asset
                    .probe
                    .streams
                    .iter()
                    .find(|stream| stream.index == *stream_index)
                    .ok_or("Select a physical source stream")?;
                let kind = match stream.kind {
                    nw_domain::mux::StreamKind::Video if !stream.attached_picture() => {
                        TrackKind::Video
                    }
                    nw_domain::mux::StreamKind::Audio => TrackKind::Audio,
                    _ => return Err("Select an ordinary video or audio stream.".into()),
                };
                (
                    format!("{} · stream {}", asset.display_name, stream.index),
                    kind,
                )
            }
        };
        self.projects.armed_source = Some(ArmedSource {
            label,
            edit: LaneEdit::Source(SingleSource {
                source: input.source,
                range: input.source_range,
                clock: input.source_clock,
                track_kind,
            }),
        });
        self.status = "Source window captured. Drag the source into a compatible track.".into();
        Ok(())
    }

    pub(super) fn track_lanes(&mut self, ui: &mut egui::Ui, group: &Group) {
        let allow_edit = self.project_ready()
            && !self.projects.source_form
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked)
            && group.viewport.next.is_none()
            && group.viewport.accuracy == "exact"
            && group.viewport.items.len() == group.viewport.total;
        if !allow_edit && group.viewport.next.is_some() {
            ui.label("Apply a shorter visible range to edit across these tracks.");
        }
        if let Some(source) = &self.projects.armed_source {
            let clear = ui
                .horizontal_wrapped(|ui| {
                    let handle = ui.add_enabled(
                        allow_edit,
                        egui::Label::new(format!("Drag {}", source.label))
                            .sense(egui::Sense::drag()),
                    );
                    if handle.drag_started_by(egui::PointerButton::Primary)
                        && let Some(drag) = LaneDrag::capture(group, source.edit.clone())
                    {
                        egui::DragAndDrop::set_payload(ui.ctx(), drag);
                    }
                    ui.button("Clear source").clicked()
                })
                .inner;
            if clear {
                self.projects.armed_source = None;
            }
        }
        let mut selection = None;
        let mut drop = None;
        egui::ScrollArea::vertical()
            .id_salt("project-track-lanes")
            .show(ui, |ui| {
                let width = ui.available_width();
                if width < 130.0 {
                    ui.label("Widen the timeline to edit track lanes.");
                    return;
                }
                let label_width = (width * 0.28).clamp(94.0, 160.0);
                let (ruler, painter) =
                    ui.allocate_painter(egui::vec2(width, 23.0), egui::Sense::hover());
                painter.text(
                    egui::pos2(ruler.rect.left() + label_width, ruler.rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{} s", exact(group.view.range.start)),
                    egui::FontId::monospace(12.0),
                    ui.visuals().text_color(),
                );
                painter.text(
                    ruler.rect.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    format!("{} s", exact(group.view.range.end)),
                    egui::FontId::monospace(12.0),
                    ui.visuals().text_color(),
                );
                for track in &group.tracks.items {
                    let height = self
                        .projects
                        .viewport_session
                        .lane_height(group, track.kind);
                    let (row, painter) =
                        ui.allocate_painter(egui::vec2(width, height), egui::Sense::hover());
                    let split = row.rect.left() + label_width;
                    let rail = egui::Rect::from_min_max(
                        egui::pos2(split, row.rect.top()),
                        row.rect.right_bottom(),
                    );
                    let header = egui::Rect::from_min_max(
                        row.rect.min,
                        egui::pos2(split, row.rect.bottom()),
                    );
                    let header_hit = ui.interact(
                        header,
                        ui.scope_id().with(("lane-track", track.id.as_str())),
                        egui::Sense::click(),
                    );
                    let pointer_in_lane = ui.rect_contains_pointer(rail);
                    let target = allow_edit
                        && pointer_in_lane
                        && egui::DragAndDrop::payload::<LaneDrag>(ui.ctx())
                            .is_some_and(|drag| drag.targets(group, track));
                    painter.rect_filled(
                        rail,
                        egui::CornerRadius::same(3),
                        if target {
                            ui.visuals().selection.bg_fill
                        } else {
                            ui.visuals().faint_bg_color
                        },
                    );
                    let mark = if track.locked {
                        " · locked"
                    } else if !track.enabled {
                        " · off"
                    } else {
                        ""
                    };
                    painter.with_clip_rect(header).text(
                        header.left_center() + egui::vec2(4.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}{}", track.name, mark),
                        egui::FontId::proportional(13.0),
                        ui.visuals().text_color(),
                    );
                    if self.project_ready() && header_hit.clicked() {
                        selection = Some((track.id.to_string(), None));
                    }
                    for clip in group
                        .viewport
                        .items
                        .iter()
                        .filter(|clip| clip.track_id == track.id)
                    {
                        if self.track_lane_clip(
                            ui,
                            group,
                            clip,
                            &painter,
                            rail,
                            allow_edit && !track.locked,
                        ) {
                            selection = Some((track.id.to_string(), Some(clip.id.to_string())));
                        }
                    }
                    if allow_edit
                        && pointer_in_lane
                        && egui::DragAndDrop::has_payload_of_type::<LaneDrag>(ui.ctx())
                        && ui.input(|input| {
                            input.pointer.button_released(egui::PointerButton::Primary)
                        })
                        && let Some(drag) = egui::DragAndDrop::take_payload::<LaneDrag>(ui.ctx())
                        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    {
                        drop = Some(drag.intent(group, track, rail, pointer.x));
                    }
                }
            });
        match (drop, selection) {
            (Some(Ok((command, params))), _) => self.mutate_project(command, params, ui.ctx()),
            (Some(Err(error)), _) => self.error = Some(error),
            (None, Some((track, clip))) => {
                let mut view = group.view.clone();
                view.track = Some(track);
                view.clip = clip;
                self.project_reselect(view, ui.ctx());
            }
            _ => {}
        }
    }

    fn track_lane_clip(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        clip: &ClipSummary,
        painter: &egui::Painter,
        rail: egui::Rect,
        allow_edit: bool,
    ) -> bool {
        let Ok(end) = clip.sequence_start.checked_add(clip.duration) else {
            return false;
        };
        let Ok(width) = width_in_seconds(group.view.range) else {
            return false;
        };
        let x = |at: Rational| {
            at.checked_sub(group.view.range.start).ok().map(|offset| {
                rail.left() + (seconds(offset) / width).clamp(0.0, 1.0) as f32 * rail.width()
            })
        };
        let (Some(left), Some(right)) = (x(clip.sequence_start), x(end)) else {
            return false;
        };
        if right <= left {
            return false;
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(left, rail.top() + 3.0),
            egui::pos2(right, rail.bottom() - 3.0),
        );
        let inspected = group.view.clip.as_deref() == Some(clip.id.as_str());
        let seeds = self
            .projects
            .clip_selection
            .as_ref()
            .filter(|selection| selection.matches(group));
        let seed = seeds.is_some_and(|selection| selection.seeds.contains(clip.id.as_str()));
        let fill = if seed || inspected {
            ui.visuals().selection.bg_fill
        } else {
            ui.visuals().widgets.active.bg_fill
        };
        painter.rect_filled(rect, egui::CornerRadius::same(4), fill);
        if let Some(label_id) = clip.label_id {
            let band = egui::Rect::from_min_max(
                rect.left_top(),
                egui::pos2((rect.left() + 4.0).min(rect.right()), rect.bottom()),
            );
            painter.rect_filled(
                band,
                egui::CornerRadius::same(2),
                asset_labels::clip_color(label_id),
            );
        }
        if rect.width() > 72.0 {
            painter.with_clip_rect(rect).text(
                rect.left_center() + egui::vec2(5.0, 0.0),
                egui::Align2::LEFT_CENTER,
                {
                    let short_id = clip.id.as_str().get(..8).unwrap_or(clip.id.as_str());
                    clip.label_id.map_or_else(
                        || format!("Clip {short_id}"),
                        |label| format!("Clip {short_id} · {}", label.name()),
                    )
                },
                egui::FontId::proportional(12.0),
                ui.visuals().text_color(),
            );
        }
        let hit = ui.interact(
            rect,
            ui.scope_id().with(("lane-clip", clip.id.as_str())),
            if allow_edit {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::click()
            },
        );
        if allow_edit
            && hit.drag_started_by(egui::PointerButton::Primary)
            && let Some(press) = ui.input(|input| input.pointer.press_origin())
            && let Some(track) = group
                .tracks
                .items
                .iter()
                .find(|track| track.id == clip.track_id)
        {
            let ids = if seed {
                seeds
                    .expect("Selected clip seeds")
                    .seeds
                    .iter()
                    .cloned()
                    .collect()
            } else {
                vec![clip.id.to_string()]
            };
            if let Some(drag) = LaneDrag::capture(
                group,
                LaneEdit::Move {
                    track: clip.track_id.to_string(),
                    kind: track.kind,
                    ids,
                    pointer_start: press.x,
                },
            ) {
                egui::DragAndDrop::set_payload(ui.ctx(), drag);
            }
        }
        let clicked = self.project_ready() && hit.clicked();
        if clicked && ui.input(|input| input.modifiers.shift) {
            self.project_toggle_clip_seed(clip.id.as_str());
            return false;
        }
        clicked
    }
}
