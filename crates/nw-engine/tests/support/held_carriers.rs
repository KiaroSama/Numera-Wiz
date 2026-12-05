//! Held still images, seekable carriers, and original-family MOV and MP4.
use super::{fixture, rules};
use nw_domain::mux::*;
use nw_engine::Engine;
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(super) async fn check_registered_stills(
    engine: &Engine,
    media: &fixture::Media,
    token: &CancellationToken,
) {
    use nw_platform::files::SourceStamp;
    use std::fs::{read, write};

    let png = fixture::generate_still(media, "source-é-%03d.jpg", "png", "64x48").await;
    let jpeg = fixture::generate_still(media, "source-索引.png", "mjpeg", "64x48").await;
    for (path, format, codec, alpha) in [
        (&png, "png_pipe", "png", 127),
        (&jpeg, "jpeg_pipe", "mjpeg", 255),
    ] {
        let probe = engine.probe(path, token.clone()).await.unwrap();
        let asset = engine
            .register(path.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        let observed = serde_json::to_value(&asset.probe).unwrap();
        assert_eq!(observed, serde_json::to_value(probe).unwrap());
        assert_eq!(asset.probe.format, format);
        assert_eq!(asset.probe.container_duration, None);
        let [stream] = asset.probe.streams.as_slice() else {
            panic!("A still source must have one original picture stream");
        };
        assert_eq!(stream.index, 0);
        assert_eq!(stream.kind, StreamKind::Video);
        assert_eq!(stream.codec, codec);
        assert!(!stream.attached_picture());
        assert_eq!(observed["stream_details"]["0"]["width"], 64);
        assert_eq!(observed["stream_details"]["0"]["height"], 48);
        let source = SourceStamp::capture_resolved(path).unwrap();
        let rgba = engine
            .preview_registered_frame(&asset, source, 0, 0, token.clone())
            .await
            .unwrap();
        assert_eq!(rgba.len(), nw_domain::preview::RGBA_BYTES);
        assert_eq!(&rgba[..4], &[0, 0, 0, 255]);
        let center = 4 * (nw_domain::preview::WIDTH * 45 + 80);
        let pixel = &rgba[center..center + 4];
        assert!(pixel[0] > 245 && pixel[1] < 10 && pixel[2] < 10);
        assert_eq!(pixel[3], alpha);
        let source = SourceStamp::capture_resolved(path).unwrap();
        assert_eq!(
            engine
                .preview_registered_frame(&asset, source, 0, 1, token.clone())
                .await
                .unwrap_err()
                .code,
            "FRAME_UNAVAILABLE"
        );
    }

    let narrow = fixture::generate_still(media, "narrow.png", "png", "1x1000").await;
    let asset = engine
        .register(narrow.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    let pixels = engine
        .preview_registered_frame(
            &asset,
            SourceStamp::capture_resolved(&narrow).unwrap(),
            0,
            0,
            token.clone(),
        )
        .await
        .unwrap();
    let (pixels, remainder) = pixels.as_chunks::<4>();
    assert!(remainder.is_empty());
    assert_eq!(
        pixels.iter().filter(|pixel| pixel[0] > 245).count(),
        nw_domain::preview::HEIGHT
    );

    let png = read(png).unwrap();
    let jpeg = read(jpeg).unwrap();
    let mut apng = png[..33].to_vec();
    apng.extend(b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0\xf3\x8d\x93\x70");
    apng.extend(&png[33..]);
    let mut bad_png = png.clone();
    bad_png[29] ^= 0xff;
    for (name, bytes, code) in [
        ("animated.png", apng, "INPUT_ROUTE_REQUIRED"),
        ("concatenated.jpg", jpeg.repeat(2), "INVALID_PROBE"),
        (
            "truncated.jpg",
            jpeg[..jpeg.len() - 2].to_vec(),
            "INVALID_PROBE",
        ),
        (
            "trailing.jpg",
            [jpeg.as_slice(), b"extra\xff\xd9"].concat(),
            "INVALID_PROBE",
        ),
        ("bad-crc.png", bad_png, "INVALID_PROBE"),
        (
            "trailing.png",
            [png.as_slice(), b"extra"].concat(),
            "INVALID_PROBE",
        ),
        (
            "manifest.jpg",
            b"ffconcat version 1.0\nfile 'ungranted.jpg'".to_vec(),
            "INPUT_ROUTE_REQUIRED",
        ),
    ] {
        let path = media.directory.path().join(name);
        write(&path, bytes).unwrap();
        assert_eq!(
            engine
                .register(path, "fixture-owner".into(), token.clone())
                .await
                .unwrap_err()
                .code,
            code,
            "{name}"
        );
    }
}

pub(super) async fn check_seek_and_original_family(
    engine: &Engine,
    media: &fixture::Media,
    ffmpeg: &Path,
    token: &CancellationToken,
) {
    let source = &media.source;
    let directory = &media.directory;
    let seek_source = directory.path().join("seek-index-é-索引.mp4");
    nw_platform::process::run(
        ffmpeg,
        &[
            "-hide_banner".into(),
            "-nostdin".into(),
            "-v".into(),
            "error".into(),
            "-i".into(),
            source.to_str().unwrap().into(),
            "-map".into(),
            "0:v:0".into(),
            "-c:v".into(),
            "mpeg4".into(),
            "-f".into(),
            "mp4".into(),
            seek_source.to_str().unwrap().into(),
        ],
        std::time::Duration::from_secs(30),
        4096,
        token.clone(),
    )
    .await
    .unwrap();
    let seek_bytes = std::fs::read(&seek_source).unwrap();
    let mdat = seek_bytes
        .windows(4)
        .position(|bytes| bytes == b"mdat")
        .unwrap();
    let moov = seek_bytes
        .windows(4)
        .position(|bytes| bytes == b"moov")
        .unwrap();
    assert!(
        mdat < moov,
        "The fixture must require a backward seek after its tail index"
    );
    let seek_asset = engine
        .register(seek_source.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    assert_eq!(
        seek_asset.identity.path,
        std::fs::canonicalize(&seek_source)
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(seek_asset.probe.streams.len(), 1);
    assert_eq!(seek_asset.probe.streams[0].codec, "mpeg4");
    let seek_remux = directory.path().join("seek-index-remux.mkv");
    let mut seek_intent = rules();
    seek_intent.audio_selection.no_match = NoMatch::AllowEmpty;
    seek_intent.preservation.global_tags = false;
    let seek_plan = engine
        .clean_plan(seek_asset, &seek_remux, &seek_intent, "fixture-owner")
        .unwrap();
    assert_eq!(seek_plan.resolution.action, CleanAction::Remux);
    engine.execute(&seek_plan, token.clone()).await.unwrap();
    let observed = fixture::probe(&media.bin, &seek_remux).await;
    assert_eq!(observed["streams"][0]["codec_name"], "mpeg4");
    for extension in ["mov", "mp4"] {
        let original = directory
            .path()
            .join(format!("original-two-video.{extension}"));
        nw_platform::process::run(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-nostdin".into(),
                "-v".into(),
                "error".into(),
                "-i".into(),
                source.to_str().unwrap().into(),
                "-map".into(),
                "0:v:0".into(),
                "-map".into(),
                "0:v:0".into(),
                "-c:v".into(),
                "mpeg4".into(),
                "-map_metadata".into(),
                "-1".into(),
                "-map_metadata:s".into(),
                "-1".into(),
                "-f".into(),
                extension.into(),
                original.to_str().unwrap().into(),
            ],
            std::time::Duration::from_secs(30),
            4096,
            token.clone(),
        )
        .await
        .unwrap();
        let original_asset = engine
            .register(original.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        assert_eq!(original_asset.probe.streams.len(), 2);
        let mut unchanged = rules();
        unchanged.audio_selection.selector = Selector::None;
        unchanged.subtitle_selection.selector = Selector::None;
        let same_container = directory.path().join(format!(
            "original-case-copy.{}",
            extension.to_ascii_uppercase()
        ));
        let copy_plan = engine
            .clean_plan(
                original_asset.clone(),
                &same_container,
                &unchanged,
                "fixture-owner",
            )
            .unwrap();
        assert_eq!(copy_plan.resolution.action, CleanAction::CopyUnchanged);
        engine.execute(&copy_plan, token.clone()).await.unwrap();
        assert_eq!(
            std::fs::read(&original).unwrap(),
            std::fs::read(&same_container).unwrap()
        );
        let mut intent = rules();
        intent.audio_selection.selector = Selector::None;
        intent.subtitle_selection.selector = Selector::None;
        intent.preservation.additional_video = false;
        intent.stream_tag_patches = vec![StreamTagPatch {
            kind: StreamKind::Video,
            source_indices: vec![0],
            original_languages: vec![],
            language: TagPatch::Set {
                value: "eng".into(),
            },
            title: TagPatch::Set {
                value: "Reviewed original-container video".into(),
            },
        }];
        let output = directory
            .path()
            .join(format!("original-family-clean.{extension}"));
        let original_plan = engine
            .clean_plan(original_asset, &output, &intent, "fixture-owner")
            .unwrap();
        assert_eq!(original_plan.resolution.action, CleanAction::Remux);
        assert!(
            original_plan
                .argv_template
                .windows(2)
                .any(|args| args == ["-f", extension])
        );
        assert!(
            original_plan
                .verification_scope
                .contains("Original-family MOV/MP4")
        );
        let result = engine.execute(&original_plan, token.clone()).await.unwrap();
        assert!(result.1.contains("Full packet read"));
        let observed = fixture::probe(&media.bin, &output).await;
        assert_eq!(observed["streams"].as_array().unwrap().len(), 1);
        assert_eq!(observed["streams"][0]["codec_name"], "mpeg4");
        assert_eq!(observed["streams"][0]["tags"]["language"], "eng");
        assert_eq!(
            observed["streams"][0]["tags"]["name"],
            "Reviewed original-container video"
        );
        assert_eq!(
            observed["format"]["tags"]["major_brand"],
            original_plan.source.probe.global_tags["major_brand"]
        );
        let second_asset = engine
            .register(output.clone(), "fixture-owner".into(), token.clone())
            .await
            .unwrap();
        assert_eq!(
            second_asset.probe.streams[0].tags["title"],
            "Reviewed original-container video"
        );
        assert_eq!(
            second_asset.probe.stream_details[&0]["tags"]["name"],
            "Reviewed original-container video"
        );
        let mut second_intent = intent.clone();
        second_intent.stream_tag_patches[0].language = TagPatch::Set {
            value: "jpn".into(),
        };
        second_intent.stream_tag_patches[0].title = TagPatch::Keep;
        let second_output = directory
            .path()
            .join(format!("original-family-roundtrip.{extension}"));
        let second_plan = engine
            .clean_plan(
                second_asset,
                &second_output,
                &second_intent,
                "fixture-owner",
            )
            .unwrap();
        engine.execute(&second_plan, token.clone()).await.unwrap();
        let second_probe = fixture::probe(&media.bin, &second_output).await;
        assert_eq!(second_probe["streams"][0]["tags"]["language"], "jpn");
        assert_eq!(
            second_probe["streams"][0]["tags"]["name"],
            "Reviewed original-container video"
        );
        let mut unsupported = intent.clone();
        unsupported.preservation.stream_tags = false;
        assert_eq!(
            engine
                .clean_plan(
                    original_plan.source.clone(),
                    &directory
                        .path()
                        .join(format!("unqualified-strip.{extension}")),
                    &unsupported,
                    "fixture-owner"
                )
                .unwrap_err()
                .code,
            "INCOMPATIBLE_PRESERVATION",
        );
    }
    let disguised = directory.path().join("renamed-manifest.mp4");
    std::fs::write(
        &disguised,
        b"ffconcat version 1.0\nfile '/unauthorized/sibling.mkv'\n",
    )
    .unwrap();
    assert_eq!(
        engine
            .register(disguised, "fixture-owner".into(), token.clone())
            .await
            .unwrap_err()
            .code,
        "INPUT_ROUTE_REQUIRED"
    );
}
