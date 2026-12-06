//! Real CPU fixture against the identified CI-built FFmpeg source profile.
use nw_domain::mux::*;
use nw_engine::Engine;
use tokio_util::sync::CancellationToken;
#[path = "support/affine_picture.rs"]
mod affine_picture;
#[path = "../../../test-support/media.rs"]
mod fixture;
#[path = "support/gif_export.rs"]
mod gif_export;
#[path = "support/held_carriers.rs"]
mod held_carriers;
#[path = "../../../test-support/hosted_fixture_receipt.rs"]
mod hosted_fixture_receipt;
#[path = "support/mixed_render.rs"]
mod mixed_render;
#[path = "support/native_preview.rs"]
mod native_preview;
#[path = "support/native_range_estimate.rs"]
mod native_range_estimate;
#[path = "support/normalized_pair.rs"]
mod normalized_pair;
#[path = "support/publication_custody.rs"]
mod publication_custody;
#[path = "support/remux_preservation.rs"]
mod remux_preservation;
#[path = "support/scene_analysis.rs"]
mod scene_analysis;
#[path = "support/signal_scopes.rs"]
mod signal_scopes;
use fixture::rules;

#[tokio::test]
#[ignore = "Requires CI-built FFmpeg fixture profile; executed by the hosted media job"]
async fn actual_copy_and_order_metadata_remux() {
    nw_platform::init_logging();
    let media = fixture::generate().await;
    let directory = &media.directory;
    let ffmpeg = media.bin.join("ffmpeg");
    let ffprobe = media.bin.join("ffprobe");
    let engine = Engine::new(ffmpeg.clone(), ffprobe.clone()).await.unwrap();
    let token = CancellationToken::new();
    held_carriers::check_registered_stills(&engine, &media, &token).await;
    let scenes = scene_analysis::exercise(&engine, directory.path(), &token).await;
    normalized_pair::check_normalized_pair(&engine, &media, &token).await;
    mixed_render::exercise(&engine, &media, &token).await;
    let edited_gif = gif_export::exercise(&engine, &media, &token).await;
    eprintln!("Edited two-range GIF: {edited_gif}");
    let edited_frame = mixed_render::anamorphic::exercise(&engine, &media, &token).await;
    eprintln!("Edited sequence frame: {edited_frame}");
    let matrix_crop =
        mixed_render::anamorphic::display_matrix::exercise(&engine, &media, &token).await;
    eprintln!("Display matrix and authored crop: {matrix_crop}");
    let monitor_workspace =
        nw_platform::security::private_directory(&directory.path().join("monitor-fixture"))
            .unwrap();
    let scopes = signal_scopes::exercise(&engine, &monitor_workspace, &token).await;
    let range = native_range_estimate::exercise(&engine, &media, &token).await;
    eprintln!("Original video range samples: {range}");
    hosted_fixture_receipt::emit(
        "media-engine",
        &ffmpeg,
        &ffprobe,
        serde_json::json!({"scene-scan": scenes, "signal-scopes": scopes}),
    );
    affine_picture::exercise(&engine, &monitor_workspace, &token).await;
    native_preview::exercise(&engine, &token).await;
    held_carriers::check_seek_and_original_family(&engine, &media, &ffmpeg, &token).await;
    let (plan, clean) =
        remux_preservation::check_copy_and_remux(&engine, &media, ffprobe.clone(), token).await;
    publication_custody::check_reviewed_sources_and_destinations(
        &engine, &media, ffmpeg, ffprobe, plan, clean,
    )
    .await;
}

#[tokio::test]
#[ignore = "Requires CI-built FFmpeg fixture profile; executed by the hosted media job"]
async fn actual_remux_progress_is_reported_without_announcing_verified_output() {
    use nw_domain::execution::RemuxProgress;
    use std::sync::{Arc, Mutex};
    let media = fixture::generate().await;
    let engine = Engine::new(media.bin.join("ffmpeg"), media.bin.join("ffprobe"))
        .await
        .unwrap();
    let token = CancellationToken::new();
    let asset = engine
        .register(
            media.source.clone(),
            "progress-fixture".into(),
            token.clone(),
        )
        .await
        .unwrap();
    let mut intent = rules();
    intent.audio_selection.selector = Selector::SourceIndices { values: vec![1] };
    let output = media.directory.path().join("measured-remux.mkv");
    let plan = engine
        .clean_plan(asset, &output, &intent, "progress-fixture")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::Remux);
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair[0] == "-progress" && pair[1] == "pipe:1")
    );
    let facts = Arc::new(Mutex::new(Vec::<RemuxProgress>::new()));
    let observed = facts.clone();
    let target = output.clone();
    let observer: nw_engine::Observer = Arc::new(move |event| {
        let facts = observed.clone();
        let target = target.clone();
        Box::pin(async move {
            if let nw_engine::ExecutionEvent::RemuxProgress(progress) = event {
                assert!(
                    !target.exists(),
                    "Process progress must precede verified publication"
                );
                progress.validate().unwrap();
                facts.lock().unwrap().push(progress);
            }
            Ok(())
        })
    });
    let (artifact, verification, _) = engine
        .execute_observed(&plan, token, "measured-remux", observer)
        .await
        .unwrap();
    let artifact = artifact.unwrap();
    assert!(verification.contains("packet"));
    {
        let facts = facts.lock().unwrap();
        let last = facts
            .last()
            .expect("The actual FFmpeg process must emit its report");
        assert!(last.process_progress_ended);
        assert_eq!(last.output_bytes.as_deref(), Some(artifact.bytes.as_str()));
    }
    let actual = fixture::probe(&media.bin, &output).await;
    assert_eq!(actual["streams"].as_array().unwrap().len(), 2);
    assert_eq!(actual["streams"][1]["tags"]["language"], "eng");
}
