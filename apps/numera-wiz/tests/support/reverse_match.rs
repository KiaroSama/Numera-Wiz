//! The existing owner-media journey verifies inverse mapping against decoded video.
use super::Cli;
use serde_json::{Value, json};

pub async fn verify(cli: &Cli, scope: &str, asset: &Value) {
    let name = "Reverse match frame";
    let created = cli
        .mutation(
            scope,
            "reverse-match-project",
            "projects.create",
            json!({"name":name}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let (sequence, exit) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "0",
            "--name",
            name,
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "reverse-match-sequence",
        ])
        .await;
    assert_eq!(exit, 0, "{sequence}");
    let sequence_id = sequence["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let track_id = sequence["result"]["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap();
    let asset_id = asset["id"].as_str().unwrap();
    let digest = asset["identity"]["sha256"].as_str().unwrap();
    let place = |revision: &'static str, at: &'static str, key: &'static str| async move {
        cli.human(&[
            "clips",
            "place",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--sequence",
            sequence_id,
            "--track",
            track_id,
            "--asset",
            asset_id,
            "--stream-index",
            "0",
            "--source-start",
            "1/4",
            "--source-end",
            "3/4",
            "--sequence-start",
            at,
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ])
        .await
    };
    let query = |revision: &'static str, frame: &'static str| async move {
        cli.human(&[
            "timeline",
            "reverse-match-frame",
            "--project",
            project,
            "--revision",
            revision,
            "--sequence",
            sequence_id,
            "--track",
            track_id,
            "--asset",
            asset_id,
            "--source-sha256",
            digest,
            "--stream-index",
            "0",
            "--frame",
            frame,
        ])
        .await
    };
    let (first, exit) = place("1", "2", "reverse-match-first").await;
    assert_eq!(exit, 0, "{first}");
    let (found, exit) = query("2", "2").await;
    assert_eq!(exit, 0, "{found}");
    assert!(found["receipt_id"].is_null());
    assert_eq!(found["result"]["selection"]["source_sha256"], digest);
    assert_eq!(found["result"]["source_pts"], json!({"num":"1","den":"2"}));
    assert_eq!(found["result"]["timeline_at"], json!({"num":"9","den":"4"}));
    assert_eq!(
        found["result"]["clip_id"],
        first["result"]["created"]["clip_ids"][0]
    );
    let clip = first["result"]["created"]["clip_ids"][0].as_str().unwrap();
    let forward = |revision: &'static str, at: &'static str| async move {
        cli.human(&[
            "timeline",
            "match-frame",
            "--project",
            project,
            "--revision",
            revision,
            "--sequence",
            sequence_id,
            "--clip",
            clip,
            "--at",
            at,
        ])
        .await
    };
    let (matched, exit) = forward("2", "9/4").await;
    assert_eq!(exit, 0, "{matched}");
    assert!(matched["receipt_id"].is_null());
    assert_eq!(matched["result"]["asset_id"], asset_id);
    assert_eq!(matched["result"]["source_sha256"], digest);
    assert_eq!(matched["result"]["stream_index"], 0);
    assert_eq!(matched["result"]["frame"]["frame_index"], 2);
    assert_eq!(
        matched["result"]["frame"]["source_pts"],
        found["result"]["source_pts"]
    );
    let (outside, exit) = forward("2", "5/2").await;
    assert_ne!(exit, 0, "{outside}");
    assert_eq!(outside["error"]["code"], "FRAME_MATCH_NOT_FOUND");
    assert!(outside["receipt_id"].is_null());
    let (out_point, exit) = query("2", "3").await;
    assert_ne!(exit, 0, "{out_point}");
    assert_eq!(out_point["error"]["code"], "FRAME_MATCH_NOT_FOUND");

    let (second, exit) = place("2", "4", "reverse-match-second").await;
    assert_eq!(exit, 0, "{second}");
    let (duplicate, exit) = query("3", "2").await;
    assert_ne!(exit, 0, "{duplicate}");
    assert_eq!(duplicate["error"]["code"], "FRAME_MATCH_AMBIGUOUS");
    let (stale, exit) = query("2", "2").await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let (stale, exit) = forward("2", "9/4").await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let (finer, exit) = cli
        .human(&[
            "sequences",
            "create",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--name",
            "Fine sequence",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "8",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "match-fine-sequence",
        ])
        .await;
    assert_eq!(exit, 0, "{finer}");
    let finer_id = finer["result"]["created"]["sequence_id"].as_str().unwrap();
    let finer_track = finer["result"]["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap();
    let (finer_clip, exit) = cli
        .human(&[
            "clips",
            "place",
            "--project",
            project,
            "--expected-revision",
            "4",
            "--sequence",
            finer_id,
            "--track",
            finer_track,
            "--asset",
            asset_id,
            "--stream-index",
            "0",
            "--source-start",
            "1/4",
            "--source-end",
            "3/4",
            "--sequence-start",
            "2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "match-fine-place",
        ])
        .await;
    assert_eq!(exit, 0, "{finer_clip}");
    let finer_clip = finer_clip["result"]["created"]["clip_ids"][0]
        .as_str()
        .unwrap();
    let (between, exit) = cli
        .human(&[
            "timeline",
            "match-frame",
            "--project",
            project,
            "--revision",
            "5",
            "--sequence",
            finer_id,
            "--clip",
            finer_clip,
            "--at",
            "17/8",
        ])
        .await;
    assert_ne!(exit, 0, "{between}");
    assert_eq!(between["error"]["code"], "FRAME_UNAVAILABLE");
    assert!(between["receipt_id"].is_null());
}
