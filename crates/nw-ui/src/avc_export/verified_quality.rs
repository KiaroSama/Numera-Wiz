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

pub(super) fn device_field(ui: &mut egui::Ui, device: &mut String) -> bool {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("NVIDIA GPU UUID");
        ui.add(egui::TextEdit::singleline(device).char_limit(40))
            .labelled_by(label.id)
            .changed()
    })
    .inner
}

pub(super) fn settings(
    video_stream: u32,
    container: Container,
    device: Option<NvidiaDeviceId>,
) -> Encode {
    let objective = VerifiedQualityObjective::H264SdrMirrorV1;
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
        compute: Some(match device {
            Some(device) => ComputePolicy::GpuVerified { objective, device },
            None => ComputePolicy::CpuVerified { objective },
        }),
    }
}
