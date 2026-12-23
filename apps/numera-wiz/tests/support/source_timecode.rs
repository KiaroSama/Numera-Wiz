//! A real container tag is read from the exact registered picture at its project revision.
use super::{Cli, fixture, retire_project_snapshot};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub async fn verify(cli: &Cli, scope: &str, media: &fixture::Media) {
    let source = media.directory.path().join("source-timecode.mkv");
    let args = [
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=25:duration=1",
        "-c:v",
        "ffv1",
        "-metadata",
        "TIMECODE=01:02:03:04",
        source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let project = cli
        .mutation(
            scope,
            "timecode-project",
            "projects.create",
            json!({"name":"Original timecode"}),
        )
        .await;
    assert_eq!(project["ok"], true, "{project}");
    let project = project["result"]["project_id"].as_str().unwrap();
    let (sequence, exit) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--width",
            "64",
            "--height",
            "48",
            "--name",
            "Picture",
            "--frame-rate",
            "25",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "timecode-sequence",
        ])
        .await;
    assert_eq!(exit, 0, "{sequence}");
    let sequence_id = sequence["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let track = sequence["result"]["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap();
    let (placed, exit) = cli
        .human(&[
            "assets",
            "import-and-place",
            "--project",
            project,
            "--expected-revision",
            "1",
            "--path",
            source.to_str().unwrap(),
            "--sequence",
            sequence_id,
            "--track",
            track,
            "--stream-index",
            "0",
            "--source-start",
            "0",
            "--source-end",
            "1",
            "--at",
            "2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "place-timecode-original",
        ])
        .await;
    assert_eq!(exit, 0, "{placed}");
    let created = &placed["result"]["created"];
    let clip = created["clip_ids"][0].as_str().unwrap();
    let mut args = [
        "assets",
        "timecode",
        "--project",
        project,
        "--revision",
        "2",
        "--clip",
        clip,
    ];
    let (report, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{report}");
    assert!(report["receipt_id"].is_null());
    let result = &report["result"];
    assert_eq!(result["source_binding_id"], created["source_id"]);
    assert_eq!(result["asset_id"], created["asset_id"]);
    assert_eq!(result["stream_index"], 0);
    assert_eq!(
        result["source_sha256"],
        nw_domain::projects::hash(&std::fs::read(&source).unwrap())
    );
    assert_eq!(
        result["original"],
        json!({"state":"declared","timecode":"01:02:03:04","basis":"single_picture_container_tag",
        "rate":{"num":"25","den":"1"},"drop_frame":false,"frames_since_midnight":93079})
    );
    assert!(
        !report
            .to_string()
            .contains(source.file_name().unwrap().to_str().unwrap())
    );
    let registered = cli
        .query("assets.inspect", json!({"id":created["asset_id"]}))
        .await;
    check_drop_frame_and_conflicts(serde_json::from_value(registered.clone()).unwrap());
    args[5] = "1";
    let (stale, exit) = cli.human(&args).await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    verify_project_interpretation(cli, scope, project, clip, result, &registered).await;
}

async fn verify_project_interpretation(
    cli: &Cli,
    scope: &str,
    project: &str,
    clip: &str,
    original: &Value,
    registered: &Value,
) {
    let source = original["source_binding_id"].as_str().unwrap();
    let asset = original["asset_id"].as_str().unwrap();
    let capture = |revision: &'static str| async move {
        cli.human(&[
            "assets",
            "timecode",
            "--project",
            project,
            "--revision",
            revision,
            "--clip",
            clip,
        ])
        .await
    };
    let binding = |revision: &'static str| {
        [
            "projects",
            "inspect",
            "--project",
            project,
            "--revision",
            revision,
            "--projection",
            "entity",
            "--entity",
            source,
        ]
    };
    let (frozen_binding, exit) = cli.human(&binding("2")).await;
    assert_eq!(exit, 0, "{frozen_binding}");
    let first_ticket = frozen_binding["result"]["snapshot_id"].as_str().unwrap();
    let frozen_binding = &frozen_binding["result"]["entity"];
    let input = [
        "assets",
        "update-timecode",
        "--project",
        project,
        "--expected-revision",
        "2",
        "--source",
        source,
        "--asset",
        asset,
        "--start",
        "1512",
        "--rate",
        "25/1",
        "--tape",
        "نوار دوم",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "update-original-label",
    ];
    let (changed, exit) = cli.human(&input).await;
    assert_eq!(exit, 0, "{changed}");
    assert_eq!(changed["result"]["revision"], "3");
    let (replay, exit) = cli.human(&input).await;
    assert_eq!(exit, 0, "{replay}");
    assert_eq!(replay["receipt_id"], changed["receipt_id"]);
    let (edited, exit) = capture("3").await;
    assert_eq!(exit, 0, "{edited}");
    let edited = &edited["result"];
    assert_eq!(edited["original"], original["original"]);
    assert_eq!(
        edited["interpretation"],
        json!({"timecode":"00:01:00:12","frames_since_midnight":1512,
        "rate":{"num":"25","den":"1"},"drop_frame":false,"tape_name":"نوار دوم"})
    );
    for key in [
        "source_binding_id",
        "asset_id",
        "source_sha256",
        "probe_sha256",
        "stream_index",
    ] {
        assert_eq!(edited[key], original[key]);
    }
    let mut current = binding("3").to_vec();
    current.extend(["--replace-snapshot", first_ticket]);
    let (unchanged, exit) = cli.human(&current).await;
    assert_eq!(exit, 0, "{unchanged}");
    assert_eq!(unchanged["result"]["entity"], *frozen_binding);
    let last_ticket = unchanged["result"]["snapshot_id"].as_str().unwrap();
    assert_ne!(last_ticket, first_ticket);
    retire_project_snapshot(cli, last_ticket).await;
    assert_eq!(
        cli.query("assets.inspect", json!({"id":asset})).await,
        *registered
    );

    let mut conflicting = input;
    conflicting[5] = "3";
    conflicting[13] = "30/1";
    conflicting[19] = "reject-unrelated-rate";
    let (denied, exit) = cli.human(&conflicting).await;
    assert_ne!(exit, 0, "{denied}");
    assert_eq!(denied["error"]["code"], "SOURCE_TIMECODE_RATE_MISMATCH");
    let (cleared, exit) = cli
        .human(&[
            "assets",
            "update-timecode",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--source",
            source,
            "--asset",
            asset,
            "--reset",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "restore-original-label",
        ])
        .await;
    assert_eq!(exit, 0, "{cleared}");
    assert_eq!(cleared["result"]["revision"], "4");
    let (restored, exit) = capture("4").await;
    assert_eq!(exit, 0, "{restored}");
    assert!(restored["result"].get("interpretation").is_none());
    assert_eq!(restored["result"]["original"], original["original"]);
    let (undo, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "4",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "undo-restore-original-label",
        ])
        .await;
    assert_eq!(exit, 0, "{undo}");
    let (recovered, exit) = capture("5").await;
    assert_eq!(exit, 0, "{recovered}");
    assert_eq!(
        recovered["result"]["interpretation"],
        edited["interpretation"]
    );
}

