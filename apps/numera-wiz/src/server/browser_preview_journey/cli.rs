//! Verify the actual private CLI and paired browser bytes on the same owner.
use super::super::tests::Fixture;
use super::ProgramFixture;
use serde_json::{Value, json};

pub(super) async fn verify_cli_preview_saves(
    fixture: &Fixture,
    asset: &Value,
    source_report: &Value,
    selected: &ProgramFixture,
    program_report: &Value,
    program_stream: &[u8],
) -> Value {
    use clap::Parser;

    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let owner = fixture.owner.clone();
    let mut record = owner.record.clone();
    record.port = port;
    let router = super::super::super::router(owner.clone(), port, owner.stop.child_token(), None);
    let _server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    }));
    let source = fixture.root.path().join("typed-cli-source.mp4");
    let timeline = fixture.root.path().join("typed-cli-program.mp4");
    let continuous = fixture.root.path().join("typed-cli-continuous.mp4");
    let streamed_identity =
        json!({"bytes":program_stream.len(),"sha256":nw_domain::projects::hash(program_stream)});
    let cases = [
        (
            vec![
                "test",
                "media",
                "preview-segment",
                "--asset",
                asset["id"].as_str().unwrap(),
                "--video-stream",
                "0",
                "--audio-stream",
                "1",
                "--out",
                source.to_str().unwrap(),
            ],
            source.as_path(),
            &source_report["manifest"],
        ),
        (
            vec![
                "test",
                "timeline",
                "preview-segment",
                "--project",
                &selected.project,
                "--sequence",
                &selected.sequence,
                "--revision",
                "4",
                "--start",
                "0",
                "--end",
                "2",
                "--out",
                timeline.to_str().unwrap(),
            ],
            timeline.as_path(),
            &program_report["manifest"],
        ),
        (
            vec![
                "test",
                "timeline",
                "preview-segment",
                "--project",
                &selected.project,
                "--sequence",
                &selected.sequence,
                "--revision",
                "4",
                "--start",
                "0",
                "--end",
                "6",
                "--continuous",
                "--out",
                continuous.to_str().unwrap(),
            ],
            continuous.as_path(),
            &streamed_identity,
        ),
    ];
    let parse = |args: Vec<&str>| match crate::Args::try_parse_from(args).unwrap().command {
        Some(crate::Mode::Media { command }) => crate::human::Command::Media(command),
        Some(crate::Mode::Timeline { command }) => crate::human::Command::Timeline(command),
        _ => panic!("Expected a typed preview command"),
    };
    let denied_output = fixture.root.path().join("discovery-preview.mp4");
    let mut denied_args = cases[2].0.clone();
    *denied_args.last_mut().unwrap() = denied_output.to_str().unwrap();
    let mut reports = Vec::new();
    for (args, path, manifest) in cases {
        let client = crate::client::NativeClient::for_test_owner(
            record.clone(),
            Some("browser".into()),
            true,
        )
        .unwrap();
        crate::human::run(&client, parse(args)).await.unwrap();
        let cleanup = client.finish().await;
        assert_eq!(cleanup.code, "complete");
        assert_eq!(cleanup.released, 1);
        let bytes = std::fs::read(path).unwrap();
        let sha256 = nw_domain::projects::hash(&bytes);
        assert_eq!(manifest["sha256"].as_str(), Some(sha256.as_str()));
        assert_eq!(manifest["bytes"].as_u64(), Some(bytes.len() as u64));
        reports.push(json!({"bytes":bytes.len(),"sha256":sha256}));
    }
    let native =
        crate::client::NativeClient::for_test_owner(record.clone(), Some("browser".into()), true)
            .unwrap();
    let source_request = nw_domain::commands::Request::query(
        "previews.source_segment",
        json!({"asset_id":asset["id"],"video_stream":0,"audio_stream":1}),
    );
    let source_sha256 = asset["identity"]["sha256"].as_str().unwrap();
    let native_output = fixture.root.path().join("native-source-preview.mp4");
    let control = || std::sync::Arc::new(nw_domain::download::SaveControl::default());
    let rejected = native
        .save_preview(
            &source_request,
            &native_output,
            Some(&"0".repeat(64)),
            &control(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        rejected
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "INVALID_RESPONSE"
    );
    assert!(!native_output.exists());
    let accepted = native
        .save_preview(
            &source_request,
            &native_output,
            Some(source_sha256),
            &control(),
        )
        .await
        .unwrap();
    assert!(accepted.ok && accepted.receipt_id.is_none(), "{accepted:?}");
    let native_bytes = std::fs::read(&native_output).unwrap();
    assert_eq!(native_bytes, std::fs::read(&source).unwrap());
    let refused = native
        .save_preview(
            &source_request,
            &native_output,
            Some(source_sha256),
            &control(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        refused
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "OUTPUT_COLLISION"
    );
    assert_eq!(native_bytes, std::fs::read(&native_output).unwrap());
    assert_eq!(native.finish().await.code, "complete");
    let discovery =
        crate::client::NativeClient::for_test_owner(record, Some("agent".into()), true).unwrap();
    let denial = crate::human::run(&discovery, parse(denied_args))
        .await
        .unwrap_err();
    assert_eq!(
        denial
            .downcast_ref::<nw_domain::DomainError>()
            .unwrap()
            .code,
        "PERMISSION_DENIED"
    );
    assert!(!denied_output.exists());
    assert_eq!(discovery.finish().await.released, 1);
    json!({"saved": reports, "discovery_profile_denied": true, "native_source_adapter_verified": true})
}
