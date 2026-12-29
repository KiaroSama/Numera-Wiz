//! Graphics layers (Text, Vertical Text, Rectangle, Ellipse, Polygon), align/distribute/arrange,
//! captions, transcript cues, and real SRT/VTT exporter.

use eframe::egui::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphicsKind {
    Text,
    VerticalText,
    Rectangle,
    Ellipse,
    Polygon,
}

impl GraphicsKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::VerticalText => "Vertical Text",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Polygon => "Polygon",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlignAxis {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GraphicsLayer {
    pub(crate) id: u32,
    pub(crate) kind: GraphicsKind,
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) visible: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) font_size: f32,
    pub(crate) color: Color32,
    pub(crate) bg_color: Color32,
}

impl GraphicsLayer {
    pub(crate) fn new_default(id: u32, kind: GraphicsKind) -> Self {
        let (w, h, text, bg) = match kind {
            GraphicsKind::Text => (0.55, 0.14, "Sample Title", Color32::TRANSPARENT),
            GraphicsKind::VerticalText => (0.12, 0.55, "Title", Color32::TRANSPARENT),
            GraphicsKind::Rectangle => (
                0.36,
                0.18,
                "",
                Color32::from_rgba_unmultiplied(47, 107, 223, 210),
            ),
            GraphicsKind::Ellipse => (
                0.22,
                0.28,
                "",
                Color32::from_rgba_unmultiplied(230, 81, 0, 210),
            ),
            GraphicsKind::Polygon => (
                0.24,
                0.26,
                "",
                Color32::from_rgba_unmultiplied(67, 160, 71, 210),
            ),
        };
        Self {
            id,
            kind,
            name: format!("{} {}", kind.label(), id),
            text: text.into(),
            visible: true,
            x: 0.5,
            y: 0.5,
            w,
            h,
            font_size: 28.0,
            color: Color32::WHITE,
            bg_color: bg,
        }
    }

    pub(crate) fn align_to_frame(&mut self, axis: AlignAxis) {
        match axis {
            AlignAxis::Left => self.x = self.w * 0.5 + 0.04,
            AlignAxis::CenterH => self.x = 0.5,
            AlignAxis::Right => self.x = 1.0 - self.w * 0.5 - 0.04,
            AlignAxis::Top => self.y = self.h * 0.5 + 0.05,
            AlignAxis::CenterV => self.y = 0.5,
            AlignAxis::Bottom => self.y = 1.0 - self.h * 0.5 - 0.06,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CaptionSegment {
    pub(crate) id: u32,
    pub(crate) start_frame: i64,
    pub(crate) end_frame: i64,
    pub(crate) text: String,
    pub(crate) speaker: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TranscriptCue {
    pub(crate) id: u32,
    pub(crate) start_frame: i64,
    pub(crate) end_frame: i64,
    pub(crate) speaker: String,
    pub(crate) text: String,
}

pub(crate) fn default_transcript() -> Vec<TranscriptCue> {
    vec![
        TranscriptCue {
            id: 1,
            start_frame: 12,
            end_frame: 120,
            speaker: "Speaker 1".into(),
            text: "Sunlight settles across the calm horizon as the opening shot fades in.".into(),
        },
        TranscriptCue {
            id: 2,
            start_frame: 132,
            end_frame: 228,
            speaker: "Speaker 1".into(),
            text: "Notice how the aurora transitions cleanly into the forest cutaway.".into(),
        },
        TranscriptCue {
            id: 3,
            start_frame: 324,
            end_frame: 444,
            speaker: "Speaker 1".into(),
            text: "Warm desert dunes build momentum toward the final sequence.".into(),
        },
    ]
}

fn fmt_srt_time(frame: i64, fps: f64) -> String {
    let ms = ((frame.max(0) as f64 / fps.max(1.0)) * 1000.0).round() as u64;
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let rem = ms % 1000;
    format!("{h:02}:{m:02}:{s:02},{rem:03}")
}

pub(crate) fn export_captions_srt(captions: &[CaptionSegment], fps: f64) -> String {
    let mut out = String::new();
    for (i, c) in captions.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            fmt_srt_time(c.start_frame, fps),
            fmt_srt_time(c.end_frame, fps),
            c.text.trim()
        ));
    }
    out
}

pub(crate) fn export_captions_vtt(captions: &[CaptionSegment], fps: f64) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in captions {
        let s = fmt_srt_time(c.start_frame, fps).replace(',', ".");
        let e = fmt_srt_time(c.end_frame, fps).replace(',', ".");
        out.push_str(&format!("{s} --> {e}\n{}\n\n", c.text.trim()));
    }
    out
}
