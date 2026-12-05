//! Project publication, request scope, pagination, and exact forms.
use super::*;

pub(super) fn filtered_bin_pages_keep_the_captured_query() {
    let (mut app, port, ctx) = ready();
    app.project_search_bin(Some("ÉDiT".into()), &ctx);
    assert_eq!(port.complete(catalog()).params["replace_snapshot"], TICKET);
    app.receive(&ctx);
    let new_ticket = "10000000-0000-4000-8000-000000000099";
    assert_eq!(
        port.complete(summary(new_ticket, "0")).params["revision"],
        "0"
    );
    app.receive(&ctx);
    let mut first = bin(new_ticket, "0");
    first["next_cursor"] = json!("bin-search-continuation");
    first["count_accuracy"] = json!("lower_bound");
    let request = port.complete(first);
    assert_eq!(request.params["query"], "ÉDiT");
    assert_eq!(request.params["bin_id"], BIN);
    app.receive(&ctx);
    assert!(app.project_ready());
    app.project_next_page(Phase::NextBin, &ctx);
    let next = port.complete(bin(new_ticket, "0"));
    assert_eq!(next.params["query"], "ÉDiT");
    assert_eq!(next.params["cursor"], "bin-search-continuation");
    assert_eq!(next.params["revision"], "0");
    app.receive(&ctx);
    assert!(app.project_ready());
    app.project_search_bin(None, &ctx);
    assert_eq!(
        port.complete(catalog()).params["replace_snapshot"],
        new_ticket
    );
    app.receive(&ctx);
    port.complete(summary(TICKET, "0"));
    app.receive(&ctx);
    assert!(
        port.complete(bin(TICKET, "0"))
            .params
            .get("query")
            .is_none()
    );
    app.receive(&ctx);
    assert!(app.project_ready() && app.projects.bin_query_input.is_empty());
}

pub(super) fn creation_and_terminal_denial() {
    let (mut app, port, ctx) = boot();
    app.enter_projects(&ctx);
    port.complete(catalog());
    app.receive(&ctx);
    app.projects.forms.project_name = "Captured name".into();
    app.create_project(&ctx);
    let captured = app.deferred.as_ref().unwrap().request.clone();
    assert_eq!(captured.params, json!({"name":"Captured name"}));
    assert!(captured.project.is_none() && captured.idempotency_key.is_some());
    app.projects.forms.project_name = "Later form name".into();
    port.complete(json!({"replay_scope":scope()}));
    app.receive(&ctx);
    let result = json!({"project_id":PROJECT,"root_bin_id":BIN,"revision":"0","created":{}});
    let (sent, reply) = port.pop();
    contradictory_acceptance(&sent, reply, result.clone());
    app.receive(&ctx);
    assert!(app.projects.acceptance.is_none() && app.projects.group.is_none() && port.empty());
    assert!(
        app.error
            .as_ref()
            .unwrap()
            .contains("also reports an error")
    );
    app.retry_pending(&ctx);
    let created = port.accept(result);
    assert_eq!(
        serde_json::to_vec(&created).unwrap(),
        serde_json::to_vec(&sent).unwrap()
    );
    app.receive(&ctx);
    assert_eq!(created.params, captured.params);
    assert_eq!(created.request_id, captured.request_id);
    assert_eq!(created.command.id, "projects.create");
    assert!(
        app.projects.group.is_none(),
        "Acceptance cannot publish project panes"
    );
    port.complete(catalog());
    app.receive(&ctx);
    port.complete(summary(TICKET, "0"));
    app.receive(&ctx);
    port.complete(bin(TICKET, "0"));
    app.receive(&ctx);
    assert!(app.project_ready());
    app.project_navigate(Navigation::Catalog, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.params["replace_snapshot"], TICKET);
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new("PERMISSION_DENIED", "Catalog permission revoked"),
    )));
    app.receive(&ctx);
    assert!(app.pending.is_none() && app.projects.stale && app.projects.terminal_failure);
    app.leave_projects(&ctx);
    assert!(!app.projects.active && app.projects.handles.len() == 1 && port.empty());
    assert!(app.status.contains("unconfirmed"));
}

