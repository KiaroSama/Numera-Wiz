//! Reviewed video export from a registered SDR picture.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    avc_export::{
        Audio, Bitrate, ComputePolicy, Container, Crop, Detail, Encode, EncodeInput, GpuStages,
        NvencProfile, NvidiaDeviceId, PictureAdjustment, PictureLook, PictureTransform, Preset,
        RateMode, Resize, ResizeAspect, Rotation, Strength, VideoCodec,
    },
    mux::StreamKind,
    records::Asset,
};

mod adjustment;

pub(super) struct AvcUi {
    picture: Option<u32>,
    audio: Option<u32>,
    bitrate: u16,
    crf: u8,
    quantizer: u8,
    codec: VideoCodec,
    average_kbps: u32,
    rate_mode: Option<RateMode>,
    preset: Preset,
    picture_transform: Option<PictureTransform>,
    color_errors: [Option<String>; 4],
    compute: ComputeChoice,
    nvidia_profile: NvidiaProfileChoice,
    av1_qindex: String,
    av1_main10_qindex: String,
    nvidia_uuid: String,
    nvidia_mirror: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComputeChoice {
    Auto,
    CpuOnly,
    RequireNvidia,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NvidiaProfileChoice {
    Fixed(NvencProfile),
    Av1Main,
    Av1Main10,
}

impl Default for AvcUi {
    fn default() -> Self {
        Self {
            picture: None,
            audio: None,
            bitrate: 128,
            crf: 18,
            quantizer: 4,
            codec: VideoCodec::H264,
            average_kbps: 2000,
            rate_mode: None,
            preset: Preset::Balanced,
            picture_transform: None,
            color_errors: Default::default(),
            compute: ComputeChoice::Auto,
            nvidia_profile: NvidiaProfileChoice::Fixed(NvencProfile::H264NvencCqp18),
            av1_qindex: String::new(),
            av1_main10_qindex: String::new(),
            nvidia_uuid: String::new(),
            nvidia_mirror: false,
        }
    }
}

impl WizApp {
    pub(super) fn avc_export_panel(&mut self, ui: &mut egui::Ui, source: &Asset) {
        let pictures: Vec<_> = source
            .probe
            .streams
            .iter()
            .filter(|item| {
                item.kind == StreamKind::Video
                    && matches!(
                        item.codec.as_str(),
                        "ffv1" | "h264" | "hevc" | "av1" | "vp9" | "mpeg4"
                    )
                    && !item.attached_picture()
            })
            .collect();
        if pictures.is_empty()
            || !source
                .probe
                .format
                .split(',')
                .any(|format| matches!(format, "matroska" | "mov"))
        {
            return;
        }
        let container = match std::path::Path::new(&self.output)
            .extension()
            .and_then(|value| value.to_str())
        {
            Some(ext) if ext.eq_ignore_ascii_case("mp4") => Some(Container::Mp4),
            Some(ext) if ext.eq_ignore_ascii_case("mkv") => Some(Container::Matroska),
            _ => None,
        };
        let idle = self.request_idle();
        let mut changed = false;
        let mut review = false;
        let mut selected_nvidia = None;
        ui.collapsing("Encode video", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (choice, label) in [
                        (ComputeChoice::Auto, "Automatic"),
                        (ComputeChoice::CpuOnly, "CPU only"),
                        (ComputeChoice::RequireNvidia, "Require NVIDIA"),
                    ] {
                        changed |= ui
                            .radio_value(&mut self.avc_export.compute, choice, label)
                            .changed();
                    }
                });
                let nvidia = self.avc_export.compute == ComputeChoice::RequireNvidia;
                if !nvidia {
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui
                            .radio_value(&mut self.avc_export.codec, VideoCodec::H264, "H.264")
                            .changed();
                        changed |= ui
                            .radio_value(&mut self.avc_export.codec, VideoCodec::Hevc, "HEVC")
                            .changed();
                        changed |= ui
                            .radio_value(&mut self.avc_export.codec, VideoCodec::Av1, "AV1")
                            .changed();
                        changed |= ui
                            .radio_value(&mut self.avc_export.codec, VideoCodec::Vp9, "VP9")
                            .changed();
                        changed |= ui
                            .radio_value(&mut self.avc_export.codec, VideoCodec::Mpeg4, "MPEG-4")
                            .changed();
                    });
                }
                let chosen = self.avc_export.picture.get_or_insert(pictures[0].index);
                egui::ComboBox::from_id_salt("avc-picture")
                    .selected_text(format!("Picture {chosen}"))
                    .show_ui(ui, |ui| {
                        for item in &pictures {
                            changed |= ui
                                .selectable_value(
                                    chosen,
                                    item.index,
                                    format!("Picture {}", item.index),
                                )
                                .changed();
                        }
                    });
                if nvidia {
                    use NvidiaProfileChoice::{Av1Main, Av1Main10, Fixed};
                    ui.horizontal_wrapped(|ui| {
                        for (profile, label) in [
                            (Fixed(NvencProfile::H264NvencCqp18), "H.264"),
                            (
                                Fixed(NvencProfile::H264NvencCqp18CudaTranspose),
                                "H.264 with CUDA clockwise rotation",
                            ),
                            (Fixed(NvencProfile::HevcMainNvencCqp18), "HEVC Main 8-bit"),
                            (Fixed(NvencProfile::HevcMain10NvencCqp18), "HEVC Main 10-bit"),
                            (Av1Main, "AV1 Main 8-bit"),
                            (Av1Main10, "AV1 Main 10-bit"),
                        ] {
                            changed |= ui
                                .radio_value(&mut self.avc_export.nvidia_profile, profile, label)
                                .changed();
                        }
                    });
                    let profile = match self.avc_export.nvidia_profile {
                        Fixed(profile) => {
                            ui.label("Matroska · CQP 18 · No audio");
                            Some(profile)
                        }
                        Av1Main | Av1Main10 => {
                            let main10 = self.avc_export.nvidia_profile == Av1Main10;
                            let input = if main10 {
                                &mut self.avc_export.av1_main10_qindex
                            } else {
                                &mut self.avc_export.av1_qindex
                            };
                            ui.label("Matroska · No audio");
                            ui.horizontal_wrapped(|ui| {
                                let label = ui.label("AV1 qindex (0–255)");
                                let field = ui.add(
                                    egui::TextEdit::singleline(input).desired_width(64.0),
                                );
                                changed |= field.labelled_by(label.id).changed();
                            });
                            let qindex = input.parse::<u8>().ok();
                            if qindex.is_none() && !input.is_empty() {
                                ui.small("Enter a whole number from 0 through 255.");
                            }
                            qindex.map(|qindex| {
                                if main10 {
                                    NvencProfile::Av1Main10NvencCqp { qindex }
                                } else {
                                    NvencProfile::Av1MainNvencCqp { qindex }
                                }
                            })
                        }
                    };
                    ui.horizontal_wrapped(|ui| {
                        let label = ui.label("NVIDIA GPU UUID");
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut self.avc_export.nvidia_uuid)
                                .char_limit(40),
                        );
                        changed |= field.labelled_by(label.id).changed();
                    });
                    if profile != Some(NvencProfile::H264NvencCqp18CudaTranspose) {
                        changed |= ui
                            .checkbox(&mut self.avc_export.nvidia_mirror, "Mirror horizontally")
                            .changed();
                    }
                    selected_nvidia = NvidiaDeviceId::parse(&self.avc_export.nvidia_uuid).ok().zip(profile);
                    ui.small(match self.avc_export.nvidia_profile {
                        Fixed(NvencProfile::H264NvencCqp18CudaTranspose) =>
                            "Requires Windows x64 with NVIDIA compute capability 8.9. Select a 192×128 progressive H.264 High Matroska source at 24 fps and a new .mkv destination.",
                        Fixed(NvencProfile::HevcMain10NvencCqp18) =>
                            "Select an SDR HEVC Main 10 Matroska source and a new .mkv destination.",
                        Fixed(_) => "Select an SDR H.264 source and a new .mkv destination.",
                        Av1Main => "Select an SDR AV1 Main 8-bit Matroska source and a new .mkv destination.",
                        Av1Main10 =>
                            "Select a native 10-bit SDR AV1 Main Matroska source and a new .mkv destination.",
                    });
                    review = ui
                        .add_enabled(
                            selected_nvidia.is_some()
                                && container == Some(Container::Matroska)
                                && pictures.iter().any(|picture| {
                                    picture.index == *chosen
                                        && profile.is_some_and(|profile| picture.codec == profile.source_codec())
                                }),
                            egui::Button::new("Review video export"),
                        )
                        .clicked();
                    return;
                }
                let quantized = self.avc_export.codec == VideoCodec::Mpeg4;
                let quality_label = if quantized {
                    "Quantizer"
                } else {
                    "Quality CRF"
                };
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("avc-rate-mode")
                        .selected_text(match self.avc_export.rate_mode {
                            None => quality_label,
                            Some(RateMode::QualityVbr) => "Variable bitrate",
                            Some(RateMode::StrictSize) => "Bitrate with peak cap",
                        })
                        .show_ui(ui, |ui| {
                            changed |= ui
                                .selectable_value(
                                    &mut self.avc_export.rate_mode,
                                    None,
                                    quality_label,
                                )
                                .changed();
                            changed |= ui
                                .selectable_value(
                                    &mut self.avc_export.rate_mode,
                                    Some(RateMode::QualityVbr),
                                    "Variable bitrate",
                                )
                                .changed();
                            changed |= ui
                                .selectable_value(
                                    &mut self.avc_export.rate_mode,
                                    Some(RateMode::StrictSize),
                                    "Bitrate with peak cap",
                                )
                                .changed();
                        });
                    if self.avc_export.rate_mode.is_some() {
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut self.avc_export.average_kbps)
                                    .range(64..=100000)
                                    .suffix(" kbps"),
                            )
                            .changed();
                    } else if quantized {
                        changed |= ui
                            .add(egui::DragValue::new(&mut self.avc_export.quantizer).range(1..=31))
                            .changed();
                    } else {
                        changed |= ui
                            .add(egui::DragValue::new(&mut self.avc_export.crf).range(1..=51))
                            .changed();
                    }
                    egui::ComboBox::from_id_salt("avc-preset")
                        .selected_text(format!("{:?}", self.avc_export.preset))
                        .show_ui(ui, |ui| {
                            for preset in [Preset::Fast, Preset::Balanced, Preset::Slow] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.avc_export.preset,
                                        preset,
                                        format!("{preset:?}"),
                                    )
                                    .changed();
                            }
                        });
                });
                egui::ComboBox::from_id_salt("avc-audio")
                    .selected_text(self.avc_export.audio.map_or_else(
                        || "No audio".to_owned(),
                        |index| format!("Encode audio {index} as AAC"),
                    ))
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut self.avc_export.audio, None, "No audio")
                            .changed();
                        for item in source.probe.streams.iter().filter(|item| {
                            item.kind == StreamKind::Audio
                                && matches!(item.codec.as_str(), "pcm_s16le" | "aac")
                        }) {
                            changed |= ui
                                .selectable_value(
                                    &mut self.avc_export.audio,
                                    Some(item.index),
                                    format!("Audio {}", item.index),
                                )
                                .changed();
                        }
                    });
                if self.avc_export.audio.is_some() {
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.avc_export.bitrate)
                                .range(48..=320)
                                .suffix(" kbps AAC"),
                        )
                        .changed();
                }
                let mut transform = self.avc_export.picture_transform.is_some();
                if ui
                    .checkbox(&mut transform, "Transform the picture")
                    .changed()
                {
                    self.avc_export.picture_transform = transform.then(PictureTransform::default);
                    changed = true;
                }
                if let Some(picture) = &mut self.avc_export.picture_transform {
                    let details = source.probe.stream_details.get(chosen);
                    let original = |key, maximum| {
                        details
                            .and_then(|value| value[key].as_u64())
                            .map_or(2, |size| ((size.min(maximum) as u32) & !1).max(2))
                    };
                    changed |= picture_controls(
                        ui,
                        picture,
                        (original("width", 4096), original("height", 2160)),
                        &mut self.avc_export.color_errors,
                    );
                } else {
                    self.avc_export.color_errors = Default::default();
                }
                ui.small("Use a new .mp4 or .mkv destination.");
                review = ui
                    .add_enabled(
                        container.is_some(),
                        egui::Button::new("Review video export"),
                    )
                    .clicked();
            });
        });
        if changed || review {
            self.changed();
        }
        if review {
            self.review_video_encode(
                source,
                container.expect("Reviewed destination extension"),
                selected_nvidia,
                ui.ctx(),
            );
        }
    }

    fn review_video_encode(
        &mut self,
        source: &Asset,
        container: Container,
        selected_nvidia: Option<(NvidiaDeviceId, NvencProfile)>,
        ctx: &egui::Context,
    ) {
        if selected_nvidia.is_none()
            && let Some(error) = self.avc_export.color_errors.iter().flatten().next()
        {
            self.error = Some(error.clone());
            return;
        }
        let quality = self.avc_export.rate_mode.is_none();
        let quantized = self.avc_export.codec == VideoCodec::Mpeg4;
        let mut settings = Encode {
            video_stream: self.avc_export.picture.expect("Registered picture stream"),
            container,
            codec: self.avc_export.codec,
            crf: (quality && !quantized).then_some(self.avc_export.crf),
            quantizer: (quality && quantized).then_some(self.avc_export.quantizer),
            bitrate: self.avc_export.rate_mode.map(|mode| Bitrate {
                average_kbps: self.avc_export.average_kbps,
                mode,
            }),
            preset: self.avc_export.preset,
            audio: self
                .avc_export
                .audio
                .map_or(Audio::Drop {}, |stream_index| Audio::Aac {
                    stream_index,
                    bitrate_kbps: self.avc_export.bitrate,
                }),
            picture: self.avc_export.picture_transform,
            compute: match self.avc_export.compute {
                ComputeChoice::Auto => None,
                ComputeChoice::CpuOnly => Some(ComputePolicy::CpuOnly {}),
                ComputeChoice::RequireNvidia => None,
            },
        };
        if let Some((device, profile)) = selected_nvidia {
            let picture = if profile == NvencProfile::H264NvencCqp18CudaTranspose {
                Some(PictureTransform {
                    rotation: Rotation::Clockwise,
                    ..PictureTransform::default()
                })
            } else {
                self.avc_export.nvidia_mirror.then_some(PictureTransform {
                    flip_horizontal: true,
                    ..PictureTransform::default()
                })
            };
            settings = Encode {
                codec: profile.codec(),
                crf: None,
                quantizer: None,
                bitrate: None,
                preset: Preset::Balanced,
                audio: Audio::Drop {},
                picture,
                compute: Some(ComputePolicy::GpuRequired {
                    device,
                    stages: GpuStages::for_profile(profile),
                    profile,
                }),
                ..settings
            };
        }
        let request = EncodeInput {
            asset_id: source.id.clone(),
            output: self.output.clone(),
            settings,
        };
        self.query(
            "media.encode",
            serde_json::json!(request),
            Action::Plan(self.generation),
            ctx,
        );
    }
}

