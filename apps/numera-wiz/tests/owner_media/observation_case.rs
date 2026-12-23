//! Measure and independently verify CLI and official SDK media observations.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};

pub(super) fn assert_volume(result: &Value, asset: &Value) {
    assert_eq!(result["asset_id"], asset["id"]);
    assert_eq!(result["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(result["stream_index"], 1);
    assert_eq!(result["samples_per_channel"], "48000");
    assert_eq!(
        result["peak"],
        json!({"kind":"finite","micro_db":-18063656})
    );
    assert_eq!(result["rms"], json!({"kind":"finite","micro_db":-21073778}));
}

pub(super) fn assert_loudness(result: &Value, asset: &Value) {
    assert_eq!(result["asset_id"], asset["id"]);
    assert_eq!(result["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(result["stream_index"], 1);
    assert_eq!(result["integrated_centi_lufs"], -2175);
    assert_eq!(result["true_peak_centi_dbtp"], -1806);
    assert_eq!(result["range_centi_lu"], 0);
    assert_eq!(result["gate_centi_lufs"], -3175);
}

pub(super) fn frame_observation_input(asset: &Value) -> Value {
    json!({"asset_id":asset["id"],"stream_index":0,"kind":"frames","first":1,"limit":2})
}

pub(super) fn assert_frame_observations(report: &Value, asset: &Value) {
    assert_eq!(report["selection"], frame_observation_input(asset));
    assert_eq!(report["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(report["time_base"], json!({"num":"1","den":"1000"}));
    assert_eq!(report["observed"], "4");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["ordinal"], "1");
    assert_eq!(rows[0]["pts"], json!({"num":"1","den":"4"}));
    assert_eq!(rows[0]["detail"]["width"], 64);
    assert_eq!(rows[0]["detail"]["height"], 48);
    assert_eq!(rows[0]["detail"]["kind"], "frame");
    assert_eq!(rows[1]["pts"], json!({"num":"1","den":"2"}));
}

pub(super) fn still_observation_input(asset: &Value) -> Value {
    json!({
        "kind":"still",
        "target":{"kind":"registered_source","asset_id":asset["id"],"stream_index":0,"frame_index":2},
        "frame_selection":"decoded_index","source_policy":"original_required",
        "display_profile":"source_monitor_rgba8","fit":"contain",
        "encoding":{"format":"png"},"delivery":"inline",
    })
}

pub(super) fn audio_observation_input(asset: &Value) -> Value {
    json!({
        "kind":"audio","target":{"asset_id":asset["id"],"stream_index":1},
        "range":{"start":155,"end":4151},"sample_rate":48000,"channel_layout":"mono",
        "source_policy":"original_required","encoding":{"format":"wave_pcm16"},"delivery":"inline"
    })
}

pub(super) fn assert_mcp_audio(result: Value, asset: &Value, expected: &Value) {
    let response = &result["structuredContent"];
    assert_eq!(response["ok"], true, "{}", response["error"]);
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "audio");
    assert_eq!(content[0]["mimeType"], "audio/wav");
    assert!(content[0]["data"] == expected["audio_base64"]);
    let metadata = &response["result"];
    assert_eq!(metadata["target"]["asset_id"], asset["id"]);
    for field in [
        "sample_rate",
        "channel_layout",
        "range",
        "frames",
        "source_sha256",
        "graph_sha256",
        "encoded_sha256",
        "encoded_byte_count",
    ] {
        assert_eq!(metadata[field], expected["metadata"][field]);
    }
}

pub(super) fn assert_mcp_still(result: Value, asset: &Value, expected: &Value) {
    let response = &result["structuredContent"];
    assert_eq!(response["ok"], true, "{}", response["error"]);
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    assert!(content[0]["data"] == expected["png_base64"]);
    let mut metadata = response["result"].clone();
    assert_eq!(metadata["target"]["asset_id"], asset["id"]);
    metadata["target"]["asset_id"] = expected["metadata"]["target"]["asset_id"].clone();
    let mut expected = expected["metadata"].clone();
    let id = metadata
        .as_object_mut()
        .unwrap()
        .remove("observation_id")
        .unwrap();
    uuid::Uuid::parse_str(id.as_str().unwrap()).unwrap();
    expected.as_object_mut().unwrap().remove("observation_id");
    assert_eq!(metadata, expected);
    assert!(serde_json::to_vec(&result).unwrap().len() < 768 * 1024);
}

pub(super) fn reference_input(asset: &Value) -> Value {
    let selection = json!({"asset_id":asset["id"],"stream_index":0,"start_frame":0});
    json!({"reference":selection,"candidate":selection,"frame_count":4})
}

async fn reference_variant(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    name: &str,
    filter: &str,
) -> Value {
    let path = media.directory.path().join(format!("{name}.mkv"));
    let output = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&media.source)
        .args([
            "-map",
            "0:v:0",
            "-vf",
            filter,
            "-c:v",
            "ffv1",
            "-threads",
            "1",
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "filter",
        ])
        .arg(&path)
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response = cli
        .mutation(scope, name, "assets.register", json!({"path":path}))
        .await;
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

pub(super) fn assert_identical_video(result: &Value, asset: &Value) {
    assert_eq!(
        result["reference"]["source_sha256"],
        asset["identity"]["sha256"]
    );
    assert_eq!(
        result["candidate"]["source_sha256"],
        asset["identity"]["sha256"]
    );
    assert_eq!(result["width"], 64);
    assert_eq!(result["height"], 48);
    assert_eq!(result["sample_basis"], "decoded_rgb8");
    let frames = result["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 4);
    assert_eq!(frames[1]["offset"], json!({"num":"1","den":"4"}));
    for (index, row) in frames.iter().enumerate() {
        assert_eq!(row["reference_frame"], index as u64);
        assert_eq!(row["candidate_frame"], index as u64);
        assert_eq!(row["psnr"]["kind"], "identical");
        assert_eq!(row["ssim_millionths"], 1_000_000);
    }
}

pub(super) struct MediaObservation {
    pub(super) audio: Value,
    pub(super) source_preview: Value,
    pub(super) observed_still: Value,
    pub(super) still_sources: Vec<(PathBuf, Value, Value)>,
}

pub(super) async fn run(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    asset: &Value,
) -> MediaObservation {
    let (volume, exit) = cli
        .human(&[
            "media",
            "analyze-volume",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--stream",
            "1",
        ])
        .await;
    assert_eq!(exit, 0, "{}", volume["error"]);
    assert_volume(&volume["result"], asset);
    let (loudness, exit) = cli
        .human(&[
            "media",
            "analyze-loudness",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--stream",
            "1",
        ])
        .await;
    assert_eq!(exit, 0, "{loudness}");
    assert_loudness(&loudness["result"], asset);
    let asset_id = asset["id"].as_str().unwrap();
    let (audio, exit) = cli
        .human(&[
            "previews",
            "observe-audio",
            "--asset",
            asset_id,
            "--stream",
            "1",
            "--start-sample",
            "155",
            "--end-sample",
            "4151",
            "--sample-rate",
            "48000",
            "--channel-layout",
            "mono",
        ])
        .await;
    assert_eq!(exit, 0, "{}", audio["error"]);
    let audio = &audio["result"];
    assert_eq!(audio["metadata"]["frames"], 3996);
    assert_eq!(
        audio["metadata"]["source_sha256"],
        asset["identity"]["sha256"]
    );
    let wave = STANDARD
        .decode(audio["audio_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        audio["metadata"]["encoded_sha256"],
        nw_domain::projects::hash(&wave)
    );
    let decoded = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-i"])
        .arg(&media.source)
        .args(["-map", "0:1", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"])
        .output()
        .await
        .unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert_eq!(wave.len(), 44 + 3996 * 2);
    assert!(
        wave[44..] == decoded.stdout[155 * 2..4151 * 2],
        "WAVE changes original PCM samples"
    );
    let mut oversized = audio_observation_input(asset);
    oversized["range"]["end"] = json!(50000);
    let rejected_audio = cli
        .raw(&Request::query("previews.observe", oversized))
        .await;
    assert_eq!(rejected_audio["error"]["code"], "INLINE_BUDGET_EXCEEDED");
    let (packets, exit) = cli
        .human(&[
            "media",
            "analyze-stream",
            "--asset",
            asset_id,
            "--stream",
            "0",
            "--kind",
            "packets",
            "--first",
            "1",
            "--limit",
            "2",
        ])
        .await;
    assert_eq!(exit, 0, "{packets}");
    let packet_report = &packets["result"];
    assert_eq!(packet_report["observed"], "4");
    let rows = packet_report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let independent = tokio::process::Command::new(media.bin.join("ffprobe"))
        .args([
            "-v",
            "error",
            "-select_streams",
            "0",
            "-show_packets",
            "-show_data_hash",
            "sha256",
            "-of",
            "json",
        ])
        .arg(&media.source)
        .output()
        .await
        .unwrap();
    assert!(independent.status.success());
    let original: Value = serde_json::from_slice(&independent.stdout).unwrap();
    for (index, row) in rows.iter().enumerate() {
        let packet = &original["packets"][index + 1];
        assert_eq!(row["ordinal"], (index + 1).to_string());
        assert_eq!(row["detail"]["bytes"], packet["size"]);
        assert_eq!(
            row["detail"]["data_sha256"],
            packet["data_hash"]
                .as_str()
                .unwrap()
                .strip_prefix("SHA256:")
                .unwrap()
        );
    }
    let frames = cli
        .query("media.analyze.stream", frame_observation_input(asset))
        .await;
    assert_frame_observations(&frames, asset);
    let (quality, exit) = cli
        .human(&[
            "media",
            "compare-video",
            "--reference",
            asset_id,
            "--reference-stream",
            "0",
            "--candidate",
            asset_id,
            "--candidate-stream",
            "0",
            "--frames",
            "4",
        ])
        .await;
    assert_eq!(exit, 0, "{quality}");
    assert_identical_video(&quality["result"], asset);
    let cut_asset = reference_variant(
        cli,
        media,
        scope,
        "reference-cut",
        "trim=start_frame=1:end_frame=3,setpts=PTS-STARTPTS",
    )
    .await;
    let cut_alignment = cli
        .query(
            "media.analyze.reference",
            json!({
                "reference":{"asset_id":asset["id"],"stream_index":0,"start_frame":1},
                "candidate":{"asset_id":cut_asset["id"],"stream_index":0,"start_frame":0},
                "frame_count":2,
            }),
        )
        .await;
    assert_ne!(
        cut_alignment["reference"]["source_sha256"],
        cut_alignment["candidate"]["source_sha256"]
    );
    assert_eq!(cut_alignment["frames"][0]["reference_frame"], 1);
    assert_eq!(cut_alignment["frames"][0]["candidate_frame"], 0);
    assert_eq!(
        cut_alignment["frames"][1]["offset"],
        json!({"num":"1","den":"4"})
    );
    assert!(
        cut_alignment["frames"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| {
                row["psnr"]["kind"] == "identical" && row["ssim_millionths"] == 1_000_000
            })
    );
    let irregular = reference_variant(
        cli,
        media,
        scope,
        "reference-irregular",
        r"setpts=PTS+if(eq(N\,2)\,3\,0)",
    )
    .await;
    let mut unequal_grid = reference_input(asset);
    unequal_grid["candidate"]["asset_id"] = irregular["id"].clone();
    let (unequal_grid, _) = cli
        .raw_with_exit(&Request::query("media.analyze.reference", unequal_grid))
        .await;
    assert_eq!(
        unequal_grid["error"]["code"],
        "REFERENCE_ALIGNMENT_REQUIRED"
    );
    assert!(
        unequal_grid["error"]["message"]
            .as_str()
            .unwrap()
            .contains("relative presentation grid")
    );
    let mut shifted = reference_input(asset);
    shifted["candidate"]["start_frame"] = 1.into();
    shifted["frame_count"] = 2.into();
    let shifted = cli.query("media.analyze.reference", shifted).await;
    assert_eq!(shifted["frames"][0]["candidate_frame"], 1);
    assert_eq!(shifted["frames"][1]["candidate_frame"], 2);
    assert!(shifted["frames"].as_array().unwrap().iter().any(|row| {
        row["psnr"]["kind"] == "finite"
            && row["ssim_millionths"]
                .as_i64()
                .is_some_and(|score| score < 1_000_000)
    }));
    let mut partial_quality = reference_input(asset);
    partial_quality["candidate"]["start_frame"] = 1.into();
    let (partial_quality, _) = cli
        .raw_with_exit(&Request::query("media.analyze.reference", partial_quality))
        .await;
    assert_eq!(
        partial_quality["error"]["code"],
        "REFERENCE_ALIGNMENT_REQUIRED"
    );
    let (source_preview, exit) = cli
        .human(&[
            "media",
            "preview-frame",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--stream",
            "0",
            "--frame",
            "2",
        ])
        .await;
    assert_eq!(exit, 0, "{}", source_preview["error"]);
    let source_preview = &source_preview["result"];
    assert_eq!(source_preview["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(source_preview["width"], nw_domain::preview::WIDTH);
    assert_eq!(source_preview["height"], nw_domain::preview::HEIGHT);
    assert_eq!(source_preview["frame"], 2);
    assert_eq!(
        STANDARD
            .decode(source_preview["rgba_base64"].as_str().unwrap())
            .unwrap()
            .len(),
        nw_domain::preview::RGBA_BYTES
    );
    let (observed_still, exit) = cli
        .human(&[
            "previews",
            "observe",
            "--asset",
            asset["id"].as_str().unwrap(),
            "--stream",
            "0",
            "--frame",
            "2",
        ])
        .await;
    assert_eq!(exit, 0, "{}", observed_still["error"]);
    let observed_still = &observed_still["result"];
    let metadata = &observed_still["metadata"];
    assert_eq!(metadata["target"], still_observation_input(asset)["target"]);
    assert_eq!(metadata["actual_frame_index"], 2);
    assert_eq!(metadata["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(
        metadata["timing"]["time_base"],
        json!({"num":"1","den":"1000"})
    );
    assert_eq!(metadata["timing"]["pts"], json!({"num":"1","den":"2"}));
    assert_eq!(metadata["timing"]["duration"], json!({"num":"1","den":"4"}));
    assert_eq!(metadata["width"], nw_domain::preview::WIDTH);
    assert_eq!(metadata["height"], nw_domain::preview::HEIGHT);
    let observed_png = STANDARD
        .decode(observed_still["png_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(metadata["encoded_byte_count"], observed_png.len());
    assert_eq!(
        metadata["encoded_sha256"],
        nw_domain::projects::hash(&observed_png)
    );
    let observed_path = media.directory.path().join("observed-still.png");
    std::fs::write(&observed_path, observed_png).unwrap();
    let rgba = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-f", "png_pipe", "-i"])
        .arg(&observed_path)
        .args([
            "-map",
            "0:0",
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .await
        .unwrap();
    assert!(
        rgba.status.success(),
        "{}",
        String::from_utf8_lossy(&rgba.stderr)
    );
    assert!(STANDARD.encode(rgba.stdout) == source_preview["rgba_base64"]);
    let mut unsupported = still_observation_input(asset);
    unsupported["encoding"] = json!({"format":"jpeg","quality":85});
    let (unsupported, _) = cli
        .raw_with_exit(&Request::query("previews.observe", unsupported))
        .await;
    assert_eq!(unsupported["error"]["code"], "VALIDATION_ERROR");
    assert!(unsupported.get("result").is_none());
    let mut still_sources = Vec::new();
    for (name, format, codec) in [
        ("owner-picture.png", "png_pipe", "png"),
        ("owner-picture.jpg", "jpeg_pipe", "mjpeg"),
    ] {
        let path = fixture::generate_still(media, name, codec, "64x48").await;
        let (registered, exit) = cli
            .human(&[
                "assets",
                "register",
                path.to_str().unwrap(),
                "--replay-scope",
                scope,
                "--idempotency-key",
                name,
            ])
            .await;
        assert_eq!(exit, 0, "{registered}");
        let still = &registered["result"];
        assert_eq!(still["probe"]["format"], format);
        assert_eq!(still["probe"]["streams"][0]["codec"], codec);
        let (preview, exit) = cli
            .human(&[
                "media",
                "preview-frame",
                "--asset",
                still["id"].as_str().unwrap(),
                "--stream",
                "0",
                "--frame",
                "0",
            ])
            .await;
        assert_eq!(exit, 0, "{}", preview["error"]);
        let preview = preview["result"].clone();
        assert_eq!(preview["source_sha256"], still["identity"]["sha256"]);
        assert_eq!(preview["frame"], 0);
        let mut input = still_observation_input(still);
        input["target"]["frame_index"] = 0.into();
        let observation = cli.query("previews.observe", input).await;
        assert_eq!(observation["metadata"]["actual_frame_index"], 0);
        assert!(observation["metadata"]["timing"].is_null());
        still_sources.push((path, still["probe"].clone(), preview));
    }
    assert_eq!(
        asset["probe"]["probe_timeout"],
        json!({"mode":"finite","seconds":30})
    );
    MediaObservation {
        audio: audio.clone(),
        source_preview: source_preview.clone(),
        observed_still: observed_still.clone(),
        still_sources,
    }
}