pub(super) fn captured_scope_and_retry() {
    let (mut app, port, ctx) = ready();
    let params = json!({"clip_ids":[BIN],"delta":{"num":"2","den":"1"},"collision":"reject","link_policy":"expand"});
    app.mutate_project("clips.move", params.clone(), &ctx);
    let captured = app.deferred.as_ref().unwrap().request.clone();
    assert_eq!(
        captured
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("0")
    );
    assert!(captured.idempotency_key.is_some());
    // Simulate a newer local observation while bootstrap is delayed. The intent
    // must not reread it; the canonical stale response remains authoritative.
    Arc::make_mut(app.projects.group.as_mut().unwrap())
        .key
        .revision = "9".into();
    let bootstrap = port.complete(json!({"replay_scope":scope()}));
    assert_eq!(bootstrap.command.id, "access.replay_scope.create");
    assert_ne!(bootstrap.request_id, captured.request_id);
    app.receive(&ctx);
    let (sent, reply) = port.pop();
    let mut expected = captured;
    expected.replay_scope = Some(scope());
    assert_eq!(
        serde_json::to_vec(&sent).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
    reply(Err("Connection lost after send".into()));
    app.receive(&ctx);
    let pending_bytes = serde_json::to_vec(&app.pending.as_ref().unwrap().request).unwrap();
    app.project_navigate(Navigation::Cleanup, &ctx);
    app.project_navigate(Navigation::Open(Box::new(View::new(PROJECT.into()))), &ctx);
    app.mutate_project("history.redo", json!({}), &ctx);
    assert!(app.projects.active && port.empty());
    app.retry_pending(&ctx);
    let (retry, reply) = port.pop();
    assert_eq!(serde_json::to_vec(&retry).unwrap(), pending_bytes);
    assert_eq!(retry.params, params);
    assert_eq!(
        retry.project.as_ref().unwrap().expected_revision.as_deref(),
        Some("0")
    );
    contradictory_acceptance(
        &retry,
        reply,
        json!({"project_id":PROJECT,"revision":"1","created":{}}),
    );
    app.receive(&ctx);
    assert!(app.projects.acceptance.is_none() && port.empty());
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "9");
    assert!(
        app.error
            .as_ref()
            .unwrap()
            .contains("also reports an error")
    );
    app.retry_pending(&ctx);
    let (retry, reply) = port.pop();
    assert_eq!(serde_json::to_vec(&retry).unwrap(), pending_bytes);
    reply(Ok(Response::error(
        &retry.request_id,
        nw_domain::DomainError::new("STALE_REVISION", "External edit committed"),
    )));
    app.receive(&ctx);
    assert!(app.pending.is_none() && app.projects.stale && port.empty());
    assert!(app.error.as_ref().unwrap().contains("STALE_REVISION"));
    app.project_navigate(Navigation::Cleanup, &ctx);
    assert!(
        !app.projects.active,
        "Canonical terminal failure permits explicit Cleanup"
    );
    assert_eq!(
        app.projects.handles.len(),
        1,
        "Cleanup cannot claim unconfirmed retirement"
    );
}

fn contradictory_acceptance(request: &Request, reply: Reply, result: Value) {
    let mut response = Response::success(&request.request_id, result);
    response.receipt_id = Some(JOB_RECEIPT.into());
    response.error = Response::error(
        &request.request_id,
        nw_domain::DomainError::new("INTERNAL", "Contradictory acknowledgement"),
    )
    .error;
    reply(Ok(response));
}

