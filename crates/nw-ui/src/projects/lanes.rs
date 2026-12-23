//! One captured time rail for all visible tracks. A drag sends one canonical edit on release.
mod clip;
mod rail;
pub(super) mod trim;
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
    clip_rail: Option<[f32; 2]>,
    edit: LaneEdit,
}

#[derive(Clone)]
enum LaneEdit {
    Source(SingleSource),
    SourcePatch(PlacePatchedInput),
    Trim(trim::LaneTrim),
    Move {
        track: String,
        kind: TrackKind,
        ids: Vec<String>,
        start_fraction: f64,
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

fn pointer_ticks(time: f64, rate: Rational) -> Result<f64, String> {
    let ticks = time * seconds(rate);
    if rate <= Rational::ZERO || !ticks.is_finite() || ticks.abs() > 9_007_199_254_740_991.0 {
        return Err("Choose a shorter visible range for exact pointer edits.".into());
    }
    Ok(ticks)
}

fn snap_to_grid(time: f64, rate: Rational) -> Result<Rational, String> {
    let ticks = pointer_ticks(time, rate)?;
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

pub(super) fn rail_fraction(rail: egui::Rect, x: f32) -> f64 {
    (f64::from(x) - f64::from(rail.left())) / f64::from(rail.width())
}

const NO_COMMON_GRID: &str = "Choose an exact position that aligns all patched tracks.";

// The rate ratio is reduced, so its numerator has an inverse modulo its denominator.
fn inverse_modulo(value: i128, modulus: i128) -> i128 {
    let (mut a, mut b) = (modulus, value.rem_euclid(modulus));
    let (mut previous, mut current) = (0, 1);
    while b != 0 {
        let quotient = a / b;
        (a, b) = (b, a % b);
        (previous, current) = (current, previous - quotient * current);
    }
    previous.rem_euclid(modulus)
}

fn wide_gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn multiply_modulo(a: u128, b: u128, modulus: u128) -> u128 {
    let (mut a, mut b) = (a % modulus, b % modulus);
    if let Some(product) = a.checked_mul(b) {
        return product % modulus;
    }
    let mut result = 0;
    while b != 0 {
        if b & 1 != 0 {
            result = (result + a) % modulus;
        }
        a = (a + a) % modulus;
        b >>= 1;
    }
    result
}

fn translated_residue(
    offset: Rational,
    anchor: Rational,
    rate: Rational,
    modulus: u128,
) -> Option<u128> {
    let delta = i128::from(offset.numerator()) * i128::from(anchor.denominator())
        - i128::from(anchor.numerator()) * i128::from(offset.denominator());
    let mut numerators = [delta.unsigned_abs(), rate.numerator() as u128, modulus];
    for denominator in [
        offset.denominator() as u128,
        anchor.denominator() as u128,
        rate.denominator() as u128,
    ] {
        let mut reduced = denominator;
        for numerator in &mut numerators {
            let factor = wide_gcd(*numerator, reduced);
            *numerator /= factor;
            reduced /= factor;
        }
        if reduced != 1 {
            return None;
        }
    }
    let magnitude = numerators
        .into_iter()
        .fold(1, |product, part| multiply_modulo(product, part, modulus));
    Some(if delta < 0 {
        magnitude
    } else {
        (modulus - magnitude) % modulus
    })
}

fn snap_common_grid(
    windows: &[(Rational, Rational, Rational)],
    range: TimeRange,
    requested: f64,
) -> Result<Rational, String> {
    let (anchor_rate, anchor, _) = windows
        .iter()
        .min_by_key(|(rate, _, _)| *rate)
        .copied()
        .ok_or("Patch a source before dragging")?;
    let tick = Rational::new(anchor_rate.denominator(), anchor_rate.numerator())
        .map_err(|error| error.message)?;
    let (mut residue, mut period) = (0u128, 1u128);

    // In anchor ticks n, each endpoint must satisfy n * (p / q) + shift in Z.
    // All tracks in a sequence use one of its two frame or sample rates.
    for &(rate, start, end) in windows {
        if rate <= Rational::ZERO {
            return Err(NO_COMMON_GRID.into());
        }
        let numerator = rate.numerator() as u128 * tick.numerator() as u128;
        let denominator = rate.denominator() as u128 * tick.denominator() as u128;
        let common = wide_gcd(numerator, denominator);
        let (p, q) = (numerator / common, denominator / common);
        let inverse = inverse_modulo(p as i128, q as i128) as u128;
        for offset in [start, end] {
            let shift = translated_residue(offset, anchor, rate, q).ok_or(NO_COMMON_GRID)?;
            if q > 1 {
                let required = multiply_modulo(shift, inverse, q);
                if period != 1 && (period != q || residue != required) {
                    return Err(NO_COMMON_GRID.into());
                }
                (residue, period) = (required, q);
            }
        }
    }

    let pointer = pointer_ticks(requested + seconds(anchor), anchor_rate)?;
    let nearest = ((pointer - residue as f64) / period as f64).round() as i128;
    // The pointer lies in the view. Only the neighboring common points can
    // compete with the rounded point when it falls outside the half-open view.
    [nearest, nearest - 1, nearest + 1]
        .into_iter()
        .filter_map(|index| {
            let frame = index
                .checked_mul(period as i128)?
                .checked_add(residue as i128)?;
            let frame = i64::try_from(frame).ok()?;
            let at = Rational::new(frame, 1)
                .and_then(|ticks| ticks.checked_mul(tick))
                .and_then(|time| time.checked_sub(anchor))
                .ok()?;
            let admitted = range.contains(at)
                && windows.iter().all(|(rate, start, end)| {
                    [start, end].into_iter().all(|offset| {
                        at.checked_add(*offset)
                            .and_then(|time| grid_tick(time, *rate))
                            .is_ok()
                    })
                });
            admitted.then_some((at, (pointer - frame as f64).abs()))
        })
        .min_by(|(a, distance_a), (b, distance_b)| {
            distance_a.total_cmp(distance_b).then_with(|| b.cmp(a))
        })
        .map(|(at, _)| at)
        .ok_or_else(|| NO_COMMON_GRID.into())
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
    let requested =
        seconds(group.view.range.start) + fraction * width_in_seconds(group.view.range)?;
    snap_common_grid(&windows, group.view.range, requested)
}

impl LaneDrag {
    fn capture(group: &Group, edit: LaneEdit, clip_rail: Option<egui::Rect>) -> Option<Self> {
        Some(Self {
            key: group.key.clone(),
            sequence: group.view.sequence.clone()?,
            clip_rail: clip_rail.map(|rail| [rail.left(), rail.right()]),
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
                LaneEdit::Trim(edit) => edit.targets(group, track),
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
        if self
            .clip_rail
            .is_some_and(|origin| origin != [rail.left(), rail.right()])
        {
            return Err("The timeline resized during the drag. Start the drag again.".into());
        }
        let fraction = rail_fraction(rail, x);
        match &self.edit {
            LaneEdit::Source(source) => {
                let at = snap_time(group.view.range, rate, fraction)?;
                let mut params = json!({"sequence_id":self.sequence,"track_id":track.id,
                    "source":source.source,"source_range":source.range,"sequence_start":at,"collision":"reject"});
                if let Some(clock) = source.clock {
                    params["source_clock"] = json!(clock);
                }
                Ok(("clips.place", params))
            }
            LaneEdit::SourcePatch(input) => {
                let mut input = input.clone();
                input.sequence_start = snap_patched_drop(group, &input, fraction)?;
                let params = serde_json::to_value(input).map_err(|error| error.to_string())?;
                Ok(("clips.place_patched", params))
            }
            LaneEdit::Trim(edit) => {
                let inspected = group
                    .track
                    .as_ref()
                    .ok_or("Inspect the track before trimming.")?;
                let input = edit.input_for_group(group, inspected.grid, fraction)?;
                let params = serde_json::to_value(input).map_err(|error| error.to_string())?;
                Ok(("clips.trim", params))
            }
            LaneEdit::Move {
                track: origin,
                ids,
                start_fraction,
                ..
            } => {
                let delta = drag_delta(group.view.range, rate, fraction - *start_fraction)?;
                let mut params = json!({"clip_ids":ids,"delta":delta,"collision":"reject","link_policy":"expand"});
                if origin != track.id.as_str() {
                    params["target_track_id"] = json!(track.id);
                }
                Ok(("clips.move", params))
            }
        }
    }
}

#[cfg(test)]
pub(super) fn captured_trim_for_test(
    original: &Group,
    current: &Group,
    trim: trim::LaneTrim,
    track: &TrackSummary,
    rails: (egui::Rect, egui::Rect),
    x: f32,
) -> Result<(&'static str, Value), String> {
    let (captured, released) = rails;
    LaneDrag::capture(original, LaneEdit::Trim(trim), Some(captured))
        .expect("A captured fixture sequence")
        .intent(current, track, released, x)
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
}
