//! Verify declared metadata and the bytes saved through the human CLI.
use super::{Cli, fixture, json};

pub(super) async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
    let source_parent = media.directory.path().join("inventory-sources");
    std::fs::create_dir(&source_parent).unwrap();
    let source = source_parent.join("inventory-untrusted.mkv");
    const MARKUP: &str = "</dd><img src=x> متن & \"' café";
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        media.source.to_str().unwrap(),
        "-map",
        "0",
        "-c",
        "copy",
        "-metadata",
        &format!("title={MARKUP}"),
        "-metadata:s:a:0",
        &format!("title={MARKUP}"),
        source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        std::time::Duration::from_secs(15),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let (registered, status) = cli
        .human(&[
            "assets",
            "register",
            source.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "register-inventory-untrusted",
        ])
        .await;
    assert_eq!(status, 0, "{registered}");
    let asset = &registered["result"];
    let id = asset["id"].as_str().unwrap();
    let stream_tags = &asset["probe"]["streams"][1]["tags"];
    assert!(
        stream_tags
            .as_object()
            .unwrap()
            .values()
            .any(|tag| tag == MARKUP)
    );

    let destination = media.directory.path().join("inventory.html");
    let (response, status) = cli
        .human(&[
            "media",
            "report",
            "--asset",
            id,
            "--out",
            destination.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{response}");
    assert!(response["receipt_id"].is_null());
    let report = &response["result"];
    assert_eq!(report["asset_id"], id);
    assert_eq!(report["source_sha256"], asset["identity"]["sha256"]);
    assert_eq!(report["origin"], "registered_probe");
    let html = report["document"].as_str().unwrap();
    assert!(html.contains("default-src 'none'"));
    assert!(!html.contains("<img"));
    assert!(!html.contains(source.to_str().unwrap()));
    let escaped = "&lt;/dd&gt;&lt;img src=x&gt; متن &amp; &quot;&#39; café";
    assert_eq!(html.matches(escaped).count(), 2);
    let saved = std::fs::read(&destination).unwrap();
    assert_eq!(saved, html.as_bytes());
    assert_eq!(report["document_sha256"], nw_domain::projects::hash(&saved));
    let owner = cli.query("media.report", json!({"asset_id":id})).await;
    assert_eq!(report, &owner);
    assert!(report.get("format").is_none());
    let (explicit_html, status) = cli
        .human(&["media", "report", "--asset", id, "--format", "html"])
        .await;
    assert_eq!(status, 0, "{explicit_html}");
    assert_eq!(&explicit_html["result"], report);
    assert!(explicit_html["receipt_id"].is_null());

    for (format, extension) in [("text", "txt"), ("json", "json")] {
        let destination = media
            .directory
            .path()
            .join(format!("inventory.{extension}"));
        let (response, status) = cli
            .human(&[
                "media",
                "report",
                "--asset",
                id,
                "--format",
                format,
                "--out",
                destination.to_str().unwrap(),
            ])
            .await;
        assert_eq!(status, 0, "{response}");
        assert!(response["receipt_id"].is_null());
        let result = &response["result"];
        assert_eq!(result["asset_id"], id);
        assert_eq!(result["source_sha256"], asset["identity"]["sha256"]);
        assert_eq!(result["origin"], "registered_probe");
        assert_eq!(result["format"], format);
        let document = result["document"].as_str().unwrap();
        assert!(document.len() <= 32 * 1024);
        assert!(!document.contains('<'));
        assert!(!document.contains(source.to_str().unwrap()));
        assert!(document.contains("متن"));
        assert!(document.contains("café"));
        let bytes = std::fs::read(&destination).unwrap();
        assert_eq!(bytes, document.as_bytes());
        assert_eq!(result["document_sha256"], nw_domain::projects::hash(&bytes));
        assert_eq!(
            result,
            &cli.query("media.report", json!({"asset_id":id,"format":format}))
                .await
        );
        if format == "json" {
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["schema_version"], 1);
            assert_eq!(body["origin"], "registered_probe");
            assert_eq!(body["asset_id"], id);
            assert_eq!(body["source_sha256"], asset["identity"]["sha256"]);
            assert_eq!(body["container"], asset["probe"]["format"]);
            assert_eq!(
                body["declared_duration"],
                asset["probe"]["container_duration"]
            );
            assert_eq!(body["streams"], asset["probe"]["streams"]);
            assert_eq!(body["global_tags"], asset["probe"]["global_tags"]);
        } else {
            assert!(document.starts_with("Media inventory\n"));
            assert!(document.contains("Original stream 1"));
            assert_eq!(document.matches(r"\u003cimg").count(), 2);
        }
    }
    #[cfg(unix)]
    {
        let moved = source_parent.with_file_name("inventory-moved");
        std::fs::rename(&source_parent, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &source_parent).unwrap();
        let (aliased, _) = cli
            .raw_with_exit(&nw_domain::commands::Request::query(
                "media.report",
                json!({"asset_id":id}),
            ))
            .await;
        std::fs::remove_file(&source_parent).unwrap();
        std::fs::rename(&moved, &source_parent).unwrap();
        assert_eq!(aliased["error"]["code"], "SOURCE_CHANGED");
        assert!(aliased["result"].is_null());
    }
}
