//! Human input strings become exact canonical parameters once, at the click.
use super::*;
use nw_domain::projects::{
    CompositionPolicy, PlaceSourceClock, SequenceInput, SequenceSettings, TrackInput, TrackKind,
    clip_gain,
};

#[derive(Clone)]
pub(super) struct ExactForm {
    pub num: String,
    pub den: String,
}
impl ExactForm {
    pub fn new(num: &str, den: &str) -> Self {
        Self {
            num: num.into(),
            den: den.into(),
        }
    }
    pub fn from_time(value: Rational) -> Self {
        Self {
            num: value.numerator().to_string(),
            den: value.denominator().to_string(),
        }
    }

    pub fn value(&self) -> Result<Rational, String> {
        if self.num.len() > 20 || self.den.len() > 20 {
            return Err("Exact time exceeds its integer bound".into());
        }
        Rational::new(
            self.num
                .parse()
                .map_err(|_| "Expected an integer numerator")?,
            self.den
                .parse()
                .map_err(|_| "Expected a positive integer denominator")?,
        )
        .map_err(|error| error.message)
    }

    pub fn stepped_frame(&self, rate: Rational, frames: i64) -> Result<Rational, String> {
        let current =
            nw_domain::projects::grid_tick(self.value()?, rate).map_err(|error| error.message)?;
        let target = current
            .checked_add_signed(frames)
            .and_then(|index| i64::try_from(index).ok())
            .ok_or("Frame position exceeds the sequence clock")?;
        Rational::new(target, 1)
            .and_then(|index| {
                index.checked_mul(Rational::new(rate.denominator(), rate.numerator())?)
            })
            .map_err(|error| error.message)
    }
}
pub(super) struct Forms {
    pub project_name: String,
    pub bin_name: String,
    pub bin_rename: String,
    pub clip_rename: Option<super::clip_rename::Draft>,
    pub sequence_name: String,
    pub width: String,
    pub height: String,
    pub frame_rate: ExactForm,
    pub sample_rate: String,
    pub audio_layout: String,
    pub straight_alpha: bool,
    pub video_tracks: String,
    pub audio_tracks: String,
    pub registered: bool,
    pub rgba: String,
    pub duration: ExactForm,
    pub source_start: ExactForm,
    pub source_end: ExactForm,
    pub asset_relative: bool,
    pub sequence_start: ExactForm,
    pub delta: ExactForm,
    pub split: ExactForm,
    pub trim_head: ExactForm,
    pub trim_tail: ExactForm,
    pub slip_delta: ExactForm,
    pub roll_delta: ExactForm,
    pub slide_delta: ExactForm,
    pub dip_frames: u16,
    pub track_gain_centidb: i16,
    pub clip_gain_mode: clip_gain::Mode,
    pub clip_gain_centidb: i16,
    pub viewport_start: ExactForm,
    pub viewport_end: ExactForm,
    pub preview_at: ExactForm,
    pub program_resolution: nw_domain::preview::ProgramPreviewResolution,
    pub edl_document: String,
    pub edl_reels: String,
    pub track_imports: BTreeMap<TrackExchange, (String, String)>,
    #[cfg(not(target_arch = "wasm32"))]
    pub native_preview_sound: bool,
    pub marker_name: String,
    pub marker_comment: String,
    pub marker_kind: nw_domain::projects::MarkerKind,
    pub marker_at: ExactForm,
    pub marker_length: ExactForm,
    pub marker_color: String,
}
impl Default for Forms {
    fn default() -> Self {
        Self {
            project_name: "New project".into(),
            bin_name: String::new(),
            bin_rename: String::new(),
            clip_rename: None,
            sequence_name: "Sequence".into(),
            width: "1920".into(),
            height: "1080".into(),
            frame_rate: ExactForm::new("25", "1"),
            sample_rate: "48000".into(),
            audio_layout: "stereo".into(),
            straight_alpha: false,
            video_tracks: "Video\nSource".into(),
            audio_tracks: "Audio".into(),
            registered: false,
            rgba: "0.2, 0.4, 0.8, 1".into(),
            duration: ExactForm::new("4", "1"),
            source_start: ExactForm::new("0", "1"),
            source_end: ExactForm::new("4", "1"),
            asset_relative: false,
            sequence_start: ExactForm::new("0", "1"),
            delta: ExactForm::new("2", "1"),
            split: ExactForm::new("4", "1"),
            trim_head: ExactForm::new("0", "1"),
            trim_tail: ExactForm::new("0", "1"),
            slip_delta: ExactForm::new("0", "1"),
            roll_delta: ExactForm::new("0", "1"),
            slide_delta: ExactForm::new("0", "1"),
            dip_frames: 2,
            track_gain_centidb: 0,
            clip_gain_mode: clip_gain::Mode::Set,
            clip_gain_centidb: 0,
            viewport_start: ExactForm::new("0", "1"),
            viewport_end: ExactForm::new("8", "1"),
            preview_at: ExactForm::new("0", "1"),
            program_resolution: nw_domain::preview::ProgramPreviewResolution::default(),
            edl_document: String::new(),
            edl_reels: String::new(),
            track_imports: BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            native_preview_sound: true,
            marker_name: String::new(),
            marker_comment: String::new(),
            marker_kind: nw_domain::projects::MarkerKind::default(),
            marker_at: ExactForm::new("0", "1"),
            marker_length: ExactForm::new("0", "1"),
            marker_color: "blue".into(),
        }
    }
}
impl Forms {
    pub fn sequence(&self) -> Result<Value, String> {
        nw_domain::projects::label(&self.sequence_name).map_err(|error| error.message)?;
        let settings = SequenceSettings {
            width: self.width.parse().map_err(|_| "Width must be an integer")?,
            height: self
                .height
                .parse()
                .map_err(|_| "Height must be an integer")?,
            frame_rate: self.frame_rate.value()?,
            sample_rate: self
                .sample_rate
                .parse()
                .map_err(|_| "Sample rate must be an integer")?,
            audio_layout: self.audio_layout.clone(),
            composition: self
                .straight_alpha
                .then_some(CompositionPolicy::EncodedRgb8StraightSourceOverV1),
        };
        settings.validate().map_err(|error| error.message)?;
        let mut tracks = Vec::new();
        for (names, kind) in [
            (&self.video_tracks, TrackKind::Video),
            (&self.audio_tracks, TrackKind::Audio),
        ] {
            for name in names.lines().filter(|name| !name.is_empty()) {
                nw_domain::projects::label(name).map_err(|error| error.message)?;
                if tracks.len() >= 64 {
                    return Err("A sequence can contain at most 64 explicit tracks".into());
                }
                tracks.push(TrackInput {
                    kind,
                    name: name.into(),
                });
            }
        }
        if tracks.is_empty() {
            return Err("Name at least one video or audio track".into());
        }
        Ok(json!(SequenceInput {
            name: self.sequence_name.clone(),
            settings,
            tracks
        }))
    }
    pub fn range(&self) -> Result<TimeRange, String> {
        let range = TimeRange {
            start: self.viewport_start.value()?,
            end: self.viewport_end.value()?,
        };
        range.validate().map_err(|error| error.message)?;
        Ok(range)
    }
    pub fn place(
        &self,
        group: &Group,
        asset: Option<&Asset>,
        stream: Option<u32>,
    ) -> Result<Value, String> {
        let sequence = group.view.sequence.as_deref().ok_or("Select a sequence")?;
        let track = group.view.track.as_deref().ok_or("Select a track")?;
        let source = if self.registered {
            let asset = asset.ok_or("Inspect a registered source first")?;
            let stream = stream.ok_or("Select the physical source stream")?;
            if !asset.probe.streams.iter().any(|item| item.index == stream) {
                return Err("The selected stream is absent from this inspected source".into());
            }
            json!({"kind":"registered","asset_id":asset.id,"stream_index":stream})
        } else {
            let channels = self
                .rgba
                .split(',')
                .map(|value| value.trim().parse::<f64>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "RGBA needs four finite numbers")?;
            let rgba: [f64; 4] = channels
                .try_into()
                .map_err(|_| "RGBA needs four channels")?;
            if rgba
                .iter()
                .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
            {
                return Err("RGBA channels must be finite and between zero and one".into());
            }
            json!({"kind":"solid_color","rgba":rgba,"duration":self.duration.value()?})
        };
        let mut params = json!({"sequence_id":sequence,"track_id":track,"source":source,
            "source_range":{"start":self.source_start.value()?,"end":self.source_end.value()?},
            "sequence_start":self.sequence_start.value()?,"collision":"reject"});
        if self.registered && self.asset_relative {
            params["source_clock"] = json!(PlaceSourceClock::AssetRelative);
        }
        Ok(params)
    }
}
