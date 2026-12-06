//! Binary saves use the same captured response as the linked track export.
use super::*;

pub(super) fn saves_only_verified_documents_for_the_current_track() {
    const OMF: &[u8] =
        include_bytes!("../../../../../apps/numera-wiz/tests/fixtures/linked-audio.omf");
    // The separately exercised CLI round-trip supplies an actual AAF container.
    const AAF_RESPONSE_BYTES: &[u8] = b"bounded AAF adapter fixture";
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let original_source = json!({
        "target_url":"urn:numera:media:linked-track",
        "asset_id": SELECT_SOURCE,
        "stream_index": 0,
        "content_sha256": "b".repeat(64),
    });
    let result = |bytes: &[u8]| {
        json!({
            "project_id": PROJECT,
            "sequence_id": SELECT_SEQUENCE,
            "track_id": SELECT_TRACK,
            "revision": group.key.revision,
            "range": group.view.range,
            "sources": [original_source],
            "document_base64": STANDARD.encode(bytes),
            "document_sha256": nw_domain::projects::hash(bytes),
        })
    };
    let mut invalid = result(OMF);
    invalid["document_sha256"] = json!("0".repeat(64));
    app.submit_project_track_export(TrackExchange::Omf, &group, &ctx);
    let capture = port.complete(invalid);
    app.receive(&ctx);
    assert_eq!(capture.command.id, "interchange.omf.export");
    assert_eq!(capture.project.as_ref().unwrap().id, PROJECT);
    assert_eq!(capture.params["range"], json!(group.view.range));
    let mut invalid = result(OMF);
    invalid["track_id"] = json!(GROUP_OTHER_TRACK);
    app.submit_project_track_export(TrackExchange::Omf, &group, &ctx);
    port.complete(invalid);
    app.receive(&ctx);
    app.save_project_track_document(TrackExchange::Omf, &ctx);
    assert!(
        !app.projects
            .track_documents
            .contains_key(&TrackExchange::Omf)
    );
    assert!(port.inline_saves.lock().unwrap().is_empty());

    let mut wrong_capture = capture;
    wrong_capture.params["range"]["end"] = json!(Rational::new(9, 1).unwrap());
    assert!(
        app.accept_project_track_export(TrackExchange::Omf, &wrong_capture, result(OMF), None)
            .is_err()
    );
    for (format, suffix, bytes) in [
        (TrackExchange::Aaf, "aaf", AAF_RESPONSE_BYTES),
        (TrackExchange::Omf, "omf", OMF),
    ] {
        app.submit_project_track_export(format, &group, &ctx);
        let capture = port.complete(result(bytes));
        app.receive(&ctx);
        assert_eq!(capture.command.id, format!("interchange.{suffix}.export"));
        let accepted = &app.projects.track_documents[&format];
        assert_eq!(accepted.binary_sources_for_test(), json!([original_source]));
        app.save_project_track_document(format, &ctx);
        app.save_project_track_document(format, &ctx);
        let (document, reply) = port.inline_saves.lock().unwrap().pop().unwrap();
        assert!(port.inline_saves.lock().unwrap().is_empty());
        assert!(app.projects.track_documents[&format].saving());
        assert_eq!(document.filename, format!("timeline.{suffix}"));
        assert_eq!(document.bytes, bytes);
        assert_eq!(document.sha256, nw_domain::projects::hash(bytes));
        if format == TrackExchange::Aaf {
            reply(Err("Save cancelled".into()));
        } else {
            reply(Ok("verified-linked-track.omf".into()));
        }
        app.poll_project_track_document_saves();
        assert!(!app.projects.track_documents[&format].saving());
    }

    app.projects.advance().unwrap();
    app.save_project_track_document(TrackExchange::Omf, &ctx);
    assert!(app.projects.track_documents.is_empty());
    assert!(port.inline_saves.lock().unwrap().is_empty() && port.empty());
}
