use super::*;

pub(crate) fn exercise_exact_color_review(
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
    app.avc_export.compute = ComputeChoice::VerifiedCpu;
    app.avc_export.crf = 49;
    app.avc_export.color_errors[Brightness as usize] =
        Some("A separate manual adjustment is invalid".into());
    app.review_video_encode(source, Container::Matroska, None, ctx);
    let request = port.complete(json!({}));
    assert_eq!(request.command.id, "media.encode");
    let wire = &request.params["settings"];
    assert_eq!(
        wire["compute"],
        json!({"mode":"cpu_verified","objective":"h264_sdr_mirror_v1"})
    );
    assert_eq!(wire["picture"]["flip_horizontal"], true);
    assert_eq!(wire["audio"], json!({"kind":"drop"}));
    assert!(wire.get("crf").is_none());
    assert!(wire["picture"].get("look").is_none());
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