pub(super) fn malformed_scope_retains_intent() {
    for invalid in [
        json!({}),
        json!({"replay_scope":12}),
        json!({"replay_scope":""}),
        json!({"replay_scope":"not-a-token"}),
        json!({"replay_scope":"x".repeat(2049)}),
        json!({"replay_scope":format!("AA.{}B","A".repeat(42))}),
    ] {
        let (mut app, port, ctx) = ready();
        app.mutate_project("history.undo", json!({}), &ctx);
        let deferred = serde_json::to_vec(&app.deferred.as_ref().unwrap().request).unwrap();
        let bootstrap = port.complete(invalid);
        app.receive(&ctx);
        assert!(port.empty() && !app.waiting && app.pending.is_some());
        assert!(app.scope.is_none());
        assert_eq!(
            serde_json::to_vec(&app.deferred.as_ref().unwrap().request).unwrap(),
            deferred
        );
        assert_eq!(
            app.pending.as_ref().unwrap().request.request_id,
            bootstrap.request_id
        );
        app.project_navigate(Navigation::Cleanup, &ctx);
        assert!(app.projects.active && port.empty());
        app.retry_pending(&ctx);
        assert_eq!(
            port.complete(json!({"replay_scope":scope()})).request_id,
            bootstrap.request_id
        );
        app.receive(&ctx);
        let (write, reply) = port.pop();
        assert_eq!(write.command.id, "history.undo");
        assert_eq!(
            write.project.as_ref().unwrap().expected_revision.as_deref(),
            Some("0")
        );
        reply(Ok(Response::error(
            &write.request_id,
            nw_domain::DomainError::new("NOTHING_TO_UNDO", "Fixture"),
        )));
        app.receive(&ctx);
        assert!(app.pending.is_none() && app.deferred.is_none());
    }
}

pub(super) fn coherent_load_and_retirement() {
    let (mut app, port, ctx) = ready();
    app.project_refresh(&ctx);
    let retirement = port.complete(catalog());
    assert_eq!(
        retirement.params,
        json!({"limit":64,"replace_snapshot":TICKET})
    );
    app.receive(&ctx);
    let fresh = "10000000-0000-4000-8000-000000000004";
    let summary_request = port.complete(summary(fresh, "1"));
    app.receive(&ctx);
    assert!(app.projects.stale);
    assert_eq!(
        app.projects.group.as_ref().unwrap().key.revision,
        "0",
        "No partial group publication"
    );
    assert_eq!(app.projects.handles.len(), 1);
    let pending_id = app.pending.as_ref().unwrap().request.request_id.clone();
    *app.inbox.lock().unwrap() = Some(crate::Received {
        request_id: Some(summary_request.request_id.clone()),
        action: Action::Project(ProjectAction {
            generation: 0,
            phase: Phase::Summary,
        }),
        response: Ok(Response::success(
            &summary_request.request_id,
            summary(fresh, "9"),
        )),
    });
    app.receive(&ctx);
    assert!(app.waiting);
    assert_eq!(app.pending.as_ref().unwrap().request.request_id, pending_id);
    port.complete(bin(fresh, "2"));
    app.receive(&ctx);
    assert!(app.projects.stale && app.projects.staging.is_none());
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "0");
    assert_eq!(
        app.projects.handles[0].id, fresh,
        "Later load failure retains its first summary handle"
    );
    // A protocol group failure permits an explicit retirement retry.
    app.project_navigate(Navigation::Catalog, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.params["replace_snapshot"], fresh);
    reply(Err("Unknown retirement acknowledgement".into()));
    app.receive(&ctx);
    app.project_navigate(Navigation::Cleanup, &ctx);
    assert!(app.projects.active && app.projects.navigation.is_some());
    app.retry_pending(&ctx);
    let retry = port.complete(catalog());
    assert_eq!(
        serde_json::to_vec(&retry).unwrap(),
        serde_json::to_vec(&request).unwrap()
    );
    app.receive(&ctx);
    assert!(app.projects.handles.is_empty() && app.projects.group.is_none());
    assert!(app.projects.active && port.empty());
    app.project_navigate(Navigation::Cleanup, &ctx);
    port.complete(catalog());
    app.receive(&ctx);
    assert!(!app.projects.active);
}

