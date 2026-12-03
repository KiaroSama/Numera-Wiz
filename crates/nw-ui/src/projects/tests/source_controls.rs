//! Source marks, labels, availability, timecode, relinking, and marker delivery.
use super::*;

pub(super) fn reverse_match_preserves_source_marks() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let mut asset = fixture_asset();
    asset.id = "00000000-0000-4000-8000-000000000057".into();
    asset.identity.sha256 = "f1".repeat(32);
    let input = nw_domain::projects::reverse_match::Input {
        sequence_id: nw_domain::projects::EntityId::parse(SELECT_SEQUENCE).unwrap(),
        track_id: nw_domain::projects::EntityId::parse(SELECT_TRACK).unwrap(),
        revision: Revision::parse("1").unwrap(),
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        stream_index: 7,
        frame_index: 2,
    };
    app.fixture_project_source_frame(&asset.id, 7, 2, &ctx);
    app.projects.asset = Some(Arc::new(asset));
    app.projects.stream = Some(7);
    app.projects.source_form = true;
    app.projects.forms.registered = true;
    app.projects.forms.asset_relative = true;
    app.projects.forms.source_start = forms::ExactForm::new("1", "4");
    app.projects.forms.source_end = forms::ExactForm::new("3", "4");
    let projected_clip = app.projects.group.as_ref().unwrap().viewport.items[1]
        .id
        .clone();
    let result = json!({"project_id":PROJECT,"selection":input,"clip_id":projected_clip,
        "source_pts":{"num":"1","den":"2"},"timeline_at":{"num":"61","den":"25"}});
    let mut unrelated = result.clone();
    unrelated["selection"]["frame_index"] = json!(3);
    let before = app.projects.forms.preview_at.value().unwrap();
    app.submit_project_reverse_match(input.clone(), &ctx);
    assert_eq!(port.complete(unrelated).params, json!(input));
    app.receive(&ctx);
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), before);
    assert!(app.projects.source_form && port.empty());

    app.submit_project_reverse_match(input, &ctx);
    let request = port.complete(result);
    assert_eq!(
        request.command.id,
        nw_domain::projects::reverse_match::COMMAND
    );
    assert_eq!(request.project.unwrap().id, PROJECT);
    app.receive(&ctx);
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::new(61, 25).unwrap()
    );
    assert_eq!(
        app.projects.forms.source_start.value().unwrap(),
        Rational::new(1, 4).unwrap()
    );
    assert_eq!(
        app.projects.forms.source_end.value().unwrap(),
        Rational::new(3, 4).unwrap()
    );
    assert!(app.projects.forms.asset_relative);
    assert!(!app.projects.source_form);
    let Some(Navigation::Open(view)) = &app.projects.navigation else {
        panic!("Reverse match must select the exact clip at its captured revision");
    };
    assert_eq!(view.clip.as_deref(), Some(projected_clip.as_str()));
    assert_eq!(view.revision.as_deref(), Some("1"));
}

pub(super) fn forward_match_uses_one_current_original() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let mut asset = fixture_asset();
    asset.id = "00000000-0000-4000-8000-000000000057".into();
    asset.identity.sha256 = "f1".repeat(32);
    let tick = Rational::new(1, 25).unwrap();
    let pts = Rational::new(9, 25).unwrap();
    let group = app.projects.group.as_mut().unwrap();
    let clip = group.clip.as_mut().unwrap();
    clip.source_range.start = pts;
    clip.source_range.end = pts.checked_add(tick).unwrap();
    let at = clip.sequence_start;
    group.source = Some(
        json!({"id":clip.source_id,"source_kind":"registered","media_kind":"video",
        "asset_id":asset.id,"content_sha256":asset.identity.sha256,"stream_index":7}),
    );
    let group = group.clone();
    app.set_project_playhead(at);
    let selection =
        json!({"sequence_id":group.view.sequence,"clip_id":group.view.clip,"revision":"1","at":at});
    let response = json!({"project_id":PROJECT,"selection":selection,"asset_id":asset.id,
        "source_sha256":asset.identity.sha256,"stream_index":7,"frame":{"frame_index":9,
        "time_base":tick,"source_pts":pts,"duration":tick}});
    app.request_match_frame(&ctx);
    let mut different = response.clone();
    different["selection"]["revision"] = json!("2");
    let request = port.complete(different);
    assert_eq!(
        request.command.id,
        nw_domain::projects::frame_match::COMMAND
    );
    assert_eq!(request.params, selection);
    assert!(request.project.unwrap().expected_revision.is_none());
    assert!(request.idempotency_key.is_none());
    app.receive(&ctx);
    assert!(port.empty() && !app.projects.source_form);
    app.request_match_frame(&ctx);
    port.complete(response.clone());
    app.receive(&ctx);
    app.set_project_playhead(at.checked_add(tick).unwrap());
    let inspect = port.complete(json!(asset));
    assert_eq!(inspect.command.id, "assets.inspect");
    app.receive(&ctx);
    assert!(port.empty() && !app.projects.source_form);
    app.set_project_playhead(at);
    app.request_match_frame(&ctx);
    port.complete(response);
    app.receive(&ctx);
    port.complete(json!(asset));
    app.receive(&ctx);
    assert!(!app.projects.source_form && app.projects.asset.is_none());
    let rgba = STANDARD.encode(vec![0u8; nw_domain::preview::RGBA_BYTES]);
    let preview = port.complete(json!({"asset_id":asset.id,"source_sha256":asset.identity.sha256,"stream_index":7,
        "frame":9,"width":nw_domain::preview::WIDTH,"height":nw_domain::preview::HEIGHT,"rgba_base64":rgba}));
    assert_eq!(preview.command.id, "media.preview_frame");
    assert_eq!(
        preview.params,
        json!({"asset_id":asset.id,"stream_index":7,"frame":9})
    );
    app.receive(&ctx);
    assert_eq!(app.displayed_source_frame(&asset.id, 7), Some(9));
    assert!(app.projects.source_form && app.projects.forms.registered);
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), at);
}

