//! Load the FFM-Wiz recipe and exercise the owner capability cache and chapter sources.
use super::*;

const FFM_WIZ_CONFIG: &str = "input_path=source.mkv\noutput_path=converted.mkv\noutput_format=n\nvideo_codec=H265\nuse_gpu=y\ncrop=n\ncrop_top=0\ncrop_left=0\ncrop_right=0\ncrop_bottom=0\nvideo_bitrate_kbps=n\nvideo_bitrate_mode=quality_vbr\nresolution=n\nfps=n\nvideo_look=90cw,bright=-0.25,fadein=1.5\nvideo_quick=n\naudio_volume=n\nraw_ffmpeg_args=n\nraw_ffmpeg_valued_args=n\naudio_tracks=de\naudio_codec=aac\naudio_bitrate_kbps=n\naudio_sample_rate=n\nkeep_source_metadata=y\nsubtitle_tracks=none\nkeep_embedded_attachments=n\ndetect_duplicate_audio=y\nloudnorm=off\nloudnorm_target_i=-16\nnvenc_multipass=disabled\ncpu_two_pass=n\ncolor_range=source\nvideo_speed=n\nreverse_video=n\naudio_speed=n\nreverse_audio=n\nlogging_enabled=y\nlog_retention_days=0\nlog_level=debug\ngui_engine=classic\n";

pub(super) struct Configuration {
    pub(super) directory: PathBuf,
    pub(super) request: Value,
    pub(super) imported: Value,
}

pub(super) async fn import_configuration(cli: &Cli, media: &fixture::Media) -> Configuration {
    let config_directory = media.directory.path().canonicalize().unwrap();
    let config_file = config_directory.join("ffmwiz.env");
    let config_output = config_directory.join("imported-config.json");
    std::fs::write(&config_file, FFM_WIZ_CONFIG).unwrap();
    let (imported, exit) = cli
        .human(&[
            "config",
            "import-ffmwiz",
            "--input",
            config_file.to_str().unwrap(),
            "--out",
            config_output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{imported}");
    let imported = imported["result"].clone();
    assert_eq!(imported["input_valid"], true);
    assert_eq!(imported["job"]["settings"].as_object().unwrap().len(), 40);
    assert_eq!(
        imported["job"]["settings"]["video_look"]["value"]["value"][1]["amount"],
        json!({"num":"-1","den":"4"})
    );
    assert_eq!(
        imported["job"]["settings"]["audio_tracks"]["value"]["selection"],
        json!({"kind":"analyze","duplicates":true,"silence":true})
    );
    let diagnostics = imported["diagnostics"].as_array().unwrap();
    for (field, code) in [
        (
            "audio_tracks",
            "requested_removal_of_duplicate_and_sparse_audio",
        ),
        (
            "keep_source_metadata",
            "requested_preservation_of_tags_chapters_and_dispositions",
        ),
    ] {
        let line = imported["job"]["settings"][field]["line"].as_u64().unwrap();
        assert!(
            diagnostics.iter().any(|entry| {
                entry == &json!({"line":line,"field":field,"severity":"warning","code":code})
            }),
            "{diagnostics:?}"
        );
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&config_output).unwrap()).unwrap(),
        imported
    );
    let config_import = json!({"source":FFM_WIZ_CONFIG,"base_directory":config_directory,"compatibility_profile":"ffmwiz_v1"});
    Configuration {
        directory: config_directory,
        request: config_import,
        imported,
    }
}

pub(super) struct InitialEvidence {
    pub(super) chapter_asset: String,
    pub(super) chapter_export: Value,
    pub(super) wave_asset: String,
    pub(super) capabilities: Value,
    pub(super) ale: Value,
    pub(super) expected_ale: &'static str,
}

