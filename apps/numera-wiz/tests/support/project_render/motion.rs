//! Verify source timing and pixels after slip and slide edits.
use super::{Cli, ProjectRef, Request, Value, edit, interchange::otio_round_trip, json};

pub(super) async fn verify_slipped_registered_picture(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    wave_asset: &str,
) {
    let original = media.directory.path().join("slip-nonzero-clock.mp4");
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=4:duration=2",
        "-vf",
        "setpts=PTS+1/TB",
        "-c:v",
        "mpeg4",
        "-threads:v",
        "1",
        "-bf",
        "0",
        "-video_track_timescale",
        "16384",
        original.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        std::time::Duration::from_secs(10),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let asset = cli
        .mutation(
            scope,
            "slip-clock-register",
            "assets.register",
            json!({"path":original}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset_id = asset["result"]["id"].as_str().unwrap();
    let inspected = cli.query("assets.inspect", json!({"id":asset_id})).await;
    let clock = &inspected["probe"]["stream_details"]["0"];
    assert_eq!(clock["time_base"], "1/16384");
    assert_eq!(clock["start_pts"], 16384);
    assert_eq!(clock["duration_ts"], 32768);
    let created = cli
        .mutation(
            scope,
            "slip-clock-project",
            "projects.create",
            json!({"name":"Slip on original clock"}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project, "0", "slip-create-sequence", "sequences.create", json!({
        "name":"Slip picture", "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Video"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let placed = edit(
        cli,
        scope,
        project,
        "1",
        "slip-place-original",
        "clips.place",
        json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
            "source_clock":"asset_relative",
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"3","den":"2"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject"
        }),
    )
    .await;
    let clip = placed["created"]["clip_ids"][0].as_str().unwrap();
    let (slipped, exit) = cli
        .human(&[
            "clips",
            "slip",
            "--clip",
            clip,
            "--delta",
            "-1",
            "--project",
            project,
            "--expected-revision",
            "2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "slip-clock-earlier",
        ])
        .await;
    assert_eq!(exit, 0, "{slipped}");
    assert_eq!(slipped["result"]["changed_ids"], json!([clip]));
    let earlier = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":0}),
        )
        .await;
    let later = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":4}),
        )
        .await;
    assert_ne!(earlier["rgba_base64"], later["rgba_base64"]);
    for (revision, frame) in [("3", &earlier), ("4", &later)] {
        if revision == "4" {
            edit(
                cli,
                scope,
                project,
                "3",
                "slip-clock-undo",
                "history.undo",
                json!({}),
            )
            .await;
        }
        let (observed, status) = cli
            .human(&[
                "timeline",
                "preview-frame",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence_id,
                "--at",
                "0",
            ])
            .await;
        assert_eq!(status, 0, "{observed}");
        assert_eq!(observed["result"]["origin"]["clip_id"], clip);
        assert_eq!(observed["result"]["rgba_base64"], frame["rgba_base64"]);
    }
    let film = edit(cli, scope, project, "4", "edl-create-sequence", "sequences.create", json!({
        "name":"CMX cuts", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"}]
    })).await;
    let film_id = film["created"]["sequence_id"].as_str().unwrap();
    let film_track = film["created"]["tracks"][0]["id"].as_str().unwrap();
    edit(
        cli,
        scope,
        project,
        "5",
        "edl-place-picture",
        "clips.place",
        json!({
            "sequence_id":film_id,"track_id":film_track,
            "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
            "source_clock":"asset_relative",
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"3","den":"2"}},
            "sequence_start":{"num":"1","den":"2"},"collision":"reject"
        }),
    )
    .await;
    let destination = media.directory.path().join("cuts.edl");
    let args = [
        "timeline",
        "export-edl",
        "--project",
        project,
        "--revision",
        "6",
        "--sequence",
        film_id,
        "--track",
        film_track,
        "--end",
        "1",
        "--out",
        destination.to_str().unwrap(),
    ];
    let (edl, status) = cli.human(&args).await;
    assert_eq!(status, 0, "{edl}");
    let edl = &edl["result"];
    assert_eq!(edl["reels"][0]["asset_id"], asset_id);
    let text = edl["document"].as_str().unwrap();
    assert_eq!(
        text,
        concat!(
            "TITLE: NUMERA WIZ\nFCM: NON-DROP FRAME\n\n",
            "001  BL       V     C        00:00:00:00 00:00:00:12 00:00:00:00 00:00:00:12\n",
            "002  R0000001 V     C        00:00:01:00 00:00:01:12 00:00:00:12 00:00:01:00\n",
        )
    );
    assert_eq!(
        edl["document_sha256"],
        nw_domain::projects::hash(text.as_bytes())
    );
    assert_eq!(std::fs::read(&destination).unwrap(), text.as_bytes());
    std::fs::write(&destination, b"keep the existing cut list").unwrap();
    let (refusal, status) = cli.human(&args).await;
    assert_ne!(status, 0, "{refusal}");
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        b"keep the existing cut list"
    );

    let target = edit(cli, scope, project, "6", "edl-create-target", "sequences.create", json!({
        "name":"Imported CMX cuts", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"}]
    })).await;
    let target_id = target["created"]["sequence_id"].as_str().unwrap();
    let target_track = target["created"]["tracks"][0]["id"].as_str().unwrap();
    let reel_file = media.directory.path().join("reels.json");
    std::fs::write(&destination, text.as_bytes()).unwrap();
    let mut wrong_reels = edl["reels"].clone();
    wrong_reels[0]["content_sha256"] = json!("0".repeat(64));
    std::fs::write(&reel_file, serde_json::to_vec(&wrong_reels).unwrap()).unwrap();
    let import = |revision: &'static str, key: &'static str| {
        [
            "timeline",
            "import-edl",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--sequence",
            target_id,
            "--track",
            target_track,
            "--fps",
            "24",
            "--file",
            destination.to_str().unwrap(),
            "--reels",
            reel_file.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let (rejected, status) = cli.human(&import("7", "edl-reject-mismatched-reel")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED");
    std::fs::write(&reel_file, serde_json::to_vec(&edl["reels"]).unwrap()).unwrap();
    std::fs::write(&destination, text.replacen("00:00:00:00", "::00:00:00:", 1)).unwrap();
    let (rejected, status) = cli.human(&import("7", "edl-reject-invalid-timecode")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "EDL_INVALID");
    let windows_document = text.replace('\n', "\r\n");
    std::fs::write(&destination, windows_document.as_bytes()).unwrap();
    let (accepted, status) = cli.human(&import("7", "edl-apply")).await;
    assert_eq!(status, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "8");
    assert_eq!(
        accepted["result"]["created"]["document_sha256"],
        nw_domain::projects::hash(windows_document.as_bytes())
    );
    assert_eq!(
        accepted["result"]["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (rejected, status) = cli.human(&import("8", "edl-reject-overlay")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "CLIP_COLLISION");
    for revision in ["8", "9", "10"] {
        if revision == "9" {
            edit(
                cli,
                scope,
                project,
                "8",
                "edl-undo",
                "history.undo",
                json!({}),
            )
            .await;
        } else if revision == "10" {
            edit(
                cli,
                scope,
                project,
                "9",
                "edl-redo",
                "history.redo",
                json!({}),
            )
            .await;
        }
        let (exported, status) = cli
            .human(&[
                "timeline",
                "export-edl",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                target_id,
                "--track",
                target_track,
                "--end",
                "1",
            ])
            .await;
        assert_eq!(status, 0, "{exported}");
        let result = &exported["result"];
        if revision == "9" {
            assert!(result["reels"].as_array().unwrap().is_empty());
            assert!(result["document"].as_str().unwrap().contains("00:00:01:00"));
        } else {
            assert_eq!(result["document"], edl["document"]);
            assert_eq!(result["reels"], edl["reels"]);
        }
    }
    otio_round_trip(
        cli,
        scope,
        project,
        film_id,
        film_track,
        media.directory.path(),
        wave_asset,
    )
    .await;
    verify_slid_registered_picture(cli, scope, project, asset_id, &later).await;
}

async fn verify_slid_registered_picture(
    cli: &Cli,
    scope: &str,
    project: &str,
    asset_id: &str,
    source_frame: &Value,
) {
    let mut summary = Request::query("projects.inspect", json!({"projection":"summary"}));
    summary.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let summary = cli.raw(&summary).await;
    assert_eq!(summary["ok"], true, "{summary}");
    let base = summary["result"]["project_revision"].as_str().unwrap();
    let parent = summary["result"]["root_bin_id"].as_str().unwrap();
    let (bin, status) = cli
        .human(&[
            "bins",
            "add",
            "--parent",
            parent,
            "--name",
            "Exchange reviews",
            "--project",
            project,
            "--expected-revision",
            base,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "exchange-review-bin",
        ])
        .await;
    assert_eq!(status, 0, "{bin}");
    assert!(bin["result"]["created"]["bin_id"].is_string());
    let base = bin["result"]["revision"].as_str().unwrap();
    let sequence = edit(cli, scope, project, base, "slide-sequence", "sequences.create", json!({
        "name":"Slide picture","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Picture"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let track_id = sequence["created"]["tracks"][0]["id"].as_str().unwrap();
    let quarter_ticks = |ticks: i64| nw_domain::time::Rational::new(ticks, 4).unwrap();
    let mut revision = sequence["revision"].as_str().unwrap().to_owned();
    let mut clips = Vec::new();
    for (side, (start, end, sequence_start)) in
        [(4, 6, 0), (4, 5, 2), (4, 7, 3)].into_iter().enumerate()
    {
        let placed = edit(
            cli,
            scope,
            project,
            &revision,
            &format!("slide-place-{side}"),
            "clips.place",
            json!({
                "sequence_id":sequence_id,"track_id":track_id,
                "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
                "source_clock":"asset_relative",
                "source_range":{"start":quarter_ticks(start),"end":quarter_ticks(end)},
                "sequence_start":quarter_ticks(sequence_start),"collision":"reject"
            }),
        )
        .await;
        revision = placed["revision"].as_str().unwrap().into();
        clips.push(
            placed["created"]["clip_ids"][0]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    // Slip selects the right clip's first frames on its authored relative clock.
    let slipped = edit(
        cli,
        scope,
        project,
        &revision,
        "slide-right-to-first-frame",
        "clips.slip",
        json!({"clip_ids":[clips[2]],"delta":quarter_ticks(-4),"link_policy":"expand"}),
    )
    .await;
    let revision = slipped["revision"].as_str().unwrap();
    let args = |delta: &'static str, key: &'static str| {
        [
            "clips",
            "slide",
            "--left",
            &clips[0],
            "--clip",
            &clips[1],
            "--right",
            &clips[2],
            "--delta",
            delta,
            "--project",
            project,
            "--expected-revision",
            revision,
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let (failed, status) = cli.human(&args("-1/4", "slide-before-stream")).await;
    assert_ne!(status, 0, "{failed}");
    assert_eq!(failed["error"]["code"], "VALIDATION_ERROR");
    assert!(failed["receipt_id"].is_null());
    let (slid, status) = cli.human(&args("1/4", "slide-picture-right")).await;
    assert_eq!(status, 0, "{slid}");
    assert_eq!(slid["result"]["changed_ids"].as_array().unwrap().len(), 3);
    let (locked, status) = cli
        .human(&[
            "clips",
            "set-locked",
            "--clip",
            &clips[1],
            "--locked",
            "true",
            "--project",
            project,
            "--expected-revision",
            slid["result"]["revision"].as_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "slide-lock-picture",
        ])
        .await;
    assert_eq!(status, 0, "{locked}");
    assert_eq!(locked["result"]["changed_ids"], json!([clips[1]]));
    let (observed, status) = cli
        .human(&[
            "timeline",
            "preview-frame",
            "--project",
            project,
            "--revision",
            locked["result"]["revision"].as_str().unwrap(),
            "--sequence",
            sequence_id,
            "--at",
            "3/4",
        ])
        .await;
    assert_eq!(status, 0, "{observed}");
    assert_eq!(observed["result"]["origin"]["clip_id"], clips[1]);
    assert_eq!(
        observed["result"]["rgba_base64"],
        source_frame["rgba_base64"]
    );
}
