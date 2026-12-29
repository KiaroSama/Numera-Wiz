//! Built-in Numera Wiz Demo Project state, bins, Main Edit sequence, timeline clips, and texture cache.

use super::demo_video::{self, DemoGraphic, DemoScene};
use eframe::egui::{self, Color32, TextureHandle, TextureOptions};

pub(super) const DEMO_FPS: f64 = 24.0;
pub(super) const DEMO_SEQ_DURATION_S: f32 = 26.75;
/// Initial playhead matching 00:00:04:06 (frame 102 at 24 fps -> warm Ocean Sunset reflection).
pub(super) const DEMO_INITIAL_PLAYHEAD_FRAME: i64 = 102;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ProjectBin {
    #[default]
    Root,
    Footage,
    Audio,
    Graphics,
    Sequences,
}

impl ProjectBin {
    pub(super) const TOP_BINS: [Self; 4] =
        [Self::Footage, Self::Audio, Self::Graphics, Self::Sequences];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Root => "",
            Self::Footage => "Footage",
            Self::Audio => "Audio",
            Self::Graphics => "Graphics",
            Self::Sequences => "Sequences",
        }
    }

    pub(super) const fn item_count(self) -> usize {
        match self {
            Self::Root => 12,
            Self::Footage => 6,
            Self::Audio => 1,
            Self::Graphics => 3,
            Self::Sequences => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectViewMode {
    List,
    Icon,
    Freeform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipTrack {
    V2,
    V1,
    A1,
    A2,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct DemoClip {
    pub(super) id: u32,
    pub(super) name: &'static str,
    pub(super) track: ClipTrack,
    pub(super) scene: Option<DemoScene>,
    pub(super) start_s: f32,
    pub(super) duration_s: f32,
    pub(super) source_in_s: f32,
    pub(super) color: Color32,
    pub(super) has_fx: bool,
    pub(super) has_cross_dissolve: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct DemoMarker {
    pub(super) time_s: f32,
    pub(super) color: Color32,
    pub(super) label: &'static str,
}

pub(super) const DEMO_MARKERS: [DemoMarker; 4] = [
    DemoMarker {
        time_s: 0.2,
        color: Color32::from_rgb(76, 175, 80),
        label: "Opening sunrise",
    },
    DemoMarker {
        time_s: 6.5,
        color: Color32::from_rgb(230, 81, 0),
        label: "Cutaway enters",
    },
    DemoMarker {
        time_s: 16.5,
        color: Color32::from_rgb(220, 56, 56),
        label: "Desert peak",
    },
    DemoMarker {
        time_s: 21.6,
        color: Color32::from_rgb(66, 148, 240),
        label: "Neon finale",
    },
];

pub(super) fn default_clips() -> Vec<DemoClip> {
    let v1_col = Color32::from_rgb(0x1c, 0x48, 0x62);
    let v2_col = Color32::from_rgb(0x6e, 0x38, 0x17);
    let a1_col = Color32::from_rgb(0x1d, 0x4b, 0x64);
    let a2_col = Color32::from_rgb(0x36, 0x56, 0x1a);
    vec![
        // V2 cutaway
        DemoClip {
            id: 20,
            name: "Misty_Forest.mp4",
            track: ClipTrack::V2,
            scene: Some(DemoScene::Forest),
            start_s: 6.5,
            duration_s: 4.0,
            source_in_s: 1.0,
            color: v2_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        // V1 main edit
        DemoClip {
            id: 1,
            name: "Ocean_Sunset.mp4",
            track: ClipTrack::V1,
            scene: Some(DemoScene::OceanSunset),
            start_s: 0.0,
            duration_s: 5.0,
            source_in_s: 1.0,
            color: v1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 2,
            name: "Aurora_Timelapse.mp4",
            track: ClipTrack::V1,
            scene: Some(DemoScene::Aurora),
            start_s: 5.0,
            duration_s: 4.5,
            source_in_s: 2.0,
            color: v1_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 3,
            name: "City_Night_Drive.mp4",
            track: ClipTrack::V1,
            scene: Some(DemoScene::CityNight),
            start_s: 9.5,
            duration_s: 4.0,
            source_in_s: 0.5,
            color: v1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 4,
            name: "Desert_Dunes.mp4",
            track: ClipTrack::V1,
            scene: Some(DemoScene::Dunes),
            start_s: 13.5,
            duration_s: 5.0,
            source_in_s: 3.0,
            color: v1_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 5,
            name: "Misty_Forest.mp4",
            track: ClipTrack::V1,
            scene: Some(DemoScene::Forest),
            start_s: 18.5,
            duration_s: 3.0,
            source_in_s: 1.0,
            color: v1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 6,
            name: "Neon_Loop.mov",
            track: ClipTrack::V1,
            scene: Some(DemoScene::Plasma),
            start_s: 21.5,
            duration_s: 5.25,
            source_in_s: 2.0,
            color: v1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        // A1 linked clip audio
        DemoClip {
            id: 101,
            name: "Ocean_Sunset.mp4",
            track: ClipTrack::A1,
            scene: Some(DemoScene::OceanSunset),
            start_s: 0.0,
            duration_s: 5.0,
            source_in_s: 1.0,
            color: a1_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 102,
            name: "Aurora_Timelapse.mp4",
            track: ClipTrack::A1,
            scene: Some(DemoScene::Aurora),
            start_s: 5.0,
            duration_s: 4.5,
            source_in_s: 2.0,
            color: a1_col,
            has_fx: true,
            has_cross_dissolve: true,
        },
        DemoClip {
            id: 103,
            name: "City_Night_Drive.mp4",
            track: ClipTrack::A1,
            scene: Some(DemoScene::CityNight),
            start_s: 9.5,
            duration_s: 4.0,
            source_in_s: 0.5,
            color: a1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 104,
            name: "Desert_Dunes.mp4",
            track: ClipTrack::A1,
            scene: Some(DemoScene::Dunes),
            start_s: 13.5,
            duration_s: 5.0,
            source_in_s: 3.0,
            color: a1_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 105,
            name: "Misty_Forest.mp4",
            track: ClipTrack::A1,
            scene: Some(DemoScene::Forest),
            start_s: 18.5,
            duration_s: 3.0,
            source_in_s: 1.0,
            color: a1_col,
            has_fx: false,
            has_cross_dissolve: false,
        },
        DemoClip {
            id: 106,
            name: "Neon_Loop.mov",
            track: ClipTrack::A1,
            scene: Some(DemoScene::Plasma),
            start_s: 21.5,
            duration_s: 5.25,
            source_in_s: 2.0,
            color: a1_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
        // A2 music bed
        DemoClip {
            id: 201,
            name: "Ambient_Score.wav",
            track: ClipTrack::A2,
            scene: None,
            start_s: 0.0,
            duration_s: DEMO_SEQ_DURATION_S,
            source_in_s: 0.0,
            color: a2_col,
            has_fx: true,
            has_cross_dissolve: false,
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SourceItem {
    Scene(DemoScene),
    Graphic(DemoGraphic),
}

pub(super) struct DemoProjectState {
    pub(super) title: String,
    pub(super) active_sequence: &'static str,
    pub(super) current_bin: ProjectBin,
    pub(super) view_mode: ProjectViewMode,
    pub(super) bin_search: String,
    pub(super) bin_thumb_size: f32,
    pub(super) clips: Vec<DemoClip>,
    pub(super) selected_clip_id: Option<u32>,
    pub(super) loaded_source: Option<SourceItem>,
    pub(super) program_zoom: &'static str,
    pub(super) program_res: &'static str,
    pub(super) safe_margins: bool,
    pub(super) loop_playback: bool,
    pub(super) home_open: bool,
    pub(super) source_tex: Option<(SourceItem, TextureHandle)>,
    pub(super) program_tex: Option<(DemoScene, i64, u32, u64, TextureHandle)>,
    pub(super) thumbs: [Option<TextureHandle>; 6],
    pub(super) graphic_thumbs: [Option<TextureHandle>; 3],
}

impl Default for DemoProjectState {
    fn default() -> Self {
        Self {
            title: "Numera Wiz – Demo Project".into(),
            active_sequence: "Main Edit",
            current_bin: ProjectBin::Root,
            view_mode: ProjectViewMode::Icon,
            bin_search: String::new(),
            bin_thumb_size: 110.0,
            clips: default_clips(),
            selected_clip_id: None,
            loaded_source: None,
            program_zoom: "Fit",
            program_res: "1/2",
            safe_margins: false,
            loop_playback: false,
            home_open: false,
            source_tex: None,
            program_tex: None,
            thumbs: [None, None, None, None, None, None],
            graphic_thumbs: [None, None, None],
        }
    }
}

impl DemoProjectState {
    pub(super) fn active_scene_at(&self, time_s: f32) -> (DemoScene, f32) {
        // V2 takes priority over V1
        for clip in self.clips.iter().filter(|c| c.track == ClipTrack::V2) {
            if time_s >= clip.start_s
                && time_s < clip.start_s + clip.duration_s
                && let Some(scene) = clip.scene
            {
                return (scene, clip.source_in_s + (time_s - clip.start_s));
            }
        }
        for clip in self.clips.iter().filter(|c| c.track == ClipTrack::V1) {
            if time_s >= clip.start_s
                && time_s < clip.start_s + clip.duration_s
                && let Some(scene) = clip.scene
            {
                return (scene, clip.source_in_s + (time_s - clip.start_s));
            }
        }
        (DemoScene::OceanSunset, time_s)
    }

    pub(super) fn selected_clip(&self) -> Option<&DemoClip> {
        let id = self.selected_clip_id?;
        self.clips.iter().find(|c| c.id == id)
    }

    pub(super) fn ensure_program_texture(
        &mut self,
        ctx: &egui::Context,
        playhead_frame: i64,
    ) -> &TextureHandle {
        self.ensure_program_texture_graded(
            ctx,
            playhead_frame,
            None,
            super::studio_engine::DisplayMode::Composite,
        )
    }

    pub(super) fn ensure_program_texture_graded(
        &mut self,
        ctx: &egui::Context,
        playhead_frame: i64,
        grade: Option<&super::studio_engine::ColorGrade>,
        display_mode: super::studio_engine::DisplayMode,
    ) -> &TextureHandle {
        let time_s = (playhead_frame as f32 / DEMO_FPS as f32).clamp(0.0, DEMO_SEQ_DURATION_S);
        let (scene, local_t) = self.active_scene_at(time_s);
        let width: u32 = match self.program_res {
            "Full" => 640,
            "1/4" => 320,
            _ => 480,
        };
        let bucket = (local_t * 12.0).round() as i64;
        let g_key =
            grade.map(|g| g.hash_key()).unwrap_or(0) ^ ((display_mode as u64).wrapping_mul(0x9e37));
        let needs_render = !matches!(
            &self.program_tex,
            Some((s, b, w, gk, _)) if *s == scene && *b == bucket && *w == width && *gk == g_key
        );
        if needs_render {
            let h = ((width as usize) * 9 / 16).max(2);
            let mut img = demo_video::render_scene_image(scene, width as usize, h, local_t);
            if let Some(g) = grade {
                g.apply_to_image(&mut img);
            }
            match display_mode {
                super::studio_engine::DisplayMode::Red => {
                    for p in img.pixels_mut() {
                        p[1] = p[0];
                        p[2] = p[0];
                    }
                }
                super::studio_engine::DisplayMode::Green => {
                    for p in img.pixels_mut() {
                        p[0] = p[1];
                        p[2] = p[1];
                    }
                }
                super::studio_engine::DisplayMode::Blue => {
                    for p in img.pixels_mut() {
                        p[0] = p[2];
                        p[1] = p[2];
                    }
                }
                super::studio_engine::DisplayMode::Alpha => {
                    for p in img.pixels_mut() {
                        p[0] = 255;
                        p[1] = 255;
                        p[2] = 255;
                    }
                }
                _ => {}
            }
            let handle = ctx.load_texture("nw-demo-program", img, TextureOptions::LINEAR);
            self.program_tex = Some((scene, bucket, width, g_key, handle));
        }
        &self.program_tex.as_ref().expect("just loaded").4
    }

    pub(super) fn ensure_scene_thumb(
        &mut self,
        ctx: &egui::Context,
        scene: DemoScene,
    ) -> &TextureHandle {
        let idx = DemoScene::ALL.iter().position(|s| *s == scene).unwrap_or(0);
        if self.thumbs[idx].is_none() {
            let t = 2.0 + idx as f32 * 0.6;
            let img = demo_video::render_scene_image(scene, 96, 54, t);
            let h = ctx.load_texture(format!("nw-demo-thumb-{idx}"), img, TextureOptions::LINEAR);
            self.thumbs[idx] = Some(h);
        }
        self.thumbs[idx].as_ref().expect("just loaded")
    }

    pub(super) fn ensure_graphic_thumb(
        &mut self,
        ctx: &egui::Context,
        graphic: DemoGraphic,
    ) -> &TextureHandle {
        let idx = DemoGraphic::ALL
            .iter()
            .position(|g| *g == graphic)
            .unwrap_or(0);
        if self.graphic_thumbs[idx].is_none() {
            let img = demo_video::render_graphic_image(graphic, 96, 54, 0.35);
            let h = ctx.load_texture(
                format!("nw-demo-graphic-{idx}"),
                img,
                TextureOptions::LINEAR,
            );
            self.graphic_thumbs[idx] = Some(h);
        }
        self.graphic_thumbs[idx].as_ref().expect("just loaded")
    }

    pub(super) fn ensure_source_texture(
        &mut self,
        ctx: &egui::Context,
        item: SourceItem,
    ) -> &TextureHandle {
        let needs = !matches!(&self.source_tex, Some((it, _)) if *it == item);
        if needs {
            let img = match item {
                SourceItem::Scene(s) => demo_video::render_scene_image(s, 480, 270, 2.5),
                SourceItem::Graphic(g) => demo_video::render_graphic_image(g, 480, 270, 0.35),
            };
            let h = ctx.load_texture("nw-demo-source", img, TextureOptions::LINEAR);
            self.source_tex = Some((item, h));
        }
        &self.source_tex.as_ref().expect("just loaded").1
    }

    pub(super) fn split_at_playhead(&mut self, playhead_frame: i64) -> bool {
        let t = playhead_frame as f32 / DEMO_FPS as f32;
        if let Some(pos) = self.clips.iter().position(|c| {
            c.track == ClipTrack::V1 && t > c.start_s + 0.15 && t < c.start_s + c.duration_s - 0.15
        }) {
            let orig = self.clips[pos];
            let left_dur = t - orig.start_s;
            let right_dur = orig.duration_s - left_dur;
            let next_id = self.clips.iter().map(|c| c.id).max().unwrap_or(200) + 1;
            self.clips[pos].duration_s = left_dur;
            self.clips.insert(
                pos + 1,
                DemoClip {
                    id: next_id,
                    start_s: t,
                    duration_s: right_dur,
                    source_in_s: orig.source_in_s + left_dur,
                    has_cross_dissolve: false,
                    ..orig
                },
            );
            return true;
        }
        false
    }
}

pub(super) fn format_timecode_24(frame: i64) -> String {
    let f = frame.max(0);
    let ff = f % 24;
    let total_s = f / 24;
    let ss = total_s % 60;
    let mm = (total_s / 60) % 60;
    let hh = total_s / 3600;
    format!("{hh:02}:{mm:02}:{ss:02}:{ff:02}")
}
