//! Real CLI reads, edits and saves sequence captions through the hosted owner.
use super::{Cli, fixture};
use serde_json::json;

#[path = "project_captions/edits.rs"]
mod edits;

pub async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
    verify_mux_text_domain();
    let project = cli
        .mutation(
            scope,
            "captions-project",
            "projects.create",
            json!({"name":"Caption project"}),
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
            "--name",
            "Caption sequence",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--video-track",
            "Video",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "captions-sequence",
        ])
        .await;
    assert_eq!(exit, 0, "{sequence}");
    let sequence = sequence["result"]["created"]["sequence_id"]
        .as_str()
        .unwrap();
    let source = media.directory.path().join("caption-import.srt");
    let original = concat!(
        "1\n00:00:00,125 --> 00:00:00,625\nسلام دنیا\n\n",
        "2\n00:00:00,750 --> 00:00:01,500\n字幕の例\nsecond line\n"
    );
    std::fs::write(
        &source,
        format!("\u{feff}{}", original.replace('\n', "\r\n")),
    )
    .unwrap();
    let mut write = [
        "timeline",
        "update-captions",
        "--project",
        project,
        "--expected-revision",
        "1",
        "--sequence",
        sequence,
        "--language",
        "fa-IR",
        "--file",
        source.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "captions-original",
    ];
    let (updated, exit) = cli.human(&write).await;
    assert_eq!(exit, 0, "{updated}");
    assert_eq!(updated["result"]["revision"], "2");
    let (replayed, exit) = cli.human(&write).await;
    assert_eq!(exit, 0, "{replayed}");
    let receipt = updated["receipt_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .expect("Caption update must return a receipt ID");
    assert_eq!(replayed["receipt_id"].as_str(), Some(receipt));

    let exported = media.directory.path().join("caption-export.srt");
    let read = [
        "timeline",
        "export-captions",
        "--project",
        project,
        "--revision",
        "2",
        "--sequence",
        sequence,
    ];
    let mut save_args = read.to_vec();
    save_args.extend(["--out", exported.to_str().unwrap()]);
    let (saved, exit) = cli.human(&save_args).await;
    assert_eq!(exit, 0, "{saved}");
    assert_eq!(saved["result"]["language"], "fa-IR");
    assert_eq!(saved["result"]["document"], original);
    assert_eq!(saved["result"]["cue_count"], 2);
    assert_eq!(
        saved["result"]["document_sha256"],
        nw_domain::projects::hash(original.as_bytes())
    );
    assert_eq!(std::fs::read(&exported).unwrap(), original.as_bytes());

    let vtt = media.directory.path().join("caption-زیرنویس.vtt");
    let expected_vtt = concat!(
        "WEBVTT\n\n",
        "00:00:00.125 --> 00:00:00.625\nسلام دنیا\n\n",
        "00:00:00.750 --> 00:00:01.500\n字幕の例\nsecond line\n\n"
    );
    let mut webvtt = read.to_vec();
    webvtt.extend(["--format", "vtt", "--out", vtt.to_str().unwrap()]);
    let (saved_vtt, exit) = cli.human(&webvtt).await;
    assert_eq!(exit, 0, "{saved_vtt}");
    assert!(saved_vtt["receipt_id"].is_null());
    assert_eq!(saved_vtt["result"]["document"], expected_vtt);
    assert_eq!(saved_vtt["result"]["language"], "fa-IR");
    assert_eq!(saved_vtt["result"]["cue_count"], 2);
    assert_eq!(
        saved_vtt["result"]["document_sha256"],
        nw_domain::projects::hash(expected_vtt.as_bytes())
    );
    assert_eq!(std::fs::read(&vtt).unwrap(), expected_vtt.as_bytes());

    let mut stale = read;
    stale[5] = "1";
    let (rejected, exit) = cli.human(&stale).await;
    assert_ne!(exit, 0);
    assert_eq!(rejected["error"]["code"], "STALE_REVISION");
    webvtt[5] = "1";
    let (rejected, exit) = cli.human(&webvtt).await;
    assert_ne!(exit, 0);
    assert_eq!(rejected["error"]["code"], "STALE_REVISION");
    assert_eq!(std::fs::read(&vtt).unwrap(), expected_vtt.as_bytes());

    let mut invalid = nw_domain::commands::Request::query(
        nw_domain::projects::captions::UPDATE,
        json!({
            "sequence_id":sequence,"language":"fa-IR",
            "document":original.replace("00:00:00,625","00:00:00,000"),
        }),
    );
    invalid.project = Some(nw_domain::commands::ProjectRef {
        id: project.into(),
        expected_revision: Some("2".into()),
    });
    invalid.replay_scope = Some(scope.into());
    invalid.idempotency_key = Some("captions-invalid".into());
    let rejected = cli.raw(&invalid).await;
    assert_eq!(rejected["error"]["code"], "VALIDATION_ERROR");
    assert!(rejected["receipt_id"].is_null());

    let edited = original.replace("00:00:00,125", "00:00:00,250");
    std::fs::write(&source, &edited).unwrap();
    write[5] = "2";
    write[15] = "captions-retime";
    let (updated, exit) = cli.human(&write).await;
    assert_eq!(exit, 0, "{updated}");
    let mut reread = read;
    reread[5] = "3";
    let (current, exit) = cli.human(&reread).await;
    assert_eq!(exit, 0, "{current}");
    assert_eq!(current["result"]["document"], edited);
    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "3",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "captions-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    reread[5] = "4";
    let (restored, exit) = cli.human(&reread).await;
    assert_eq!(exit, 0, "{restored}");
    assert_eq!(restored["result"]["document"], original);
    assert_eq!(restored["result"]["language"], "fa-IR");

    let mut split = [
        "timeline",
        "split-caption",
        "--project",
        project,
        "--expected-revision",
        "4",
        "--sequence",
        sequence,
        "--cue-number",
        "1",
        "--cue-start-ms",
        "125",
        "--cue-end-ms",
        "625",
        "--at-ms",
        "375",
        "--text-split-policy",
        "duplicate",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "split-caption",
    ];
    let mut invalid_split = split;
    invalid_split[15] = "625";
    invalid_split[21] = "split-caption-boundary";
    let (rejected, exit) = cli.human(&invalid_split).await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "VALIDATION_ERROR");
    assert!(rejected["receipt_id"].is_null());

    let (split_result, exit) = cli.human(&split).await;
    assert_eq!(exit, 0, "{split_result}");
    assert_eq!(split_result["result"]["revision"], "5");
    let (replay, exit) = cli.human(&split).await;
    assert_eq!(exit, 0, "{replay}");
    let receipt = split_result["receipt_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .expect("Caption split must return a receipt ID");
    assert_eq!(replay["receipt_id"].as_str(), Some(receipt));
    split[21] = "split-caption-stale";
    let (rejected, exit) = cli.human(&split).await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "STALE_REVISION");

    reread[5] = "5";
    let (current, exit) = cli.human(&reread).await;
    let split_document = concat!(
        "1\n00:00:00,125 --> 00:00:00,375\nسلام دنیا\n\n",
        "2\n00:00:00,375 --> 00:00:00,625\nسلام دنیا\n\n",
        "3\n00:00:00,750 --> 00:00:01,500\n字幕の例\nsecond line\n"
    );
    assert_eq!(exit, 0, "{current}");
    assert_eq!(current["result"]["document"], split_document);

    let retime = [
        "timeline",
        "retime-caption",
        "--project",
        project,
        "--expected-revision",
        "5",
        "--sequence",
        sequence,
        "--cue-number",
        "2",
        "--cue-start-ms",
        "375",
        "--cue-end-ms",
        "625",
        "--start-ms",
        "900",
        "--end-ms",
        "1375",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "retime-caption",
    ];
    let mut mismatched = retime;
    mismatched[11] = "374";
    mismatched[21] = "retime-caption-mismatch";
    let (rejected, exit) = cli.human(&mismatched).await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "STALE_CAPTION_CUE");
    assert!(rejected["receipt_id"].is_null());

    let (retimed, exit) = cli.human(&retime).await;
    assert_eq!(exit, 0, "{retimed}");
    assert_eq!(retimed["result"]["revision"], "6");
    reread[5] = "6";
    let (current, exit) = cli.human(&reread).await;
    let retimed_document = concat!(
        "1\n00:00:00,125 --> 00:00:00,375\nسلام دنیا\n\n",
        "2\n00:00:00,750 --> 00:00:01,500\n字幕の例\nsecond line\n\n",
        "3\n00:00:00,900 --> 00:00:01,375\nسلام دنیا\n"
    );
    assert_eq!(exit, 0, "{current}");
    assert_eq!(current["result"]["document"], retimed_document);
    assert_eq!(current["result"]["language"], "fa-IR");
    assert_eq!(current["result"]["cue_count"], 3);

    let (undone, exit) = cli
        .human(&[
            "history",
            "undo",
            "--project",
            project,
            "--expected-revision",
            "6",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "retime-caption-undo",
        ])
        .await;
    assert_eq!(exit, 0, "{undone}");
    reread[5] = "7";
    let (current, exit) = cli.human(&reread).await;
    assert_eq!(exit, 0, "{current}");
    assert_eq!(current["result"]["document"], split_document);
    verify_matroska_captions(cli, media, project, sequence, scope).await;
    edits::verify(cli, project, sequence, scope, split_document).await;
    verify_editor_annotation_render(cli, project, sequence, scope).await;
    verify_literal_text_survives_rejected_mux_review(cli, project, sequence, scope).await;
}

