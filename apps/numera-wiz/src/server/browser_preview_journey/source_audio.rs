//! Decode audio from the exact finite MP4 identity that Chrome accepted.
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn verify(
    client: &reqwest::Client,
    (origin, bearer): (&str, &str),
    ffmpeg: &Path,
    report: &Value,
    selected: Option<u32>,
) -> Value {
    let id = report["manifest"]["segment_id"].as_str().unwrap();
    nw_domain::projects::validate_id(id).unwrap();
    let mut response = client
        .get(format!("{origin}/api/v1/previews/{id}/mp4"))
        .bearer_auth(bearer)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.unwrap() {
        assert!(bytes.len() + chunk.len() <= nw_domain::preview::MAX_SOURCE_SEGMENT_BYTES);
        bytes.extend_from_slice(&chunk);
    }
    let sha256 = nw_domain::projects::hash(&bytes);
    assert_eq!(report["manifest"]["bytes"], bytes.len());
    assert_eq!(report["manifest"]["sha256"], sha256);
    assert_eq!(report["digest"], sha256);

    let (directory, file) = tokio::task::spawn_blocking(move || {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("served-source.mp4");
        std::fs::write(&file, bytes).unwrap();
        (directory, file)
    })
    .await
    .unwrap();
    let file = file.to_str().unwrap();
    let probe = nw_platform::process::run(
        &ffmpeg.with_file_name("ffprobe"),
        &[
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "json",
            file,
        ]
        .map(str::to_owned),
        Duration::from_secs(10),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let probe: Value = serde_json::from_slice(&probe.stdout).unwrap();
    let tracks = probe["streams"].as_array().unwrap();
    let Some(index) = selected else {
        assert!(tracks.is_empty());
        remove_stage(directory).await;
        return json!({"sha256":sha256,"audio_streams":0});
    };
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["codec_name"], "aac");
    let pcm = nw_platform::process::run(
        ffmpeg,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            file,
            "-map",
            "0:a:0",
            "-t",
            "1",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            "-f",
            "s16le",
            "pipe:1",
        ]
        .map(str::to_owned),
        Duration::from_secs(10),
        100 * 1024,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout;
    assert!(pcm.len() >= 72_000 && pcm.len().is_multiple_of(2));
    let samples: Vec<_> = pcm[24_000..72_000]
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let peak = samples
        .iter()
        .map(|sample| sample.unsigned_abs())
        .max()
        .unwrap();
    let positive_crossings = samples
        .windows(2)
        .filter(|pair| pair[0] <= 0 && pair[1] > 0)
        .count();
    assert!(peak > 512);
    assert!(
        (320..=330).contains(&positive_crossings),
        "{positive_crossings}"
    );
    remove_stage(directory).await;
    json!({"sha256":sha256,"audio_streams":1,"selected_source_stream":index,
        "decoded_peak":peak,"decoded_hz":positive_crossings * 2})
}

async fn remove_stage(directory: tempfile::TempDir) {
    tokio::task::spawn_blocking(move || directory.close())
        .await
        .unwrap()
        .unwrap();
}