pub(super) async fn inspect_capabilities(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    config_directory: &Path,
) -> InitialEvidence {
    let (chapter_asset, chapter_export) = chapter_roundtrip::verify(cli, media, scope).await;
    let (wave_asset, wave_cues) = chapter_roundtrip::verify_wave_cues(cli, media, scope).await;
    let silent = cli
        .query(
            "media.analyze.loudness",
            json!({"asset_id":wave_asset,"stream_index":0}),
        )
        .await;
    assert_eq!(silent["asset_id"], wave_asset);
    assert!(silent["integrated_centi_lufs"].is_null());
    assert!(silent["true_peak_centi_dbtp"].is_null());
    assert_eq!(silent["range_centi_lu"], 0);
    assert_eq!(silent["gate_centi_lufs"], -7000);
    let (before, exit) = cli.human(&["media", "capabilities", "inspect"]).await;
    assert_eq!(exit, 0, "{before}");
    assert!(before["result"]["advertised"].is_null());
    let (doctor, exit) = cli.human(&["doctor"]).await;
    assert_eq!(exit, 0, "{doctor}");
    assert_eq!(doctor["media_components"]["status"], "identified");
    assert_eq!(doctor["media_components"]["report"], before["result"]);
    assert_eq!(doctor["media_gpu_initialized"], false);
    let capability_boundary = capability_cache::LogBoundary::begin(cli).await;
    let (observed, exit) = cli
        .human(&["media", "capabilities", "refresh", "--force"])
        .await;
    assert_eq!(exit, 0, "{observed}");
    let capabilities = &observed["result"];
    assert_eq!(capabilities["cpu_round_trip"], "exercised");
    assert_eq!(capabilities["advertised"]["license"], "LGPL-2.1-or-later");
    assert_eq!(capabilities["hardware"], "unknown");
    assert!(capabilities["nvenc"].is_null());
    assert!(
        capabilities["advertised"]["encoders"]
            .as_array()
            .unwrap()
            .contains(&json!("ffv1"))
    );
    assert!(
        capabilities["advertised"]["pixel_formats"]
            .as_array()
            .unwrap()
            .contains(&json!("yuv420p"))
    );
    assert!(
        capabilities["advertised"]["sample_formats"]
            .as_array()
            .unwrap()
            .contains(&json!("s16"))
    );
    let fingerprint = capabilities["fingerprint"].as_str().unwrap();
    let cpu_capability = capability_boundary
        .review_cpu_plan(cli, &chapter_asset, config_directory, capabilities)
        .await;
    let devices = cli
        .query(
            "capabilities.refresh",
            json!({"devices":true,"components":false}),
        )
        .await;
    assert_eq!(devices["fingerprint"], fingerprint);
    assert_eq!(devices["cpu_round_trip"], "exercised");
    assert_eq!(devices["hardware"], "unavailable");
    assert_eq!(
        devices["nvenc"],
        json!({"h264_nvenc":"unavailable","hevc_nvenc":"unavailable"})
    );
    let mut owner_bridge = cli.command();
    owner_bridge.args(["bridge", "--native-owner"]);
    let owner_bridge = ().serve(TokioChildProcess::new(owner_bridge).unwrap()).await.unwrap();
    assert_eq!(
        call!(
            owner_bridge,
            "capabilities.refresh",
            json!({"devices":true,"components":false}),
            json!({})
        ),
        devices
    );
    assert_eq!(
        call!(
            owner_bridge,
            "chapters.export",
            json!({"asset_id":chapter_asset}),
            json!({})
        ),
        chapter_export
    );
    assert_eq!(
        call!(
            owner_bridge,
            "chapters.wave_cues",
            json!({"id":wave_asset}),
            json!({})
        ),
        wave_cues
    );
    let ale_path = media.directory.path().join("selected-assets.ale");
    let (ale, exit) = cli
        .human(&[
            "interchange",
            "export-ale",
            "--asset",
            &wave_asset,
            "--out",
            ale_path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{ale}");
    let ale = &ale["result"];
    let expected = concat!(
        "Heading\r\nFIELD_DELIM\tTABS\r\nVIDEO_FORMAT\t1080\r\n",
        "AUDIO_FORMAT\t48kHz\r\nFPS\t24\r\n\r\nColumn\r\n",
        "Name\tTracks\tStart\tEnd\tTape\tScene\tTake\tComments\tSource File\r\n\r\nData\r\n",
        "rf64-cue.wav\tA1\t00:00:00:00\t00:00:01:00\t\t\t\t\trf64-cue.wav\r\n"
    );
    assert_eq!(ale["document"], expected);
    assert_eq!(std::fs::read_to_string(&ale_path).unwrap(), expected);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        std::fs::copy(
            &ale_path,
            std::path::PathBuf::from(evidence_dir).join("selected-assets.ale"),
        )
        .unwrap();
    }
    let duplicates = cli
        .raw(&Request::query(
            "interchange.ale.export",
            json!({"asset_ids":[wave_asset,wave_asset]}),
        ))
        .await;
    assert_eq!(duplicates["error"]["code"], "ALE_UNREPRESENTABLE");
    assert_eq!(
        call!(
            owner_bridge,
            "interchange.ale.export",
            json!({"asset_ids":[wave_asset]}),
            json!({})
        ),
        *ale
    );
    let metadata = json!({"asset_id":chapter_asset,"output":media.directory.path().join("sdk-metadata-review.mkv"),"patch":{
        "target":{"scope":"stream","index":2},"set":{"title":"Reviewed by MCP"}
    }});
    let cli_metadata = cli.query("metadata.patch", metadata.clone()).await;
    let sdk_metadata = call!(owner_bridge, "metadata.patch", metadata, json!({}));
    assert_eq!(cli_metadata["hash"], sdk_metadata["hash"]);
    assert_eq!(
        sdk_metadata["resolution"]["streams"][2]["tags"]["title"],
        "Reviewed by MCP"
    );
    owner_bridge.cancel().await.unwrap();
    let no_source = cli
        .raw(&Request::query(
            "capabilities.refresh",
            json!({"components":false}),
        ))
        .await;
    assert_eq!(no_source["error"]["code"], "VALIDATION_ERROR");
    let other = "0".repeat(64);
    let (unrelated, exit) = cli
        .human(&["media", "capabilities", "clear", "--fingerprint", &other])
        .await;
    assert_eq!(exit, 0, "{unrelated}");
    assert_eq!(unrelated["result"]["cleared"], false);
    let (retained, exit) = cli.human(&["media", "capabilities", "inspect"]).await;
    assert_eq!(exit, 0, "{retained}");
    assert_eq!(&retained["result"], capabilities);
    let (cleared, exit) = cli
        .human(&[
            "media",
            "capabilities",
            "clear",
            "--fingerprint",
            fingerprint,
        ])
        .await;
    assert_eq!(exit, 0, "{cleared}");
    assert_eq!(cleared["result"]["cleared"], true);
    let (empty, exit) = cli.human(&["media", "capabilities", "inspect"]).await;
    assert_eq!(exit, 0, "{empty}");
    assert_eq!(empty["result"], before["result"]);
    cpu_capability
        .retain(
            cli,
            capabilities,
            &devices,
            &unrelated["result"],
            &cleared["result"],
            &empty["result"],
        )
        .await;
    InitialEvidence {
        chapter_asset,
        chapter_export,
        wave_asset,
        capabilities: capabilities.clone(),
        ale: ale.clone(),
        expected_ale: expected,
    }
}