fn verify_mux_text_domain() {
    use nw_domain::{
        media::MuxedCaptions,
        projects::captions::parse_srt,
        time::{Rational, TimeRange},
    };

    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    let caption = |text: &str| format!("1\n00:00:00,000 --> 00:00:00,500\n{text}\n");
    let full_line = format!("{}ژ", "a".repeat(4093));
    for literal in [
        "Clock: 00:00:00,200 --> 00:00:00,300",
        "00:00:00,200 --> later",
        "سلام\n2026 --> 2027\n字幕",
        full_line.as_str(),
    ] {
        let document = caption(literal);
        let track = parse_srt("fa-IR", &document).unwrap();
        assert_eq!(
            MuxedCaptions::from_track(&track, range).unwrap().document,
            document
        );
    }
    for timing in [
        "00:00:00,200 --> 00:00:00,300",
        "0:0:0.200-->0:0:0,300",
        " \t+0:0:0,200\t-->+0:0:0.300 text after the timestamp",
        "00:00:00,200 --> 00:00:00,300 X1:1 X2:2 Y1:3 Y2:4",
    ] {
        let document = caption(&format!("Before\n{timing}\nAfter"));
        let track = parse_srt("fa-IR", &document).unwrap();
        assert_eq!(track.document().unwrap(), document);
        let error = MuxedCaptions::from_track(&track, range).unwrap_err();
        assert_eq!(error.code, "INVALID_PLAN");
        assert!(
            error
                .message
                .contains("FFmpeg reads as a new cue timestamp")
        );
    }
    let oversized = caption(&format!("{}ژ", "a".repeat(4094)));
    let track = parse_srt("fa-IR", &oversized).unwrap();
    assert_eq!(track.document().unwrap(), oversized);
    let error = MuxedCaptions::from_track(&track, range).unwrap_err();
    assert_eq!(error.code, "INVALID_PLAN");
    assert!(error.message.contains("4095 UTF-8 bytes"));

    let with_neighbor = oversized + "\n2\n00:00:00,500 --> 00:00:01,000\n字幕\n";
    let track = parse_srt("fa-IR", &with_neighbor).unwrap();
    let kept = TimeRange {
        start: Rational::new(1, 2).unwrap(),
        end: range.end,
    };
    assert_eq!(
        MuxedCaptions::from_track(&track, kept).unwrap().document,
        caption("字幕")
    );
}

