//! Offline coverage tests for program_preview authority/error paths and human CLI preparation.
use super::*;
use crate::human::{self, Bins, Command, History, Projects, Sequences, Timeline, Tracks};
use axum::{
    Json,
    body::to_bytes,
    extract::{Extension, OriginalUri, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri},
};
use clap::Parser;
use nw_domain::{
    preview::{
        ProgramPlaybackRequest, ProgramPreviewResolution, ProgramSegmentInput,
        program_delivery::{PROGRAM_MONITOR_HEADER, PROGRAM_MONITOR_REQUEST},
    },
    projects::{EntityId, ProjectId, Revision},
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as SyncMutex, atomic::AtomicUsize},
    time::Instant,
};
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
struct ProjectsCli {
    #[command(subcommand)]
    cmd: Projects,
}
#[derive(Parser)]
struct BinsCli {
    #[command(subcommand)]
    cmd: Bins,
}
#[derive(Parser)]
struct SequencesCli {
    #[command(subcommand)]
    cmd: Sequences,
}
#[derive(Parser)]
struct TracksCli {
    #[command(subcommand)]
    cmd: Tracks,
}
#[derive(Parser)]
struct HistoryCli {
    #[command(subcommand)]
    cmd: History,
}
#[derive(Parser)]
struct TimelineCli {
    #[command(subcommand)]
    cmd: Timeline,
}

async fn test_owner() -> (tempfile::TempDir, Arc<Owner>, String, String) {
    let data = tempfile::tempdir().expect("tempdir");
    let service = Service::open(data.path().to_owned(), None)
        .await
        .expect("open service");
    let port = 43211;
    let origin = format!("http://127.0.0.1:{port}");
    let token = service
        .credential_for_origin("browser", Some(origin.clone()))
        .expect("issue browser token");
    let record = OwnerRecord {
        canonical_root: "unit-server-cli-coverage".into(),
        root_id: service.store.root_id().into(),
        epoch: service.epoch.clone(),
        build: "unit".into(),
        release_id: None,
        registry: registry_fingerprint(),
        port,
        bearer: "private-owner-token".into(),
    };
    let owner = Arc::new(Owner {
        service,
        record,
        leases: Mutex::new(HashMap::new()),
        public: Mutex::new(None),
        public_active: Arc::new(AtomicUsize::new(0)),
        stop: CancellationToken::new(),
        active: Arc::new(AtomicUsize::new(0)),
        idle_since: SyncMutex::new(Instant::now()),
        slots: Arc::new(Semaphore::new(32)),
        pairing: Mutex::new(HashMap::new()),
    });
    (data, owner, origin, token)
}

fn auth(
    owner: &Arc<Owner>,
    origin: Option<String>,
    token: Option<String>,
    stop: CancellationToken,
) -> artifacts::DownloadAuthority {
    let context = owner.service.profile_context("browser").expect("ctx");
    let owner = Arc::clone(owner);
    artifacts::DownloadAuthority {
        owner,
        token,
        origin,
        context,
        listener_stop: stop,
    }
}

fn playback(pid: &str, sid: &str, rev: &str) -> ProgramPlaybackRequest {
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    ProgramPlaybackRequest {
        project_id: ProjectId::parse(pid).unwrap(),
        selection: ProgramSegmentInput {
            sequence_id: EntityId::parse(sid).unwrap(),
            revision: Revision::parse(rev).unwrap(),
            range,
            resolution: ProgramPreviewResolution::Compact,
        },
    }
}

async fn resp_json(response: Response) -> (StatusCode, HeaderMap, Value) {
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (status, headers, serde_json::from_slice(&bytes).unwrap())
}

