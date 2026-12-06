use super::*;
use nw_domain::avc_export::VerifiedQualityObjective;

pub(super) fn review_button(ui: &mut egui::Ui, enabled: bool) -> bool {
    ui.small("Horizontal mirror · No audio · Six 192×128 H.264 High SDR pictures at 25 fps.");
    ui.small(
        "Select a progressive BT.709 Matroska clip without B-frames and a new .mkv destination.",
    );
    ui.add_enabled(enabled, egui::Button::new("Review video export"))
        .clicked()
}

pub(super) fn settings(video_stream: u32, container: Container) -> Encode {
    Encode {
        video_stream,
        container,
        codec: VideoCodec::H264,
        crf: None,
        quantizer: None,
        bitrate: None,
        preset: Preset::Balanced,
        audio: Audio::Drop {},
        picture: Some(PictureTransform {
            flip_horizontal: true,
            ..PictureTransform::default()
        }),
        compute: Some(ComputePolicy::CpuVerified {
            objective: VerifiedQualityObjective::H264SdrMirrorV1,
        }),
    }
}
