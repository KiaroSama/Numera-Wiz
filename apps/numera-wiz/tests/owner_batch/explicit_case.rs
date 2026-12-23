//! Verify explicit batches, extraction, retries and confirmed cancellation.
use super::*;

use super::intake_case::PreparedIntake;

pub(super) struct ExplicitEvidence {
    pub(super) intent: nw_domain::mux::CleanIntent,
    pub(super) batch_id: String,
    pub(super) completed: Value,
    pub(super) original_packets: BTreeMap<u64, Vec<Value>>,
    pub(super) completed_sdk: Value,
    pub(super) cancelled: Value,
    pub(super) skipped: Value,
    pub(super) extract_submit: Value,
    pub(super) sdk_extraction_input: Value,
    pub(super) sdk_extraction: Value,
}

pub(super) async fn run(media: &fixture::Media, intake: &PreparedIntake) -> ExplicitEvidence {
    let PreparedIntake {
        second,
        cli,
        scope,
        second_relative,
        owner_folder,
        assets,
        stdio,
        sdk_scope,
        sdk_assets,
        ..
    } = intake;

    let second_relative = *second_relative;
    let folder_entries = owner_folder["entries"].as_array().unwrap();
    let mut intent = fixture::rules();
    intent.audio_selection.selector = Selector::Languages {
        values: vec!["eng".into()],
    };
    let outputs = [
        media.directory.path().join("cli-remux.mkv"),
        media.directory.path().join("cli-copy.mkv"),
    ];
    let document = media.directory.path().join("batch.json");
    std::fs::write(
        &document,
        serde_json::to_vec(&input(assets, &outputs, &intent, "reject_all")).unwrap(),
    )
    .unwrap();
    let (review, status) = cli
        .human(&["batches", "plan", "--file", document.to_str().unwrap()])
        .await;
    assert_eq!(status, 0, "{review}");
    let plan = &review["result"];
    assert_eq!(plan["items"][0]["action"], "remux");
    assert_eq!(plan["items"][1]["action"], "copy_unchanged");
    let sdk_plan = call!(
        stdio,
        "streams.clean.batch_plan",
        input(sdk_assets, &outputs, &intent, "reject_all"),
        json!({})
    );
    assert_eq!(
        plan["hash"], sdk_plan["hash"],
        "Equivalent execution retains one hash across registration, creator and completed probe audit"
    );
    let submission = [
        "batches",
        "submit",
        "--plan",
        plan["id"].as_str().unwrap(),
        "--plan-hash",
        plan["hash"].as_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "first-batch",
    ];
    let (accepted, status) = cli.human(&submission).await;
    assert_eq!(status, 0, "{accepted}");
    let (replayed, status) = cli.human(&submission).await;
    assert_eq!(status, 0, "{replayed}");
    assert_eq!(accepted["receipt_id"], replayed["receipt_id"]);
    assert_eq!(accepted["result"], replayed["result"]);
    let batch_id = accepted["result"]["batch_id"].as_str().unwrap();
    let (completed, status) = cli.human(&["batches", "wait", batch_id]).await;
    assert_eq!(status, 0, "{completed}");
    assert_eq!(completed["result"]["finished"], 2);
    assert_eq!(completed["result"]["succeeded"], 2);
    assert_eq!(completed["result"]["media"]["remuxed"], 1);
    assert_eq!(completed["result"]["media"]["copied_unchanged"], 1);
    assert_eq!(completed["result"]["companions"]["total"], 0);
    let child = cli
        .completed(completed["result"]["items"][0]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(child["state"], "succeeded");
    assert_eq!(
        child["artifact"]["bytes"],
        completed["result"]["items"][0]["output_bytes"]
    );

    assert_eq!(completed["result"]["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        std::fs::read(second).unwrap(),
        std::fs::read(&outputs[1]).unwrap()
    );
    let observed = fixture::probe(&media.bin, &outputs[0]).await;
    assert_eq!(observed["streams"].as_array().unwrap().len(), 2);
    assert_eq!(observed["streams"][1]["tags"]["language"], "eng");
    let original_packets = packets(&media.bin, &media.source).await;
    let retained_packets = packets(&media.bin, &outputs[0]).await;
    assert_eq!(original_packets.get(&0), retained_packets.get(&0));
    assert_eq!(original_packets.get(&1), retained_packets.get(&1));
    assert!(!retained_packets.contains_key(&2));

    let reordered = media.directory.path().join("reordered.mkv");
    let remap = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        media.source.to_str().unwrap(),
        "-map",
        "0:1",
        "-map",
        "0:0",
        "-map",
        "0:2",
        "-c",
        "copy",
        "-f",
        "matroska",
        reordered.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &remap,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let moved = cli
        .mutation(
            scope,
            "register-reordered",
            "assets.register",
            json!({"path":reordered}),
        )
        .await;
    assert_eq!(moved["ok"], true, "{moved}");
    let remove_outputs = [
        media.directory.path().join("remove-first-audio-1.mkv"),
        media.directory.path().join("remove-first-audio-2.mkv"),
    ];
    let mut remove = fixture::rules();
    remove.audio_selection.selector = Selector::ExcludeTypeOrdinals { values: vec![0] };
    remove.audio_selection.no_match = nw_domain::mux::NoMatch::Reject;
    let review = cli
        .query(
            "streams.clean.batch_plan",
            input(
                &[assets[0].clone(), moved["result"].clone()],
                &remove_outputs,
                &remove,
                "reject_all",
            ),
        )
        .await;
    assert!(
        review["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["action"] == "remux")
    );
    let submitted = cli
        .mutation(
            scope,
            "remove-first-audio",
            "batches.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
    assert_eq!(submitted["ok"], true, "{submitted}");
    let batch = submitted["result"]["batch_id"].as_str().unwrap();
    let (removed, status) = cli.human(&["batches", "wait", batch]).await;
    assert_eq!(status, 0, "{removed}");
    assert_eq!(removed["result"]["succeeded"], 2);
    let expected_audio: Vec<_> = original_packets[&2]
        .iter()
        .map(|packet| &packet["data_hash"])
        .collect();
    for path in remove_outputs {
        let probe = fixture::probe(&media.bin, &path).await;
        assert_eq!(probe["streams"].as_array().unwrap().len(), 2);
        assert_eq!(probe["streams"][1]["tags"]["language"], "fas");
        let captured = packets(&media.bin, &path).await;
        assert_eq!(
            captured[&1]
                .iter()
                .map(|packet| &packet["data_hash"])
                .collect::<Vec<_>>(),
            expected_audio
        );
    }

    // An operator cannot borrow the native owner's retry namespace.
    let denied = sdk!(
        stdio,
        "batches.submit",
        json!({"plan_id":sdk_plan["id"],"plan_hash":sdk_plan["hash"]}),
        json!({"replay_scope":scope,"idempotency_key":"first-batch"})
    );
    assert_eq!(denied["ok"], false, "{denied}");
    assert_eq!(denied["error"]["code"], "REPLAY_SCOPE_INVALID");

    let sdk_outputs = [
        media.directory.path().join("sdk-remux.mkv"),
        media.directory.path().join("sdk-copy.mkv"),
    ];
    let sdk_plan = call!(
        stdio,
        "streams.clean.batch_plan",
        input(sdk_assets, &sdk_outputs, &intent, "reject_all"),
        json!({})
    );
    let submit_params = json!({"plan_id":sdk_plan["id"],"plan_hash":sdk_plan["hash"]});
    let submit_context = json!({"replay_scope":sdk_scope,"idempotency_key":"sdk-batch"});
    let accepted_sdk = sdk!(
        stdio,
        "batches.submit",
        submit_params.clone(),
        submit_context.clone()
    );
    assert_eq!(accepted_sdk["ok"], true, "{accepted_sdk}");
    let retry_sdk = sdk!(stdio, "batches.submit", submit_params, submit_context);
    assert_eq!(accepted_sdk["receipt_id"], retry_sdk["receipt_id"]);
    assert_eq!(accepted_sdk["result"], retry_sdk["result"]);
    let completed_sdk = finished!(stdio, accepted_sdk["result"]["batch_id"]);
    assert_eq!(completed_sdk["succeeded"], 2);
    assert_eq!(completed_sdk["media"], completed["result"]["media"]);
    assert_eq!(
        completed_sdk["companions"],
        completed["result"]["companions"]
    );
    assert_eq!(
        std::fs::read(second).unwrap(),
        std::fs::read(&sdk_outputs[1]).unwrap()
    );

    // A reviewed rejected candidate is retained and requires explicit continuation.
    let partial_outputs = [
        media.directory.path().join("partial.mkv"),
        media.directory.path().join("unsupported.mp4"),
    ];
    let rejected = cli
        .query(
            "streams.clean.batch_plan",
            input(assets, &partial_outputs, &intent, "reject_all"),
        )
        .await;
    assert!(
        rejected["items"][1]["error"]["code"].is_string(),
        "{rejected}"
    );
    let refusal = cli
        .mutation(
            scope,
            "rejected-batch",
            "batches.submit",
            json!({"plan_id":rejected["id"],"plan_hash":rejected["hash"]}),
        )
        .await;
    assert_eq!(refusal["ok"], false);
    assert_eq!(refusal["error"]["code"], "BATCH_REJECTED");
    let partial = cli
        .query(
            "streams.clean.batch_plan",
            input(assets, &partial_outputs, &intent, "continue_with_rejected"),
        )
        .await;
    let accepted_partial = cli
        .mutation(
            scope,
            "partial-batch",
            "batches.submit",
            json!({"plan_id":partial["id"],"plan_hash":partial["hash"]}),
        )
        .await;
    assert_eq!(accepted_partial["ok"], true, "{accepted_partial}");
    let (partial_result, status) = cli
        .human(&[
            "batches",
            "wait",
            accepted_partial["result"]["batch_id"].as_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 9, "{partial_result}");
    assert_eq!(partial_result["error"]["code"], "PARTIAL_BATCH_FAILURE");
    assert_eq!(partial_result["result"]["finished"], 2);
    assert_eq!(partial_result["result"]["succeeded"], 1);
    assert_eq!(partial_result["result"]["failed"], 1);
    assert_eq!(
        partial_result["result"]["successful_video_input_bytes"],
        std::fs::metadata(&media.source).unwrap().len().to_string()
    );
    assert!(partial_result["result"]["items"][1]["job_id"].is_null());
    assert!(!partial_outputs[1].exists());

    let folder_asset = |relative| {
        folder_entries
            .iter()
            .find(|entry| entry["relative_path"] == relative)
            .unwrap_or_else(|| panic!("Folder snapshot is missing {relative}"))["asset_id"]
            .clone()
    };
    let extract_outputs = [
        media.directory.path().join("extracted-video.mkv"),
        media.directory.path().join("extracted-audio.mkv"),
        media.directory.path().join("missing-audio.mkv"),
        media.directory.path().join("extracted-matroska-audio.mka"),
        media.directory.path().join("refused-picture.mka"),
    ];
    let extract_file = media.directory.path().join("extract-batch.json");
    let first_id = folder_asset("-first-فارسی.mkv");
    let second_id = folder_asset(second_relative);
    let extraction_input = json!({
        "items":[
            {"target":{"asset_id":first_id,"output":extract_outputs[0]},"selector":{"kind":"video","ordinal":1}},
            {"target":{"asset_id":first_id,"output":extract_outputs[1]},"selector":{"kind":"audio","ordinal":2}},
            {"target":{"asset_id":second_id,"output":extract_outputs[2]},"selector":{"kind":"audio","ordinal":2}},
            {"target":{"asset_id":first_id,"output":extract_outputs[3]},"selector":{"kind":"audio","ordinal":2}},
            {"target":{"asset_id":first_id,"output":extract_outputs[4]},"selector":{"kind":"video","ordinal":1}}
        ],
        "failure_policy":"continue_with_rejected"
    });
    std::fs::write(
        &extract_file,
        serde_json::to_vec(&extraction_input).unwrap(),
    )
    .unwrap();
    let (extraction, status) = cli
        .human(&[
            "streams",
            "extract-batch",
            "--file",
            extract_file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{extraction}");
    let extraction = &extraction["result"];
    assert_eq!(extraction["items"][0]["extraction"]["source_index"], 0);
    assert_eq!(extraction["items"][1]["extraction"]["source_index"], 2);
    assert_eq!(extraction["items"][2]["error"]["code"], "STREAM_NOT_FOUND");
    assert!(extraction["items"][2]["extraction"]["source_index"].is_null());
    assert_eq!(extraction["items"][3]["extraction"]["source_index"], 2);
    assert_eq!(
        extraction["items"][4]["error"]["code"],
        "INCOMPATIBLE_PRESERVATION"
    );
    let extract_submit = cli
        .mutation(
            scope,
            "extract-folder",
            "batches.submit",
            json!({"plan_id":extraction["id"],"plan_hash":extraction["hash"]}),
        )
        .await;
    assert_eq!(extract_submit["ok"], true, "{extract_submit}");
    let (extract_result, status) = cli
        .human(&[
            "batches",
            "wait",
            extract_submit["result"]["batch_id"].as_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 9, "{extract_result}");
    assert_eq!(extract_result["result"]["succeeded"], 3);
    assert_eq!(extract_result["result"]["failed"], 2);
    assert!(!extract_outputs[2].exists() && !extract_outputs[4].exists());
    let source_packets = packets(&media.bin, &media.source).await;
    for (index, original) in [(0, 0_u64), (1, 2), (3, 2)] {
        let output = &extract_outputs[index];
        let copied = packets(&media.bin, output).await;
        assert_eq!(copied.len(), 1);
        let mut expected = source_packets[&original].clone();
        for packet in &mut expected {
            packet["stream_index"] = 0.into();
        }
        assert_eq!(copied[&0], expected);
    }
    let sdk_extraction_input = json!({
        "items":[
            {"target":{"asset_id":sdk_assets[0]["id"],"output":media.directory.path().join("sdk-extracted-audio.mka")},
             "selector":{"kind":"audio","ordinal":2}},
            {"target":{"asset_id":sdk_assets[1]["id"],"output":media.directory.path().join("sdk-missing-audio.mkv")},
             "selector":{"kind":"audio","ordinal":2}}
        ],
        "failure_policy":"reject_all"
    });
    let sdk_extraction = call!(
        stdio,
        "streams.extract.batch_plan",
        sdk_extraction_input.clone(),
        json!({})
    );
    assert_eq!(sdk_extraction["items"][0]["extraction"]["source_index"], 2);
    assert_eq!(
        sdk_extraction["items"][1]["error"]["code"],
        "STREAM_NOT_FOUND"
    );
    let denied_extract = sdk!(
        stdio,
        "batches.submit",
        json!({"plan_id":sdk_extraction["id"],"plan_hash":sdk_extraction["hash"]}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"extract-reject-all"})
    );
    assert_eq!(denied_extract["error"]["code"], "BATCH_REJECTED");

    let mut skip_intent = intent.clone();
    skip_intent.audio_selection.selector = Selector::Languages {
        values: vec!["zzz".into()],
    };
    let skip_outputs = [
        media.directory.path().join("skip-a.mkv"),
        media.directory.path().join("skip-b.mkv"),
    ];
    let skip = call!(
        stdio,
        "streams.clean.batch_plan",
        input(sdk_assets, &skip_outputs, &skip_intent, "reject_all"),
        json!({})
    );
    assert!(
        skip["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["action"] == "skip")
    );
    let skip = call!(
        stdio,
        "batches.submit",
        json!({"plan_id":skip["id"],"plan_hash":skip["hash"]}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"skip-batch"})
    );
    let skipped = finished!(stdio, skip["batch_id"]);
    assert_eq!(skipped["skipped"], 2);
    assert_eq!(skipped["media"]["skipped_no_audio_match"], 2);
    assert_eq!(skipped["media"]["other_skipped"], 0);
    assert!(skipped["items"].as_array().unwrap().iter().all(|item| {
        item["cleanup_outcome"] == "skipped_no_audio_match" && item["output_bytes"].is_null()
    }));
    assert_eq!(skipped["succeeded"], 0);
    assert_eq!(skipped["successful_video_input_bytes"], "0");
    assert_eq!(skipped["successful_video_output_bytes"], "0");
    assert!(skip_outputs.iter().all(|path| !path.exists()));

    // Real publication coordination holds the first worker before the fence.
    // The second remains queued under the same serial utility scheduler.
    let cancel_outputs = [
        media.directory.path().join("cancel-a.mkv"),
        media.directory.path().join("cancel-b.mkv"),
    ];
    let stamp =
        nw_platform::files::DirectoryStamp::capture_resolved(media.directory.path()).unwrap();
    let claims = nw_platform::claims::DestinationClaims::try_acquire(vec![
        nw_platform::claims::Destination::reviewed(
            &cancel_outputs[0],
            &stamp.object_identity().unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    let cancel_plan = call!(
        stdio,
        "streams.clean.batch_plan",
        input(sdk_assets, &cancel_outputs, &fixture::rules(), "reject_all"),
        json!({})
    );
    let cancel_batch = call!(
        stdio,
        "batches.submit",
        json!({"plan_id":cancel_plan["id"],"plan_hash":cancel_plan["hash"]}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"cancel-batch"})
    );
    let cancellation = call!(
        stdio,
        "batches.cancel",
        json!({"id":cancel_batch["batch_id"]}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"cancel-members"})
    );
    assert!(
        cancellation["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["cancel_requested"] == true)
    );
    let cancelled = finished!(stdio, cancel_batch["batch_id"]);
    assert_eq!(cancelled["cancelled"], 2, "{cancelled}");
    assert_eq!(cancelled["succeeded"], 0);
    assert!(cancel_outputs.iter().all(|path| !path.exists()));
    assert!(
        cancelled["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["artifact_id"].is_null())
    );
    drop(claims);
    let page = call!(stdio, "batches.list", json!({"limit":1}), json!({}));
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert!(page["next_cursor"].is_string(), "{page}");
    let next = call!(
        stdio,
        "batches.list",
        json!({"limit":1,"cursor":page["next_cursor"]}),
        json!({})
    );
    assert_ne!(page["items"][0]["id"], next["items"][0]["id"]);
    ExplicitEvidence {
        intent,
        batch_id: batch_id.to_owned(),
        completed,
        original_packets,
        completed_sdk,
        cancelled,
        skipped,
        extract_submit,
        sdk_extraction_input,
        sdk_extraction,
    }
}