pub(super) fn explicit_labels_capture_exact_project_targets() {
    use nw_domain::projects::asset_labels::{LabelId, UPDATE};
    let (mut app, port, ctx) = group_selection_ready(2);
    let ids = app
        .projects
        .group
        .as_ref()
        .unwrap()
        .viewport
        .items
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    app.update_project_labels(ids.clone(), LabelId::Cerulean, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, UPDATE);
    assert_eq!(
        request.params,
        json!({"target_ids":ids,"label_id":"cerulean"})
    );
    let reference = request.project.as_ref().unwrap();
    assert_eq!(reference.id, PROJECT);
    assert_eq!(reference.expected_revision.as_deref(), Some("1"));
    assert!(app.projects.stale);
    reply(Err("Label acknowledgement was interrupted".into()));
    app.receive(&ctx);
    app.retry_pending(&ctx);
    let (retried, _) = port.pop();
    assert_eq!(retried.params, request.params);
    assert_eq!(retried.request_id, request.request_id);
    assert_eq!(retried.idempotency_key, request.idempotency_key);
    assert_eq!(retried.replay_scope, request.replay_scope);
}

pub(super) fn availability_accepts_only_the_explicit_source_order() {
    use nw_domain::projects::{EntityId, source_availability as model};
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let other = "00000000-0000-4000-8000-000000000057";
    let ids = [SELECT_SOURCE, other]
        .map(|id| EntityId::parse(id).unwrap())
        .to_vec();
    let selection = json!({"revision":"1","source_ids":ids});
    let result = json!({"project_id":PROJECT,"selection":selection,"items":[
        {"source_binding_id":SELECT_SOURCE,"status":"changed"},
        {"source_binding_id":other,"status":"missing"},
    ]});
    let mut reordered = result.clone();
    reordered["items"].as_array_mut().unwrap().reverse();
    app.submit_project_availability(&group, ids.clone(), &ctx);
    let request = port.complete(reordered);
    assert_eq!(request.command.id, model::COMMAND);
    assert_eq!(request.project.unwrap().id, PROJECT);
    assert_eq!(request.params, selection);
    app.receive(&ctx);
    assert!(app.projects.source_availability.report.is_none());
    app.submit_project_availability(&group, ids, &ctx);
    port.complete(result);
    app.receive(&ctx);
    let report = app.projects.source_availability.report.as_ref().unwrap();
    assert_eq!(report.items[0].status, model::Status::Changed);
    assert_eq!(report.items[1].status, model::Status::Missing);
    assert!(!app.projects.stale && port.empty());
}

pub(super) fn marker_csv_retains_verified_bytes_for_the_captured_sequence() {
    use nw_domain::projects::{ProjectId, marker_csv as model};
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let input = app.projects.marker_csv.request(&group).unwrap();
    let rate = group.sequence.as_ref().unwrap().settings.frame_rate;
    let export = model::export(
        ProjectId::parse(PROJECT).unwrap(),
        input.clone(),
        "Review",
        rate,
        Vec::new(),
    )
    .unwrap();
    let mut wrong = json!(export);
    wrong["document_sha256"] = json!("0".repeat(64));
    app.submit_project_marker_csv(&group, &input, &ctx);
    let request = port.complete(wrong);
    assert_eq!(request.command.id, model::COMMAND);
    assert_eq!(request.params, json!(input));
    app.receive(&ctx);
    assert!(app.projects.marker_csv.prepared.is_none());
    app.submit_project_marker_csv(&group, &input, &ctx);
    port.complete(json!(export));
    app.receive(&ctx);
    let prepared = app.projects.marker_csv.prepared.as_ref().unwrap();
    assert_eq!(prepared.document.filename, "markers.csv");
    assert_eq!(prepared.document.bytes, export.document.as_bytes());
    assert_eq!(prepared.document.sha256, export.document_sha256);
}

