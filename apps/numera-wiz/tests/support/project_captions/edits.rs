//! Verify authored SubRip cue edits through the typed owner CLI.
use super::Cli;
use serde_json::json;

pub(super) async fn verify(cli: &Cli, project: &str, sequence: &str, scope: &str, original: &str) {
    verify_merge(cli, project, sequence, scope, original).await;
    verify_remove(cli, project, sequence, scope, original).await;
    verify_add(cli, project, sequence, scope, original).await;
    verify_move(cli, project, sequence, scope, original).await;
}

async fn verify_merge(cli: &Cli, project: &str, sequence: &str, scope: &str, original: &str) {
    let mut merge = [
        "timeline",
        "merge-captions",
        "--project",
        project,
        "--expected-revision",
        "7",
        "--sequence",
        sequence,
        "--cue",
        "2:375:625",
        "--cue",
        "3:750:1500",
        "--join-text-policy",
        "newline",
        "--gap-policy",
        "require_contiguous",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "merge-cues",
    ];
    let (gapped, exit) = cli.human(&merge).await;
    assert_ne!(exit, 0, "{gapped}");
    assert_eq!(gapped["error"]["code"], "CAPTION_GAP_REQUIRES_POLICY");
    assert!(gapped["receipt_id"].is_null());
    merge[15] = "include_gaps";
    merge[11] = "3:750:1499";
    let (stale, exit) = cli.human(&merge).await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_CAPTION_CUE");
    assert!(stale["receipt_id"].is_null());

    merge[11] = "3:750:1500";
    let (accepted, exit) = cli.human(&merge).await;
    assert_eq!(exit, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "8");
    let mut request = nw_domain::commands::Request::query(
        nw_domain::projects::captions::MERGE,
        json!({
            "sequence_id":sequence,"cues":[
                {"number":2,"start_ms":375,"end_ms":625},
                {"number":3,"start_ms":750,"end_ms":1500}
            ],"join_text_policy":"newline","gap_policy":"include_gaps"
        }),
    );
    request.project = Some(nw_domain::commands::ProjectRef {
        id: project.into(),
        expected_revision: Some("7".into()),
    });
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some("merge-cues".into());
    let replayed = cli.raw(&request).await;
    assert_eq!(accepted["receipt_id"], replayed["receipt_id"]);

    let mut read = [
        "timeline",
        "export-captions",
        "--project",
        project,
        "--revision",
        "8",
        "--sequence",
        sequence,
    ];
    let (current, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{current}");
    let expected = concat!(
        "1\n00:00:00,125 --> 00:00:00,375\nسلام دنیا\n\n",
        "2\n00:00:00,375 --> 00:00:01,500\nسلام دنیا\n字幕の例\nsecond line\n"
    );
    assert_eq!(current["result"]["cue_count"], 2);
    assert_eq!(current["result"]["language"], "fa-IR");
    assert_eq!(current["result"]["document"], expected);
    assert_eq!(
        current["result"]["document_sha256"],
        nw_domain::projects::hash(expected.as_bytes())
    );

    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "8",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "merge-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    read[5] = "9";
    let (restored, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(restored["result"]["document"], original);
}

async fn verify_remove(cli: &Cli, project: &str, sequence: &str, scope: &str, original: &str) {
    let mut remove = [
        "timeline",
        "remove-captions",
        "--project",
        project,
        "--expected-revision",
        "9",
        "--sequence",
        sequence,
        "--cue",
        "3:750:1500",
        "--cue",
        "3:750:1500",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "remove-cues",
    ];
    let (repeated, exit) = cli.human(&remove).await;
    assert_ne!(exit, 0, "{repeated}");
    assert_eq!(repeated["error"]["code"], "VALIDATION_ERROR");
    assert!(repeated["receipt_id"].is_null());
    remove[11] = "1:125:374";
    let (stale, exit) = cli.human(&remove).await;
    assert_ne!(exit, 0, "{stale}");
    assert_eq!(stale["error"]["code"], "STALE_CAPTION_CUE");
    assert!(stale["receipt_id"].is_null());

    remove[11] = "1:125:375";
    let (accepted, exit) = cli.human(&remove).await;
    assert_eq!(exit, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "10");
    let (replayed, exit) = cli.human(&remove).await;
    assert_eq!(exit, 0, "{replayed}");
    assert_eq!(accepted["receipt_id"], replayed["receipt_id"]);
    let mut read = [
        "timeline",
        "export-captions",
        "--project",
        project,
        "--revision",
        "10",
        "--sequence",
        sequence,
    ];
    let (current, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{current}");
    let remaining = "1\n00:00:00,375 --> 00:00:00,625\nسلام دنیا\n";
    assert_eq!(current["result"]["cue_count"], 1);
    assert_eq!(current["result"]["language"], "fa-IR");
    assert_eq!(current["result"]["document"], remaining);
    assert_eq!(
        current["result"]["document_sha256"],
        nw_domain::projects::hash(remaining.as_bytes())
    );

    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "10",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "remove-cues-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    read[5] = "11";
    let (restored, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(restored["result"]["document"], original);
}

async fn verify_add(cli: &Cli, project: &str, sequence: &str, scope: &str, original: &str) {
    let mut add = [
        "timeline",
        "add-caption",
        "--project",
        project,
        "--expected-revision",
        "11",
        "--sequence",
        sequence,
        "--start-ms",
        "625",
        "--end-ms",
        "625",
        "--text",
        "راستی‌آزمایی 日本語",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "add-cue",
    ];
    let (invalid, exit) = cli.human(&add).await;
    assert_ne!(exit, 0, "{invalid}");
    assert_eq!(invalid["error"]["code"], "VALIDATION_ERROR");
    assert!(invalid["receipt_id"].is_null());

    add[11] = "750";
    let (accepted, exit) = cli.human(&add).await;
    assert_eq!(exit, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "12");
    let (replayed, exit) = cli.human(&add).await;
    assert_eq!(exit, 0, "{replayed}");
    assert_eq!(accepted["receipt_id"], replayed["receipt_id"]);
    let mut read = [
        "timeline",
        "export-captions",
        "--project",
        project,
        "--revision",
        "12",
        "--sequence",
        sequence,
    ];
    let (current, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{current}");
    let expected = concat!(
        "1\n00:00:00,125 --> 00:00:00,375\nسلام دنیا\n\n",
        "2\n00:00:00,375 --> 00:00:00,625\nسلام دنیا\n\n",
        "3\n00:00:00,625 --> 00:00:00,750\nراستی‌آزمایی 日本語\n\n",
        "4\n00:00:00,750 --> 00:00:01,500\n字幕の例\nsecond line\n"
    );
    assert_eq!(current["result"]["cue_count"], 4);
    assert_eq!(current["result"]["language"], "fa-IR");
    assert_eq!(current["result"]["document"], expected);
    assert_eq!(
        current["result"]["document_sha256"],
        nw_domain::projects::hash(expected.as_bytes())
    );

    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "12",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "add-cue-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    read[5] = "13";
    let (restored, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(restored["result"]["document"], original);
}

async fn verify_move(cli: &Cli, project: &str, sequence: &str, scope: &str, original: &str) {
    let mut move_cues = [
        "timeline",
        "move-captions",
        "--project",
        project,
        "--expected-revision",
        "13",
        "--sequence",
        sequence,
        "--cue",
        "3:750:1500",
        "--cue",
        "1:125:375",
        "--delta-ms",
        "-126",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "move-cues",
    ];
    let (invalid, exit) = cli.human(&move_cues).await;
    assert_ne!(exit, 0, "{invalid}");
    assert_eq!(invalid["error"]["code"], "VALIDATION_ERROR");
    assert!(invalid["receipt_id"].is_null());

    move_cues[13] = "-100";
    let (accepted, exit) = cli.human(&move_cues).await;
    assert_eq!(exit, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "14");
    let (replayed, exit) = cli.human(&move_cues).await;
    assert_eq!(exit, 0, "{replayed}");
    assert_eq!(accepted["receipt_id"], replayed["receipt_id"]);
    let mut read = [
        "timeline",
        "export-captions",
        "--project",
        project,
        "--revision",
        "14",
        "--sequence",
        sequence,
    ];
    let (current, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{current}");
    let expected = concat!(
        "1\n00:00:00,025 --> 00:00:00,275\nسلام دنیا\n\n",
        "2\n00:00:00,375 --> 00:00:00,625\nسلام دنیا\n\n",
        "3\n00:00:00,650 --> 00:00:01,400\n字幕の例\nsecond line\n"
    );
    assert_eq!(current["result"]["cue_count"], 3);
    assert_eq!(current["result"]["language"], "fa-IR");
    assert_eq!(current["result"]["document"], expected);
    assert_eq!(
        current["result"]["document_sha256"],
        nw_domain::projects::hash(expected.as_bytes())
    );

    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "14",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "move-cues-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    read[5] = "15";
    let (restored, exit) = cli.human(&read).await;
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(restored["result"]["document"], original);
}