pub(super) fn changed_ticket_is_tracked() {
    let (mut app, port, ctx) = ready();
    let first = "30000000-0000-4000-8000-000000000001";
    let second = "30000000-0000-4000-8000-000000000002";
    app.project_refresh(&ctx);
    port.complete(catalog());
    app.receive(&ctx);
    port.complete(summary(first, "0"));
    app.receive(&ctx);
    port.complete(bin(second, "0"));
    app.receive(&ctx);
    assert!(app.projects.stale && app.projects.staging.is_none());
    assert_eq!(app.projects.group.as_ref().unwrap().key.snapshot, TICKET);
    assert_eq!(
        app.projects.handles.len(),
        2,
        "A later acknowledged replacement ticket must not be abandoned"
    );
    app.project_navigate(Navigation::Catalog, &ctx);
    assert_eq!(port.complete(catalog()).params["replace_snapshot"], first);
    app.receive(&ctx);
    assert_eq!(port.complete(catalog()).params["replace_snapshot"], second);
    app.receive(&ctx);
    assert!(app.projects.handles.is_empty() && app.projects.group.is_none() && port.empty());
}

pub(super) fn expired_staged_publication() {
    for prune_before_reply in [false, true] {
        let (mut app, port, ctx) = ready();
        let ticket = "30000000-0000-4000-8000-000000000003";
        app.project_refresh(&ctx);
        port.complete(catalog());
        app.receive(&ctx);
        port.complete(summary(ticket, "1"));
        app.receive(&ctx);
        let expired = Instant::now() - Duration::from_secs(31);
        app.projects.handles[0].first_seen = expired;
        app.projects
            .staging
            .as_mut()
            .unwrap()
            .group
            .as_mut()
            .unwrap()
            .key
            .first_seen = expired;
        if prune_before_reply {
            app.projects.prune_handles();
        }
        port.complete(bin(ticket, "1"));
        app.receive(&ctx);
        app.projects.prune_handles();
        assert!(
            app.projects.stale && app.projects.staging.is_none() && app.projects.handles.is_empty()
        );
        assert_eq!(
            app.projects.group.as_ref().unwrap().key.revision,
            "0",
            "An expired staged group must not replace the last coherent view or renew a pruned lease"
        );
        assert!(app.pending.is_none() && port.empty());
    }
}

fn sequence_summary(ticket: &str, revision: &str, entities: usize) -> Value {
    let mut value = summary(ticket, revision);
    value["entity_count"] = json!(entities);
    value["sequence_count"] = json!(1);
    value
}