pub(super) fn original_timecode_rejects_another_physical_stream() {
    use nw_domain::projects::{EntityId, source_timecode as model};
    let (mut app, port, ctx) = group_selection_ready(2);
    let clip = app
        .projects
        .group
        .as_ref()
        .unwrap()
        .view
        .clip
        .clone()
        .unwrap();
    let asset = "00000000-0000-4000-8000-000000000057";
    let sha256 = "f1".repeat(32);
    let probe = "f2".repeat(32);
    let input = model::Input {
        clip_id: EntityId::parse(clip).unwrap(),
        revision: Revision::parse("1").unwrap(),
    };
    Arc::make_mut(app.projects.group.as_mut().unwrap()).source = Some(json!({
        "id":SELECT_SOURCE,"source_kind":"registered","asset_id":asset,"stream_index":7,
        "content_sha256":sha256,"probe_sha256":probe,"media_kind":"video"
    }));
    let result = json!({"project_id":PROJECT,"selection":input,"source_binding_id":SELECT_SOURCE,
        "asset_id":asset,"source_sha256":sha256,"probe_sha256":probe,"stream_index":7,
        "original":{"state":"missing"}});
    let mut wrong = result.clone();
    wrong["stream_index"] = json!(6);
    app.submit_project_source_timecode(input.clone(), &ctx);
    let request = port.complete(wrong);
    assert_eq!(request.command.id, model::COMMAND);
    assert_eq!(request.project.unwrap().id, PROJECT);
    assert_eq!(request.params, json!(input));
    app.receive(&ctx);
    assert!(app.projects.source_timecode.is_none() && !app.projects.stale);
    app.submit_project_source_timecode(input, &ctx);
    port.complete(result);
    app.receive(&ctx);
    assert_eq!(
        app.projects
            .source_timecode
            .as_ref()
            .unwrap()
            .report
            .stream_index,
        7
    );
    assert!(port.empty());
    let update = model::UpdateInput {
        source_binding_id: EntityId::parse(SELECT_SOURCE).unwrap(),
        asset_id: EntityId::parse(asset).unwrap(),
        change: model::Change::Set {
            origin: model::Origin::Timecode {
                value: "01:00:00:02".into(),
            },
            rate: Rational::new(25, 1).unwrap(),
            tape_name: None,
        },
    };
    app.update_project_source_timecode(update, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, model::UPDATE);
    assert_eq!(request.params["source_binding_id"], SELECT_SOURCE);
    assert_eq!(request.params["asset_id"], asset);
    assert_eq!(request.params["change"]["origin"]["value"], "01:00:00:02");
    assert_eq!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("1")
    );
    reply(Err("Timecode edit acknowledgement was interrupted".into()));
    app.receive(&ctx);
    app.retry_pending(&ctx);
    let (retry, _) = port.pop();
    assert_eq!(retry.params, request.params);
    assert_eq!(retry.idempotency_key, request.idempotency_key);
    assert_eq!(retry.replay_scope, request.replay_scope);
}

pub(super) fn verify_source_relink_controller() {
    use nw_domain::projects::relink as model;
    let (mut app, port, ctx) = group_selection_ready(2);
    let original = "00000000-0000-4000-8000-000000000051";
    let candidate = "00000000-0000-4000-8000-000000000052";
    let content = "ab".repeat(32);
    let probe = "cd".repeat(32);
    let proof = "ef".repeat(32);
    Arc::make_mut(app.projects.group.as_mut().unwrap()).source = Some(json!({
        "id":SELECT_SOURCE,"source_kind":"registered","asset_id":original,"stream_index":7,
        "content_sha256":content,"probe_sha256":probe,"media_kind":"video"
    }));
    app.projects.relink.candidate = candidate.into();
    let group = app.projects.group.clone().unwrap();
    app.review_project_relink(&group, SELECT_SOURCE, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, model::REVIEW);
    assert_eq!(
        request.params,
        json!({"source_id":SELECT_SOURCE,"candidate_asset_id":candidate,"revision":"1"})
    );
    assert!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .is_none()
    );
    let report = json!({"schema_version":1,"project_id":PROJECT,"revision":"1","source_id":SELECT_SOURCE,
        "original_asset_id":original,"candidate_asset_id":candidate,"stream_index":7,"media_kind":"video",
        "content_sha256":content,"probe_sha256":probe,"affected_clip_ids":[selected_clip_id(0)],"review_sha256":proof});
    let mut arbitrary = report.clone();
    arbitrary["revision"] = json!("0");
    assert!(
        app.accept_project_relink(arbitrary, &request, None)
            .is_err()
    );
    reply(Ok(Response::success(&request.request_id, report)));
    app.receive(&ctx);
    app.apply_project_relink(&ctx);
    let (request, _) = port.pop();
    assert_eq!(request.command.id, model::APPLY);
    assert_eq!(
        request.params,
        json!({"source_id":SELECT_SOURCE,"candidate_asset_id":candidate,"review_sha256":proof})
    );
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
}