async fn verify_literal_text_survives_rejected_mux_review(
    cli: &Cli,
    project: &str,
    sequence: &str,
    scope: &str,
) {
    use nw_domain::commands::{ProjectRef, Request};

    let document = "1\n00:00:00,250 --> 00:00:00,750\nسلام\n00:00:00,200 --> 00:00:00,300\n字幕\n";
    let mut save = Request::query(
        nw_domain::projects::captions::UPDATE,
        json!({"sequence_id":sequence,"language":"fa-IR","document":document}),
    );
    save.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("16".into()),
    });
    save.replay_scope = Some(scope.into());
    save.idempotency_key = Some("caption-literal-timestamp-text".into());
    let saved = cli.raw(&save).await;
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(saved["result"]["revision"], "17");
    let (rejected, exit) = cli
        .human(&[
            "timeline",
            "render",
            "--mixed",
            "--mux-captions",
            "--project",
            project,
            "--sequence",
            sequence,
            "--revision",
            "17",
            "--start",
            "1/4",
            "--end",
            "1",
        ])
        .await;
    assert_ne!(exit, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "INVALID_PLAN");
    assert!(
        rejected["error"]["message"]
            .as_str()
            .unwrap()
            .contains("FFmpeg reads as a new cue timestamp")
    );
    assert!(rejected["receipt_id"].is_null() && rejected["result"].is_null());

    let mut export = vec![
        "timeline",
        "export-captions",
        "--project",
        project,
        "--sequence",
        sequence,
        "--revision",
        "17",
    ];
    let (sidecar, exit) = cli.human(&export).await;
    assert_eq!(exit, 0, "{sidecar}");
    assert_eq!(sidecar["result"]["document"], document);
    export.extend(["--format", "vtt"]);
    let (webvtt, exit) = cli.human(&export).await;
    assert_eq!(exit, 0, "{webvtt}");
    assert!(
        webvtt["result"]["document"]
            .as_str()
            .unwrap()
            .contains("00:00:00,200 --&gt; 00:00:00,300")
    );
}