async fn create_solid_project(owner: &Arc<Owner>) -> (String, String, String) {
    let actor = owner.service.profile_context("browser").unwrap();
    let scope_resp = owner
        .service
        .dispatch(
            actor.clone(),
            commands::Request::query("access.replay_scope.create", json!({})),
        )
        .await;
    assert!(scope_resp.ok, "{:?}", scope_resp.error);
    let scope = scope_resp.result.unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let run = |cmd: &str, key: &str, proj: Option<(&str, &str)>, params: Value| {
        let mut r = commands::Request::query(cmd, params);
        r.replay_scope = Some(scope.clone());
        r.idempotency_key = Some(key.into());
        r.project = proj.map(|(id, rev)| commands::ProjectRef {
            id: id.into(),
            expected_revision: Some(rev.into()),
        });
        owner.service.dispatch(actor.clone(), r)
    };
    let p = run("projects.create", "b4-p", None, json!({"name": "Fixture"})).await;
    assert!(p.ok, "{:?}", p.error);
    let pid = p.result.unwrap()["project_id"].as_str().unwrap().to_owned();
    let settings = json!({
        "width": 64, "height": 48,
        "frame_rate": {"num": "24", "den": "1"},
        "sample_rate": 48000, "audio_layout": "stereo"
    });
    let seq_p =
        json!({"name": "Main", "settings": settings, "tracks": [{"kind": "video", "name": "V1"}]});
    let s = run("sequences.create", "b4-s", Some((&pid, "0")), seq_p).await;
    assert!(s.ok, "{:?}", s.error);
    let sv = s.result.unwrap();
    let sid = sv["created"]["sequence_id"].as_str().unwrap().to_owned();
    let tid = sv["created"]["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let clip_p = json!({
        "sequence_id": sid, "track_id": tid,
        "source": {"kind": "solid_color", "rgba": [0, 0, 0, 1], "duration": {"num": "2", "den": "1"}},
        "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "2", "den": "1"}},
        "sequence_start": {"num": "0", "den": "1"}, "collision": "reject"
    });
    let c = run("clips.place", "b4-c", Some((&pid, "1")), clip_p).await;
    assert!(c.ok, "{:?}", c.error);
    let rev = c.result.unwrap()["revision"].as_str().unwrap().to_owned();
    (pid, sid, rev)
}