pub async fn verify_missing(cli: &Cli, project: &str, clip: &str, asset: &Value) {
    let (report, exit) = cli
        .human(&[
            "assets",
            "timecode",
            "--project",
            project,
            "--revision",
            "2",
            "--clip",
            clip,
        ])
        .await;
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["result"]["asset_id"], asset["id"]);
    assert_eq!(report["result"]["original"], json!({"state":"missing"}));
}

fn check_drop_frame_and_conflicts(mut registered: nw_domain::records::Asset) {
    use nw_domain::projects::{
        EntityId,
        source_timecode::{Change, Issue, Origin, Original, UpdateInput, original},
    };
    use nw_domain::time::Rational;
    let asset_id = EntityId::parse(&registered.id).unwrap();
    let source_binding_id = EntityId::parse("00000000-0000-4000-8000-000000000057").unwrap();
    for (number, expected) in [
        (0, "00:00:00;00"),
        (1799, "00:00:59;29"),
        (1800, "00:01:00;02"),
        (17982, "00:10:00;00"),
    ] {
        let input = UpdateInput {
            asset_id: asset_id.clone(),
            source_binding_id: source_binding_id.clone(),
            change: Change::Set {
                origin: Origin::Frame {
                    number,
                    drop_frame: true,
                },
                rate: Rational::new(30000, 1001).unwrap(),
                tape_name: None,
            },
        };
        let interpretation = input.interpretation().unwrap().unwrap();
        assert_eq!(interpretation.frames_since_midnight, number);
        assert_eq!(interpretation.timecode, expected);
    }
    let details = registered.probe.stream_details.get_mut(&0).unwrap();
    details["avg_frame_rate"] = json!("30000/1001");
    details["r_frame_rate"] = json!("30000/1001");
    let tag = registered
        .probe
        .global_tags
        .keys()
        .find(|key| key.eq_ignore_ascii_case("timecode"))
        .unwrap()
        .clone();
    registered
        .probe
        .global_tags
        .insert(tag.clone(), "00:01:00;02".into());
    assert!(matches!(
        original(&registered, 0),
        Original::Declared {
            drop_frame: true,
            frames_since_midnight: 1800,
            ..
        }
    ));
    registered
        .probe
        .global_tags
        .insert(tag.clone(), "00:01:00;00".into());
    assert!(matches!(
        original(&registered, 0),
        Original::Unavailable {
            reason: Issue::InvalidTimecode
        }
    ));
    registered
        .probe
        .global_tags
        .insert(tag, "00:10:00;00".into());
    assert!(matches!(
        original(&registered, 0),
        Original::Declared {
            drop_frame: true,
            frames_since_midnight: 17982,
            ..
        }
    ));
    registered.probe.streams[0]
        .tags
        .insert("Timecode".into(), "00:20:00;00".into());
    assert!(matches!(
        original(&registered, 0),
        Original::Unavailable {
            reason: Issue::ConflictingTags
        }
    ));
}