fn picture_controls(
    ui: &mut egui::Ui,
    picture: &mut PictureTransform,
    original: (u32, u32),
    color_errors: &mut [Option<String>; 4],
) -> bool {
    let mut changed = false;
    let mut crop = picture.crop.is_some();
    if ui.checkbox(&mut crop, "Crop").changed() {
        picture.crop = crop.then_some(Crop {
            width: original.0,
            height: original.1,
            x: 0,
            y: 0,
        });
        changed = true;
    }
    if let Some(crop) = &mut picture.crop {
        ui.horizontal_wrapped(|ui| {
            changed |= dimension(ui, "X", &mut crop.x, 0..=4094);
            changed |= dimension(ui, "Y", &mut crop.y, 0..=2158);
            changed |= dimension(ui, "Width", &mut crop.width, 2..=4096);
            changed |= dimension(ui, "Height", &mut crop.height, 2..=2160);
        });
    }
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("avc-rotation")
            .selected_text(match picture.rotation {
                Rotation::None => "No rotation",
                Rotation::Clockwise => "90° clockwise",
                Rotation::HalfTurn => "180°",
                Rotation::Counterclockwise => "90° counterclockwise",
            })
            .show_ui(ui, |ui| {
                for (rotation, label) in [
                    (Rotation::None, "No rotation"),
                    (Rotation::Clockwise, "90° clockwise"),
                    (Rotation::HalfTurn, "180°"),
                    (Rotation::Counterclockwise, "90° counterclockwise"),
                ] {
                    changed |= ui
                        .selectable_value(&mut picture.rotation, rotation, label)
                        .changed();
                }
            });
        changed |= ui
            .checkbox(&mut picture.flip_horizontal, "Flip horizontally")
            .changed();
        changed |= ui
            .checkbox(&mut picture.flip_vertical, "Flip vertically")
            .changed();
    });
    let mut resize = picture.resize.is_some();
    if ui.checkbox(&mut resize, "Resize").changed() {
        picture.resize = resize.then_some(Resize {
            width: 1280,
            height: 720,
            aspect: ResizeAspect::PreserveDisplay,
        });
        changed = true;
    }
    if let Some(resize) = &mut picture.resize {
        ui.horizontal_wrapped(|ui| {
            changed |= resize_dimension(ui, "Width", &mut resize.width, 4096);
            changed |= resize_dimension(ui, "Height", &mut resize.height, 2160);
            changed |= ui
                .radio_value(
                    &mut resize.aspect,
                    ResizeAspect::PreserveDisplay,
                    "Preserve display aspect",
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut resize.aspect,
                    ResizeAspect::SquarePixels,
                    "Square pixels",
                )
                .changed();
            changed |= ui
                .radio_value(&mut resize.aspect, ResizeAspect::Fit, "Fit with padding")
                .changed();
        });
    }
    let mut look = picture.look.is_some();
    if ui.checkbox(&mut look, "Adjust color and detail").changed() {
        picture.look = look.then(PictureLook::default);
        changed = true;
    }
    if let Some(look) = &mut picture.look {
        changed |= look_controls(ui, look, color_errors);
    } else {
        *color_errors = Default::default();
    }
    changed
}