#[tokio::test]
async fn program_preview_covers_missing_origin_clock_and_real_project_without_engine() {
    let (_data, owner, origin, token) = test_owner().await;
    let (pid, sid, rev) = create_solid_project(&owner).await;
    let req = playback(&pid, &sid, &rev);
    let clock = program_preview::TestMonitorClock::default();
    let mut monitored = HeaderMap::new();
    monitored.insert(
        PROGRAM_MONITOR_HEADER,
        HeaderValue::from_static(PROGRAM_MONITOR_REQUEST),
    );
    let uri = |s: &str| OriginalUri(s.parse::<Uri>().unwrap());
    let live = CancellationToken::new();
    let valid = auth(&owner, Some(origin.clone()), Some(token.clone()), live);
    let r = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(valid.clone()),
        uri("/api/v1/previews/program"),
        Some(Extension(clock)),
        monitored.clone(),
        Json(req.clone()),
    )
    .await;
    let (st, _, body) = resp_json(r).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "COMPONENT_UNAVAILABLE");

    let mut empty = HeaderMap::new();
    empty.insert(PROGRAM_MONITOR_HEADER, HeaderValue::from_static(""));
    let r = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(valid),
        uri("/api/v1/previews/program"),
        None,
        empty,
        Json(req.clone()),
    )
    .await;
    let (st, _, body) = resp_json(r).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "VALIDATION_ERROR");

    let no_orig = auth(&owner, None, Some(token.clone()), CancellationToken::new());
    let r = program_preview::open(
        State(Arc::clone(&owner)),
        Extension(no_orig.clone()),
        uri("/api/v1/previews/program"),
        None,
        monitored,
        Json(req),
    )
    .await;
    assert!(resp_json(r).await.0.is_client_error());

    let mid = uuid::Uuid::new_v4();
    let muri = format!("/api/v1/previews/program/{mid}/monitor");
    let (st, hdr, _) = resp_json(
        program_preview::refresh_monitor(Path(mid), Extension(no_orig.clone()), uri(&muri)).await,
    )
    .await;
    assert!(st.is_client_error() && hdr.contains_key(program_preview::TEST_MONITOR_DECISION));
    let (st, hdr, _) =
        resp_json(program_preview::close_monitor(Path(mid), Extension(no_orig), uri(&muri)).await)
            .await;
    assert!(st.is_client_error() && !hdr.contains_key(program_preview::TEST_MONITOR_DECISION));

    owner.stop.cancel();
    let stopped = auth(&owner, Some(origin), Some(token), CancellationToken::new());
    let (st, hdr, body) = resp_json(
        program_preview::refresh_monitor(Path(mid), Extension(stopped.clone()), uri(&muri)).await,
    )
    .await;
    assert_eq!(
        (st, body["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("OWNER_STOPPING"))
    );
    assert_eq!(
        hdr.get(program_preview::TEST_MONITOR_DECISION)
            .and_then(|v| v.to_str().ok()),
        Some("OWNER_STOPPING")
    );
    let (st, hdr, body) =
        resp_json(program_preview::close_monitor(Path(mid), Extension(stopped), uri(&muri)).await)
            .await;
    assert_eq!(
        (st, body["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("OWNER_STOPPING"))
    );
    assert!(!hdr.contains_key(program_preview::TEST_MONITOR_DECISION));
}

#[test]
fn human_projects_bins_sequences_tracks_and_history_prepare_canonical_requests() {
    let temp = tempfile::tempdir().expect("tempdir");
    let notes = temp.path().join("notes.txt");
    std::fs::write(&notes, "Project note line").unwrap();
    let notes_s = notes.to_str().unwrap();
    let p = "00000000-0000-4000-8000-000000000010";
    let s = "00000000-0000-4000-8000-000000000011";
    let t = "00000000-0000-4000-8000-000000000012";
    let b = "00000000-0000-4000-8000-000000000013";
    fn args(line: &str) -> Vec<&str> {
        line.split_whitespace().collect()
    }
    let proj = |line: &str| {
        human::prepare(Command::Projects(
            ProjectsCli::try_parse_from(args(line)).unwrap().cmd,
        ))
    };

    assert_eq!(
        proj("p list --limit 16").unwrap().command.id,
        "projects.list"
    );
    assert_eq!(
        proj("p create --name Demo --replay-scope s1 --idempotency-key k1")
            .unwrap()
            .command
            .id,
        "projects.create"
    );
    assert_eq!(
        proj(&format!("p notes --project {p} --revision 1"))
            .unwrap()
            .command
            .id,
        nw_domain::projects::notes::GET
    );
    let upd = ProjectsCli::try_parse_from([
        "p",
        "update-notes",
        "--project",
        p,
        "--expected-revision",
        "1",
        "--replay-scope",
        "s1",
        "--idempotency-key",
        "k2",
        "--file",
        notes_s,
    ])
    .unwrap();
    assert_eq!(
        human::prepare(Command::Projects(upd.cmd))
            .unwrap()
            .command
            .id,
        nw_domain::projects::notes::UPDATE
    );
    let bin_p = proj(&format!(
        "p inspect --project {p} --projection bin_page --bin {b} --query clip"
    ));
    assert_eq!(bin_p.unwrap().params["query"], "clip");
    assert!(
        proj(&format!(
            "p inspect --project {p} --projection summary --bin {b} --query clip"
        ))
        .is_err()
    );
    let pkg = proj(&format!(
        "p package-plan --project {p} --sequence {s} --revision 2 --verify-content"
    ));
    assert_eq!(pkg.unwrap().params["verify_content"], json!(true));

    let bin = |line: &str| {
        human::prepare(Command::Bins(
            BinsCli::try_parse_from(args(line)).unwrap().cmd,
        ))
        .unwrap()
        .command
        .id
    };
    let w = format!("--project {p} --expected-revision 1 --replay-scope s1 --idempotency-key");
    assert_eq!(
        bin(&format!("b add {w} k3 --parent {b} --name Selects")),
        "bins.add"
    );
    assert_eq!(
        bin(&format!("b rename {w} k4 --bin {b} --name Dailies")),
        nw_domain::projects::BIN_UPDATE
    );

    let seq = |line: &str| {
        human::prepare(Command::Sequences(
            SequencesCli::try_parse_from(args(line)).unwrap().cmd,
        ))
        .unwrap()
    };
    let sc = format!(
        "s create {w} k5 --name Seq --width 64 --height 48 --frame-rate 24/1 --straight-alpha --video-track V1 --audio-track A1"
    );
    assert_eq!(seq(&sc).command.id, "sequences.create");
    let ex = format!(
        "s extract-subsequence {w} k6 --sequence {s} --track {t} --start 0 --end 1 --name Sub"
    );
    assert_eq!(
        seq(&ex).command.id,
        nw_domain::projects::subsequence::COMMAND
    );
    let si = seq(&format!(
        "s inspect --project {p} --revision 2 --sequence {s} --projection viewport --marker-snapshot --start 0 --end 5/2"
    ));
    assert_eq!(
        (si.command.id.as_str(), si.params["marker_snapshot"].clone()),
        ("sequences.inspect", json!(true))
    );

    for line in [
        format!("t remove {w} kt1 {t} --sequence {s}"),
        format!("t set-gain {w} kt2 {t} --centidb -300"),
        format!("t set-locked {w} kt3 {t} --locked true"),
        format!("t set-enabled {w} kt4 {t} --enabled false"),
    ] {
        let parsed = TracksCli::try_parse_from(args(&line)).unwrap();
        assert!(human::prepare(Command::Tracks(parsed.cmd)).is_ok());
    }
    for (verb, expected) in [("undo", "history.undo"), ("redo", "history.redo")] {
        let parsed = HistoryCli::try_parse_from(args(&format!("h {verb} {w} {verb}"))).unwrap();
        assert_eq!(
            human::prepare(Command::History(parsed.cmd))
                .unwrap()
                .command
                .id,
            expected
        );
    }
}

#[test]
fn human_timeline_variants_prepare_and_validate_inputs() {
    let temp = tempfile::tempdir().expect("tempdir");
    let srt = temp.path().join("cap.srt");
    let edl = temp.path().join("cut.edl");
    let bad = temp.path().join("bad.otio");
    let aaf = temp.path().join("cut.aaf");
    let src = temp.path().join("sources.json");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nHi\n").unwrap();
    std::fs::write(&edl, "TITLE: T\n").unwrap();
    std::fs::write(&bad, [0xff, 0xfe]).unwrap();
    std::fs::write(&aaf, [1, 2, 3, 4]).unwrap();
    std::fs::write(&src, "[]").unwrap();

    let p = "00000000-0000-4000-8000-000000000020";
    let s = "00000000-0000-4000-8000-000000000021";
    let t = "00000000-0000-4000-8000-000000000022";
    let c = "00000000-0000-4000-8000-000000000023";
    let a = "00000000-0000-4000-8000-000000000024";
    let sha = "a".repeat(64);
    let r = format!("--project {p} --revision 1 --sequence {s}");
    let w = format!("--project {p} --expected-revision 1 --replay-scope s --idempotency-key");
    let run = |argv: Vec<String>, expected: &str| {
        let parsed = TimelineCli::try_parse_from(&argv).unwrap_or_else(|e| panic!("{argv:?}: {e}"));
        let req = human::prepare(Command::Timeline(parsed.cmd))
            .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
        assert_eq!(req.command.id, expected, "{argv:?}");
    };
    let line = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let with_path = |prefix: String, flag: &str, path: &std::path::Path| {
        let mut v = line(&prefix);
        v.push(flag.into());
        v.push(path.to_str().unwrap().into());
        v
    };

    use nw_domain::projects::{
        add_edit, captions, frame_match, gap_navigation, mix_peak, reverse_match, through_edits,
        transitions,
    };
    for (cmd, expected) in [
        (
            format!("tl mix-peak-review {r} --start 0 --end 1 --target-centidbfs -100"),
            mix_peak::COMMAND,
        ),
        (
            format!("tl add-edit {w} k1 --sequence {s} --at 1/2 --clip {c}"),
            add_edit::COMMAND,
        ),
        (
            format!(
                "tl add-dip-to-black {w} k2 --outgoing-clip {c} --incoming-clip {a} --frames-per-side 6"
            ),
            transitions::ADD,
        ),
        (
            format!("tl remove-dip-to-black {w} k3 --clip {c} --transition {a}"),
            transitions::REMOVE,
        ),
        (
            format!("tl match-frame {r} --clip {c} --at 1/2"),
            frame_match::COMMAND,
        ),
        (
            format!(
                "tl reverse-match-frame {r} --track {t} --asset {a} --source-sha256 {sha} --stream-index 0 --frame 12"
            ),
            reverse_match::COMMAND,
        ),
        (
            format!("tl navigate-gap {r} --track {t} --at 0 --direction next"),
            gap_navigation::COMMAND,
        ),
        (
            format!("tl list-through-edits {r} --track {t} --start 0 --end 2"),
            through_edits::COMMAND,
        ),
        (
            format!(
                "tl split-caption {w} k5 --sequence {s} --cue-number 1 --cue-start-ms 0 --cue-end-ms 1000 --at-ms 500 --text-split-policy duplicate"
            ),
            captions::SPLIT,
        ),
        (
            format!(
                "tl retime-caption {w} k6 --sequence {s} --cue-number 1 --cue-start-ms 0 --cue-end-ms 1000 --start-ms 100 --end-ms 900"
            ),
            captions::RETIME,
        ),
        (
            format!(
                "tl merge-captions {w} k7 --sequence {s} --cue 1:0:500 --cue 2:500:1000 --join-text-policy space --gap-policy require_contiguous"
            ),
            captions::MERGE,
        ),
        (
            format!("tl remove-captions {w} k8 --sequence {s} --cue 1:0:500"),
            captions::REMOVE,
        ),
        (
            format!("tl add-caption {w} k9 --sequence {s} --start-ms 0 --end-ms 500 --text Hi"),
            captions::ADD,
        ),
        (
            format!("tl move-captions {w} k10 --sequence {s} --cue 1:0:500 --delta-ms -100"),
            captions::MOVE,
        ),
        (
            format!("tl export-captions {r} --format vtt"),
            captions::EXPORT_VTT,
        ),
        (
            format!("tl export-edl {r} --track {t} --end 2"),
            "interchange.edl.export",
        ),
        (
            format!("tl export-otio {r} --track {t} --end 2"),
            "interchange.otio.export",
        ),
        (
            format!("tl export-aaf {r} --track {t} --end 2"),
            "interchange.aaf.export",
        ),
        (
            format!("tl export-omf {r} --track {t} --end 2"),
            "interchange.omf.export",
        ),
        (
            format!("tl preview-frame {r} --at 0"),
            "timeline.preview_frame",
        ),
        (
            format!("tl export-frame {r} --at 0"),
            nw_domain::preview::FRAME_EXPORT_COMMAND,
        ),
        (
            format!("tl preview-segment {r} --end 1 --continuous"),
            nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
        ),
        (
            format!("tl render {r} --end 2 --mixed --mux-captions"),
            "timeline.render_mixed",
        ),
    ] {
        run(line(&cmd), expected);
    }
    run(
        with_path(
            format!("tl update-captions {w} k4 --sequence {s} --language eng"),
            "--file",
            &srt,
        ),
        captions::UPDATE,
    );
    run(
        with_path(
            format!("tl import-edl {w} k11 --sequence {s} --track {t} --fps 24"),
            "--file",
            &edl,
        ),
        "interchange.edl.import",
    );
    let mut aaf_args = with_path(
        format!("tl import-aaf {w} k12 --sequence {s} --track {t}"),
        "--file",
        &aaf,
    );
    aaf_args.extend(["--sources".into(), src.to_str().unwrap().into()]);
    run(aaf_args, "interchange.aaf.import");

    let bad_cue = line(&format!(
        "tl remove-captions {w} kb --sequence {s} --cue bad"
    ));
    assert!(TimelineCli::try_parse_from(bad_cue).is_err());
    let bad_otio = with_path(
        format!("tl import-otio {w} ko --sequence {s} --track {t}"),
        "--file",
        &bad,
    );
    let err = human::prepare(Command::Timeline(
        TimelineCli::try_parse_from(bad_otio).unwrap().cmd,
    ))
    .unwrap_err();
    assert!(err.to_string().contains("UTF-8"), "unexpected: {err}");
}