pub(super) fn full_projection_and_exact_forms() {
    const SEQUENCE: &str = "20000000-0000-4000-8000-000000000001";
    const TRACK: &str = "20000000-0000-4000-8000-000000000002";
    const CLIP: &str = "20000000-0000-4000-8000-000000000003";
    const SOURCE: &str = "20000000-0000-4000-8000-000000000004";
    let (mut app, port, ctx) = ready();
    app.scope = Some(scope());
    let rate = Rational::new(30000, 1001).unwrap();
    let step = |num, den, frames| forms::ExactForm::new(num, den).stepped_frame(rate, frames);
    assert_eq!(
        step("0", "1", 1).unwrap(),
        Rational::new(1001, 30000).unwrap()
    );
    assert_eq!(
        step("1001", "30000", 1).unwrap(),
        Rational::new(1001, 15000).unwrap()
    );
    assert_eq!(step("1001", "30000", -1).unwrap(), Rational::ZERO);
    assert!(step("0", "1", -1).is_err());
    assert!(step("1", "30000", 1).is_err());
    let defaults = app.projects.forms.sequence().unwrap();
    assert!(defaults["settings"].get("composition").is_none());
    app.projects.forms.straight_alpha = true;
    assert_eq!(
        app.projects.forms.sequence().unwrap()["settings"]["composition"],
        "encoded_rgb8_straight_source_over_v1",
    );
    app.projects.forms.straight_alpha = false;
    assert_eq!(
        defaults["settings"]["frame_rate"],
        json!({"num":"25","den":"1"})
    );
    assert!(
        defaults["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|track| track["kind"] == "audio")
    );
    app.projects.forms.video_tracks = "Video".into();
    app.projects.forms.audio_tracks.clear();
    let sequence = app.projects.forms.sequence().unwrap();
    app.mutate_project("sequences.create", sequence.clone(), &ctx);
    let accepted = port
        .accept(json!({"project_id":PROJECT,"revision":"1","created":{"sequence_id":SEQUENCE}}));
    app.receive(&ctx);
    assert_eq!(
        accepted.project.unwrap().expected_revision.as_deref(),
        Some("0")
    );
    assert_eq!(
        app.projects.group.as_ref().unwrap().key.revision,
        "0",
        "Acceptance is not geometry authority"
    );
    port.complete(catalog());
    app.receive(&ctx);
    let ticket = "20000000-0000-4000-8000-000000000005";
    port.complete(sequence_summary(ticket, "1", 3));
    app.receive(&ctx);
    port.complete(projection(ticket,"1","bin_page",json!({"items":[{"id":SEQUENCE,"kind":"sequence","name":"Sequence"}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    port.complete(projection(ticket,"1","entity",json!({"entity":{"id":SEQUENCE,"kind":"sequence","settings":sequence["settings"],"track_count":1,"locked":false}})));
    app.receive(&ctx);
    port.complete(projection(ticket,"1","track_page",json!({"items":[{"id":TRACK,"kind":"video","name":"Video","order":0,"clip_count":0}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    port.complete(projection(ticket,"1","entity",json!({"entity":{"id":TRACK,"kind":"video","sequence_id":SEQUENCE,"order":0,"grid":{"num":"25","den":"1"},"clip_count":0,"locked":false}})));
    app.receive(&ctx);
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "0");
    port.complete(projection(
        ticket,
        "1",
        "viewport",
        json!({"items":[],"next_cursor":null,"total_count":0,"count_accuracy":"exact"}),
    ));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap().clone();
    assert_eq!(group.key.revision, "1");
    assert_eq!(
        group.track.as_ref().unwrap().grid,
        Rational::new(25, 1).unwrap()
    );
    app.projects.source_form = true;
    for (selection, key, value) in [
        (
            json!({"path":"/approved/media.mkv"}),
            "path",
            "/approved/media.mkv",
        ),
        (json!({"upload_id":TICKET}), "upload_id", TICKET),
    ] {
        app.choose_project_import_media(&ctx);
        assert!(app.waiting);
        let intake = port
            .intake
            .lock()
            .unwrap()
            .take()
            .expect("Captured media chooser");
        intake(Ok(Response::success("intake", selection)));
        app.receive(&ctx);
        assert!(!app.waiting);
        let params = app.project_import_place_params().unwrap();
        assert_eq!(params["media"][key], value);
        assert_eq!(params["sequence_id"], SEQUENCE);
        assert_eq!(params["track_id"], TRACK);
        assert_eq!(params["source_range"]["end"], json!({"num":"4","den":"1"}));
        assert!(
            port.empty(),
            "Picker must leave registration to the atomic edit"
        );
    }
    app.projects.source_form = false;
    app.request_project_through_edits(&ctx).unwrap();
    let (request, reply) = port.pop();
    assert_eq!(
        request.command.id,
        nw_domain::projects::through_edits::COMMAND
    );
    assert_eq!(request.params["sequence_id"], SEQUENCE);
    assert_eq!(request.params["track_id"], TRACK);
    assert_eq!(request.params["revision"], "1");
    let response = json!({"project_id":PROJECT,"selection":request.params,"candidates":[]});
    reply(Ok(Response::success(&request.request_id, response.clone())));
    app.receive(&ctx);
    assert!(app.projects.through_edits.is_some());
    let mut stale_response = response;
    stale_response["selection"]["revision"] = json!("2");
    assert!(
        app.accept_project_through_edits(stale_response, &request, None)
            .is_err()
    );
    use nw_domain::projects::captions as caption_model;
    app.load_project_captions(&ctx).unwrap();
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, caption_model::EXPORT);
    assert_eq!(
        request.params,
        json!({"sequence_id":SEQUENCE,"revision":"1"})
    );
    let input = nw_domain::commands::parse(request.params.clone()).unwrap();
    let captions = caption_model::parse_srt(
        "fa-IR",
        "1\n00:00:01,234 --> 00:00:05,678\n<b>سلام &amp; 日本</b>\nnext --> literal\n",
    )
    .unwrap();
    let sidecar = caption_model::Sidecar::from_track(
        nw_domain::projects::ProjectId::parse(PROJECT).unwrap(),
        input,
        &captions,
    )
    .unwrap();
    let response = serde_json::to_value(sidecar).unwrap();
    reply(Ok(Response::success(&request.request_id, response.clone())));
    app.receive(&ctx);
    assert!(app.projects.captions.is_some());
    let mut wrong_digest = response;
    wrong_digest["document_sha256"] = json!("changed");
    assert!(
        app.accept_project_captions(wrong_digest, &request, None)
            .is_err()
    );
    app.load_project_caption_vtt(&ctx).unwrap();
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, caption_model::EXPORT_VTT);
    assert_eq!(
        request.params,
        json!({"sequence_id":SEQUENCE,"revision":"1"})
    );
    let vtt = caption_model::Sidecar::from_vtt_track(
        nw_domain::projects::ProjectId::parse(PROJECT).unwrap(),
        nw_domain::commands::parse(request.params.clone()).unwrap(),
        &captions,
    )
    .unwrap();
    let expected_vtt = concat!(
        "WEBVTT\n\n",
        "00:00:01.234 --> 00:00:05.678\n",
        "&lt;b&gt;سلام &amp;amp; 日本&lt;/b&gt;\nnext --&gt; literal\n\n"
    );
    assert_eq!(vtt.document, expected_vtt);
    let mut tampered = vtt.clone();
    tampered.document = tampered.document.replace("&lt;b&gt;", "<b>");
    tampered.document_sha256 = nw_domain::projects::hash(tampered.document.as_bytes());
    assert!(tampered.verify_vtt().is_err());
    let result = serde_json::to_value(vtt).unwrap();
    let document = nw_domain::download::inline_document(caption_model::EXPORT_VTT, &result)
        .unwrap()
        .unwrap();
    assert_eq!(document.filename, "captions.vtt");
    assert_eq!(document.bytes, expected_vtt.as_bytes());
    let mut wrong_revision = result.clone();
    wrong_revision["revision"] = json!("2");
    assert!(
        app.accept_project_captions(wrong_revision, &request, None)
            .is_err()
    );
    reply(Ok(Response::success(&request.request_id, result)));
    app.receive(&ctx);
    assert!(app.projects.captions.is_some());
    let params = app.projects.forms.place(&group, None, None).unwrap();
    assert_eq!(params["source"]["duration"], json!({"num":"4","den":"1"}));
    assert_eq!(
        params["source_range"],
        json!({"start":{"num":"0","den":"1"},"end":{"num":"4","den":"1"}})
    );
    app.mutate_project("clips.place", params, &ctx);
    port.accept(json!({"project_id":PROJECT,"revision":"2","created":{"clip_ids":[CLIP],"source_id":SOURCE}}));
    app.receive(&ctx);
    assert!(app.projects.through_edits.is_none());
    port.complete(catalog());
    app.receive(&ctx);
    let ticket = "20000000-0000-4000-8000-000000000006";
    port.complete(sequence_summary(ticket, "2", 5));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","bin_page",json!({"items":[{"id":SEQUENCE,"kind":"sequence","name":"Sequence"}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","entity",json!({"entity":{"id":SEQUENCE,"kind":"sequence","settings":sequence["settings"],"track_count":1,"locked":false}})));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","track_page",json!({"items":[{"id":TRACK,"kind":"video","name":"Video","order":0,"clip_count":1}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","entity",json!({"entity":{"id":TRACK,"kind":"video","sequence_id":SEQUENCE,"order":0,"grid":{"num":"25","den":"1"},"clip_count":1,"locked":false}})));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","viewport",json!({"items":[{"id":CLIP,"track_id":TRACK,"source_id":SOURCE,"sequence_start":{"num":"0","den":"1"},"duration":{"num":"4","den":"1"}}],"next_cursor":"same-query-next","total_count":1,"count_accuracy":"lower_bound"})));
    app.receive(&ctx);
    port.complete(projection(ticket,"2","entity",json!({"entity":{"id":CLIP,"kind":"clip","sequence_id":SEQUENCE,"track_id":TRACK,"source_id":SOURCE,"occurrence_id":CLIP,"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"4","den":"1"}},"sequence_start":{"num":"0","den":"1"},"duration":{"num":"4","den":"1"},"rate":{"num":"1","den":"1"},"link_group_id":null,"locked":false}})));
    app.receive(&ctx);
    assert_eq!(
        app.projects.group.as_ref().unwrap().key.revision,
        "1",
        "Selected source must agree before publication"
    );
    port.complete(projection(ticket,"2","entity",json!({"entity":{"id":SOURCE,"kind":"source_binding","source_kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":{"num":"4","den":"1"}}})));
    app.receive(&ctx);
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "2");
    assert_eq!(app.projects.handles[0].bindings.len(), 8);
    app.projects.forms.registered = true;
    let registered = app
        .projects
        .forms
        .place(
            app.projects.group.as_ref().unwrap(),
            Some(&fixture_asset()),
            Some(7),
        )
        .unwrap();
    assert_eq!(
        registered["source"],
        json!({"kind":"registered","asset_id":"registered-fixture","stream_index":7})
    );
    assert!(registered.get("source_clock").is_none());
    app.projects.forms.asset_relative = true;
    let relative = app
        .projects
        .forms
        .place(
            app.projects.group.as_ref().unwrap(),
            Some(&fixture_asset()),
            Some(7),
        )
        .unwrap();
    assert_eq!(relative["source_clock"], "asset_relative");
    assert_eq!(relative["source_range"], registered["source_range"]);
    app.project_next_page(Phase::NextViewport, &ctx);
    assert_eq!(
        app.projects.handles[0].bindings.len(),
        8,
        "Cursor continuation must reuse its binding"
    );
    port.complete(projection(
        ticket,
        "2",
        "viewport",
        json!({"items":[],"next_cursor":null,"total_count":1,"count_accuracy":"exact"}),
    ));
    app.receive(&ctx);
    assert!(app.projects.group.as_ref().unwrap().clip.is_none());
    assert!(app.pending.is_none() && port.empty());
}

pub(super) fn bounded_handle_tracking() {
    let (mut app, port, ctx) = boot();
    app.projects.active = true;
    for index in 0..4 {
        app.projects
            .remember_ticket(&format!("ticket-{index}"), PROJECT)
            .unwrap();
    }
    let first_seen = app.projects.handles[0].first_seen;
    app.projects.remember_ticket("ticket-0", PROJECT).unwrap();
    assert_eq!(app.projects.handles.len(), 4);
    assert_eq!(app.projects.handles[0].first_seen, first_seen);
    assert!(app.projects.remember_ticket("ticket-4", PROJECT).is_err());
    app.project_navigate(Navigation::Open(Box::new(View::new(PROJECT.into()))), &ctx);
    assert!(
        port.empty(),
        "Full unconfirmed metadata blocks more project opens"
    );
    app.projects.terminal_failure = true;
    app.project_navigate(Navigation::Cleanup, &ctx);
    assert!(!app.projects.active && app.projects.handles.len() == 4);
    for handle in &mut app.projects.handles {
        handle.first_seen = Instant::now() - Duration::from_secs(31);
    }
    app.projects.prune_handles();
    assert!(
        app.projects.handles.is_empty() && port.empty(),
        "Local expiry is bookkeeping, never an edit or release bypass"
    );
}