fn look_controls(
    ui: &mut egui::Ui,
    look: &mut PictureLook,
    errors: &mut [Option<String>; 4],
) -> bool {
    use PictureAdjustment::{Brightness, Contrast, Gamma, Saturation};
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        changed |= ui.checkbox(&mut look.grayscale, "Grayscale").changed();
        changed |= adjustment::control(
            ui,
            Brightness,
            &mut look.brightness,
            &mut errors[Brightness as usize],
        );
        changed |= adjustment::control(
            ui,
            Contrast,
            &mut look.contrast,
            &mut errors[Contrast as usize],
        );
        ui.add_enabled_ui(!look.grayscale, |ui| {
            changed |= adjustment::control(
                ui,
                Saturation,
                &mut look.saturation,
                &mut errors[Saturation as usize],
            );
        });
        if look.grayscale {
            errors[Saturation as usize] = None;
        }
        changed |= adjustment::control(ui, Gamma, &mut look.gamma, &mut errors[Gamma as usize]);
    });
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("avc-denoise")
            .selected_text(look.denoise.map_or_else(
                || "Denoise off".into(),
                |level| format!("Denoise {level:?}"),
            ))
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut look.denoise, None, "Denoise off")
                    .changed();
                for strength in [Strength::Light, Strength::Medium, Strength::Heavy] {
                    changed |= ui
                        .selectable_value(
                            &mut look.denoise,
                            Some(strength),
                            format!("{strength:?}"),
                        )
                        .changed();
                }
            });
        egui::ComboBox::from_id_salt("avc-detail")
            .selected_text(match look.detail {
                None => "Detail unchanged".into(),
                Some(Detail::Sharpen { strength }) => format!("Sharpen {strength:?}"),
                Some(Detail::Blur { strength }) => format!("Blur {strength:?}"),
            })
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut look.detail, None, "Detail unchanged")
                    .changed();
                for strength in [Strength::Light, Strength::Medium, Strength::Heavy] {
                    changed |= ui
                        .selectable_value(
                            &mut look.detail,
                            Some(Detail::Sharpen { strength }),
                            format!("Sharpen {strength:?}"),
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut look.detail,
                            Some(Detail::Blur { strength }),
                            format!("Blur {strength:?}"),
                        )
                        .changed();
                }
            });
    });
    changed
}