async fn verify_editor_annotation_render(cli: &Cli, project: &str, sequence: &str, scope: &str) {
    use nw_domain::commands::{ProjectRef, Request};

    let mut render = [
        "timeline",
        "render",
        "--mixed",
        "--project",
        project,
        "--sequence",
        sequence,
        "--revision",
        "15",
        "--start",
        "1/4",
        "--end",
        "1",
    ];
    let (baseline, exit) = cli.human(&render).await;
    assert_eq!(exit, 0, "{baseline}");
    let mut label = Request::query(
        nw_domain::projects::asset_labels::UPDATE,
        json!({"target_ids":[sequence],"label_id":"mango"}),
    );
    label.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("15".into()),
    });
    label.replay_scope = Some(scope.into());
    label.idempotency_key = Some("caption-sequence-render-label".into());
    let applied = cli.raw(&label).await;
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(applied["result"]["revision"], "16");
    render[8] = "16";
    let (labeled, exit) = cli.human(&render).await;
    assert_eq!(exit, 0, "{labeled}");
    let baseline_graph = baseline["result"]["payload"]["graph"]
        .as_object()
        .expect("Baseline review must return a mixed graph");
    let labeled_graph = labeled["result"]["payload"]["graph"]
        .as_object()
        .expect("Labeled review must return a mixed graph");
    assert_eq!(labeled_graph, baseline_graph);
}

async fn verify_matroska_captions(
    cli: &Cli,
    media: &fixture::Media,
    project: &str,
    sequence: &str,
    scope: &str,
) {
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    let args = [
        "timeline",
        "render",
        "--mixed",
        "--project",
        project,
        "--sequence",
        sequence,
        "--revision",
        "7",
        "--start",
        "1/4",
        "--end",
        "1",
    ];
    let (baseline, exit) = cli.human(&args).await;
    assert_eq!(exit, 0, "{baseline}");
    let baseline = &baseline["result"];
    assert!(baseline["payload"].get("captions").is_none());
    assert!(baseline["payload"]["output"].get("captions").is_none());

    let mut mux = args.to_vec();
    mux.push("--mux-captions");
    let (review, exit) = cli.human(&mux).await;
    assert_eq!(exit, 0, "{review}");
    let review = &review["result"];
    let expected = concat!(
        "1\n00:00:00,000 --> 00:00:00,125\nسلام دنیا\n\n",
        "2\n00:00:00,125 --> 00:00:00,375\nسلام دنیا\n\n",
        "3\n00:00:00,500 --> 00:00:00,750\n字幕の例\nsecond line\n"
    );
    assert_eq!(review["payload"]["output"]["captions"], "subrip");
    assert_eq!(
        review["payload"]["captions"],
        json!({"source_language":"fa-IR","matroska_language":"per","cue_count":3,"document":expected})
    );
    assert_ne!(review["hash"], baseline["hash"]);
    assert_eq!(review["payload"]["graph"], baseline["payload"]["graph"]);

    let review_file = media.directory.path().join("caption-matroska-review.json");
    std::fs::write(&review_file, serde_json::to_vec(review).unwrap()).unwrap();
    let (accepted, exit) = cli
        .human(&[
            "jobs",
            "submit-media",
            "--plan-file",
            review_file.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "caption-matroska",
        ])
        .await;
    assert_eq!(exit, 0, "{accepted}");
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let (waited, exit) = cli
        .human(&["jobs", "wait", id, "--timeout-seconds", "30"])
        .await;
    assert_eq!(exit, 0, "{waited}");
    assert_eq!(waited["result"]["state"], "succeeded", "{waited}");
    let destination = cli.data.join("exports").join(format!("media-{id}.mkv"));
    let path = destination.to_str().unwrap();
    let probe_args = [
        "-v",
        "error",
        "-select_streams",
        "s:0",
        "-show_streams",
        "-show_packets",
        "-show_entries",
        "stream=index,codec_name,time_base:stream_tags=language:packet=pts,duration",
        "-of",
        "json",
        path,
    ]
    .map(str::to_owned);
    let probe = nw_platform::process::run(
        &media.bin.join("ffprobe"),
        &probe_args,
        Duration::from_secs(10),
        8192,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let probe: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let track = &probe["streams"][0];
    assert_eq!(track["index"], 2);
    assert_eq!(track["codec_name"], "subrip");
    assert_eq!(track["time_base"], "1/1000");
    assert_eq!(track["tags"]["language"], "per");
    let packets = probe["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|packet| {
            (
                packet["pts"].as_u64().unwrap(),
                packet["duration"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(packets, [(0, 125), (125, 250), (500, 250)]);

    let extract = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-i",
        path,
        "-map",
        "0:s:0",
        "-c:s",
        "copy",
        "-f",
        "srt",
        "pipe:1",
    ]
    .map(str::to_owned);
    let extracted = nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &extract,
        Duration::from_secs(10),
        8192,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        std::str::from_utf8(&extracted.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        expected.trim_end_matches('\n'),
    );
}
