//! Exercise scene candidates and all retained edit forms on a real source in the hosted owner.
use super::*;
use nw_domain::scene_analysis::{APPLY_COMMAND, COMMAND, PLACE_COMMAND};

pub(super) async fn verify(service: &Arc<Service>, ffmpeg: &Path, root: &Path) -> Value {
    let path = root.join("scene-owner-fixture.mkv");
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:size=64x48:rate=4:d=1",
        "-f",
        "lavfi",
        "-i",
        "color=c=white:size=64x48:rate=4:d=1",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:size=64x48:rate=4:d=1",
        "-filter_complex",
        "[0:v][1:v][2:v]concat=n=3:v=1:a=0",
        "-c:v",
        "ffv1",
        path.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        ffmpeg,
        &args,
        Duration::from_secs(15),
        4096,
        CancellationToken::new(),
    )
    .await
    .expect("Generate known scene transitions");

    let owner = service.owner();
    let scope = service
        .dispatch(
            owner.clone(),
            Request::query("access.replay_scope.create", json!({})),
        )
        .await
        .result
        .unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let asset = project_edit(
        service,
        &owner,
        &scope,
        "scene-asset",
        "assets.register",
        None,
        json!({"path":path}),
    )
    .await;
    let selection = json!({"asset_id":asset["id"],"stream_index":0,"range":{"start":t(0,1),"end":t(3,1)},"threshold_milli_percent":10000});
    let response = service
        .dispatch(owner.clone(), Request::query(COMMAND, selection.clone()))
        .await;
    assert!(response.ok, "Scene analysis: {:?}", response.error);
    let report = response.result.unwrap();
    assert_eq!(report["scanned_frames"], 12);
    assert_eq!(report["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(report["candidates"][0]["timestamp"], t(1, 1));
    assert_eq!(report["candidates"][1]["timestamp"], t(2, 1));
    let ticks = json!([
        report["candidates"][0]["source_tick"],
        report["candidates"][1]["source_tick"]
    ]);

    let created = project_edit(
        service,
        &owner,
        &scope,
        "scene-project",
        "projects.create",
        None,
        json!({"name":"Scene qualification"}),
    )
    .await;
    let project = created["project_id"].as_str().unwrap();
    let reference = |revision: &str| {
        Some(ProjectRef {
            id: project.into(),
            expected_revision: Some(revision.into()),
        })
    };
    let sequence = project_edit(service, &owner, &scope, "scene-sequence", "sequences.create", reference("0"),
        json!({"name":"Scenes","settings":{"width":64,"height":48,"frame_rate":t(4,1),"sample_rate":48000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Picture"}]})).await;
    let sequence_id = &sequence["created"]["sequence_id"];
    let track = &sequence["created"]["tracks"][0]["id"];
    let clip = project_edit(service, &owner, &scope, "scene-clip", "clips.place", reference("1"),
        json!({"sequence_id":sequence_id,"track_id":track,"source":{"kind":"registered","asset_id":asset["id"],"stream_index":0},
            "source_range":{"start":t(0,1),"end":t(3,1)},"sequence_start":t(5,1),"collision":"reject"})).await;
    let input = |mode| {
        json!({"clip_id":clip["created"]["clip_ids"][0],"mode":mode,"selection":selection,
        "source_sha256":report["source_sha256"],"ffmpeg_sha256":report["ffmpeg_sha256"],"ticks":ticks})
    };
    let mut invalid = input("cuts");
    invalid["ticks"] = json!(["999"]);
    let mut request = Request::query(APPLY_COMMAND, invalid);
    request.project = reference("2");
    request.replay_scope = Some(scope.clone());
    request.idempotency_key = Some("scene-forged-tick".into());
    let rejected = service.dispatch(owner.clone(), request).await;
    assert_eq!(rejected.error.unwrap().code, "INVALID_SCENE_SELECTION");
    assert!(rejected.receipt_id.is_none());
    let markers = project_edit(
        service,
        &owner,
        &scope,
        "scene-markers",
        APPLY_COMMAND,
        reference("2"),
        input("markers"),
    )
    .await;
    let subclips = project_edit(
        service,
        &owner,
        &scope,
        "scene-subclips",
        APPLY_COMMAND,
        reference("3"),
        input("subclips"),
    )
    .await;
    let subclip = &subclips["created"]["subclip_ids"][1];
    assert_eq!(
        subclips["created"]["subclip_ids"].as_array().unwrap().len(),
        3
    );
    let placed = project_edit(service,&owner,&scope,"scene-subclip-placement",PLACE_COMMAND,reference("4"),
        json!({"subclip_id":subclip,"sequence_id":sequence_id,"track_id":track,"sequence_start":t(9,1)})).await;
    assert_eq!(placed["created"]["source_id"], *subclip);
    let cuts = project_edit(
        service,
        &owner,
        &scope,
        "scene-cuts",
        APPLY_COMMAND,
        reference("5"),
        input("cuts"),
    )
    .await;
    for result in [&markers, &subclips, &cuts] {
        assert_eq!(result["created"]["positions"], json!([t(6, 1), t(7, 1)]));
    }
    assert_eq!(
        markers["created"]["marker_ids"].as_array().unwrap().len(),
        2
    );
    assert_eq!(cuts["created"]["clip_ids"].as_array().unwrap().len(), 2);
    let project_info = |id: &Value| {
        let mut query = Request::query(
            "projects.inspect",
            json!({"projection":"entity","entity_id":id}),
        );
        query.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        query
    };
    for (id, start, end) in [
        (&placed["created"]["clip_ids"][0], 1, 2),
        (&cuts["created"]["clip_ids"][0], 1, 2),
        (&cuts["created"]["clip_ids"][1], 2, 3),
    ] {
        let entity = service
            .dispatch(owner.clone(), project_info(id))
            .await
            .result
            .unwrap()["entity"]
            .clone();
        assert_eq!(
            entity["source_range"],
            json!({"start":t(start,1),"end":t(end,1)})
        );
    }
    project_edit(
        service,
        &owner,
        &scope,
        "scene-undo",
        "history.undo",
        reference("6"),
        json!({}),
    )
    .await;
    let restored = service
        .dispatch(owner.clone(), project_info(&clip["created"]["clip_ids"][0]))
        .await
        .result
        .unwrap()["entity"]
        .clone();
    assert_eq!(
        restored["source_range"],
        json!({"start":t(0,1),"end":t(3,1)})
    );
    let fields = json!({"description":"Black then white", "tape":"Reel 01", "scene":"3", "take":"1", "comment":"\u{0646}\u{0645}\u{0648}\u{0646}\u{0647}"});
    let id = &asset["id"];
    let media_bytes = std::fs::read(&path).unwrap();
    let saved = project_edit(
        service,
        &owner,
        &scope,
        "asset-log-save",
        nw_domain::projects::asset_log::UPDATE,
        reference("7"),
        json!({"asset_id":id,"fields":fields}),
    )
    .await;
    let log_query = |revision: &Value| {
        let mut request = Request::query(
            nw_domain::projects::asset_log::INSPECT,
            json!({"asset_id":id,"revision":revision}),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        request
    };
    let loaded = service
        .dispatch(owner.clone(), log_query(&saved["revision"]))
        .await;
    assert_eq!(loaded.result.unwrap()["fields"], fields);
    let undid = project_edit(
        service,
        &owner,
        &scope,
        "asset-log-undo",
        "history.undo",
        reference("8"),
        json!({}),
    )
    .await;
    let cleared = service.dispatch(owner, log_query(&undid["revision"])).await;
    assert_eq!(
        cleared.result.unwrap()["fields"],
        json!(nw_domain::projects::asset_log::Fields::default())
    );
    assert_eq!(std::fs::read(&path).unwrap(), media_bytes);
    json!({"report":report,"program_ticks":[t(6,1),t(7,1)],"markers":2,"subclips":3,"place_readback":true,"cuts":2,"undo_readback":true,"forged_tick_rejected":true,
        "asset_log_readback":true,"asset_log_undo":true,"source_bytes_verified_after_annotation":true})
}