fn resize_dimension(ui: &mut egui::Ui, label: &str, value: &mut u32, maximum: u32) -> bool {
    let label = ui.label(label);
    let control = egui::DragValue::from_get_set(|number| {
        if let Some(number) = number.filter(|number| number.is_finite()) {
            let units = (number / 2.0).round().clamp(1.0, f64::from(maximum / 2));
            *value = 2 * units as u32;
        }
        f64::from(*value)
    })
    .range(2..=maximum)
    .speed(2.0)
    .max_decimals(0)
    .custom_parser(|text| {
        let pixels = text.trim().parse::<u32>().ok()?;
        pixels.is_multiple_of(2).then_some(f64::from(pixels))
    });
    ui.add(control).labelled_by(label.id).changed()
}

fn dimension(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
) -> bool {
    ui.label(label);
    ui.add(egui::DragValue::new(value).range(range).speed(2.0))
        .changed()
}

#[cfg(test)]
pub(super) fn exercise_exact_color_review(
    app: &mut WizApp,
    port: &crate::root_test_cases::Port,
    ctx: &egui::Context,
    source: &Asset,
) {
    use PictureAdjustment::{Brightness, Contrast, Gamma, Saturation};
    use nw_domain::time::Rational;
    use serde_json::json;

    let parse = adjustment::parse;
    assert_eq!(
        parse("0.0625", Brightness).unwrap(),
        parse("1/16", Brightness).unwrap()
    );
    assert_eq!(
        parse("6.25e-2", Brightness).unwrap(),
        parse("1/16", Brightness).unwrap()
    );
    assert_eq!(
        parse(" −1/16 ", Brightness).unwrap(),
        Some(Rational::new(-1, 16).unwrap())
    );
    for (text, field) in [
        ("1/0", Brightness),
        ("4/1", Contrast),
        ("-1/3", Saturation),
        ("1/100", Gamma),
    ] {
        assert!(parse(text, field).is_err());
    }
    assert_eq!(parse("", Gamma).unwrap(), None);
    assert_eq!(parse("0", Brightness).unwrap(), Some(Rational::ZERO));
    let threshold = "9223372036854775807/9223372036854775806";
    assert!(parse(threshold, Brightness).is_err());

    app.select_asset(source, ctx);
    let original_output = std::mem::replace(&mut app.output, "/controller-unit/exact.mkv".into());
    let original_controls = std::mem::take(&mut app.avc_export);
    app.avc_export.picture = Some(2);
    app.avc_export.picture_transform = Some(PictureTransform {
        look: Some(PictureLook {
            brightness: parse("1/16", Brightness).unwrap(),
            contrast: parse("9/8", Contrast).unwrap(),
            saturation: parse("1/3", Saturation).unwrap(),
            gamma: parse("11/7", Gamma).unwrap(),
            ..PictureLook::default()
        }),
        ..PictureTransform::default()
    });
    app.avc_export.color_errors[Brightness as usize] = parse("1/0", Brightness).err();
    app.review_video_encode(source, Container::Matroska, None, ctx);
    assert!(app.request_idle());
    assert!(
        app.error
            .as_deref()
            .is_some_and(|error| error.contains("Brightness"))
    );
    app.avc_export.color_errors[Brightness as usize] = None;
    app.review_video_encode(source, Container::Matroska, None, ctx);
    let request = port.complete(json!({}));
    assert_eq!(request.command.id, "media.encode");
    let look = &request.params["settings"]["picture"]["look"];
    assert_eq!(look["brightness"], json!({"num": "1", "den": "16"}));
    assert_eq!(look["contrast"], json!({"num": "9", "den": "8"}));
    assert_eq!(look["saturation"], json!({"num": "1", "den": "3"}));
    assert_eq!(look["gamma"], json!({"num": "11", "den": "7"}));
    let input: EncodeInput = serde_json::from_value(request.params).unwrap();
    input.settings.validate().unwrap();
    app.receive(ctx);
    app.avc_export.picture = Some(0);
    app.avc_export.nvidia_mirror = true;
    let device = NvidiaDeviceId::parse("GPU-8932f937-d72c-4106-c12f-20bd9faed9f6").unwrap();
    app.review_video_encode(
        source,
        Container::Matroska,
        Some((device, NvencProfile::H264NvencCqp18CudaTranspose)),
        ctx,
    );
    let request = port.complete(json!({}));
    assert_eq!(request.command.id, "media.encode");
    let wire = &request.params["settings"];
    assert_eq!(wire["compute"]["stages"], json!(["filter", "encode"]));
    assert_eq!(
        wire["compute"]["profile"],
        "h264_nvenc_cqp18_cuda_transpose"
    );
    assert_eq!(wire["picture"]["rotation"], "clockwise");
    assert_eq!(wire["picture"]["flip_horizontal"], false);
    serde_json::from_value::<EncodeInput>(request.params)
        .unwrap()
        .settings
        .validate()
        .unwrap();
    app.receive(ctx);
    app.error = None;
    app.output = original_output;
    app.avc_export = original_controls;
}
