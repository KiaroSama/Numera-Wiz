//! Existing compatibility and zero-delta project regressions.
use super::*;

pub(super) async fn compatibility_and_zero_delta() {
    let mut conformance = crate::project_schema_batch(
        4,
        &[
            1, 2, 3, 4, 5, 6, 10, 11, 12, 13, 14, 15, 16, 17, 18, 30, 31, 40, 41,
        ],
    );
    let mut failures = Vec::new();
    for (case, affected, independent, global_block) in [
        ("known_source_unknown_role", 0, 3, true),
        ("known_source_unknown_scope", 0, 3, true),
        ("known_source_unknown_envelope", 0, 3, true),
        ("missing_semantic_input", 0, 3, false),
        ("missing_source_reference", 0, 3, false),
        ("missing_ownership_reference", 0, 3, false),
        ("unknown_track_scope", 1, 3, false),
        ("unknown_sequence_scope", 2, 3, false),
        ("unknown_entity_scope", 0, 1, false),
    ] {
        let fixture = Fixture::new().await;
        let root = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .header()
            .root_bin_id
            .clone();
        let mut entity = if case.starts_with("known_source") {
            fixture.entity(&fixture.sources[0])
        } else if case.starts_with("missing_") {
            fixture.entity(&fixture.clips[0])
        } else {
            EntityEnvelope::new(
                &fixture.project,
                EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
                "future_effect",
                Some(fixture.clips[0].clone()),
                "Retained future effect".into(),
                &json!({"future":true}),
            )
            .unwrap()
        };
        match case {
            "known_source_unknown_role" => entity.references.push(EntityReference {
                role: "future_required_role".into(),
                target: root,
            }),
            "known_source_unknown_scope" => entity.semantic_scope = "future_scope".into(),
            "known_source_unknown_envelope" => entity.envelope_version = 2,
            "missing_semantic_input"
            | "missing_source_reference"
            | "missing_ownership_reference" => entity.references.push(EntityReference {
                role: match case {
                    "missing_source_reference" => "source",
                    "missing_ownership_reference" => "ownership",
                    _ => "semantic_input",
                }
                .into(),
                target: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
            }),
            _ => {
                entity.semantic_scope = match case {
                    "unknown_track_scope" => "track",
                    "unknown_sequence_scope" => "sequence",
                    _ => "entity",
                }
                .into();
                entity.references.push(EntityReference {
                    role: "semantic_input".into(),
                    target: fixture.clips[0].clone(),
                });
            }
        }
        let unknown_id = entity.id.clone();
        fixture.install_future_envelope(entity);
        fixture
            .expect_blocked(affected, &format!("{case}-affected"), &mut failures)
            .await;
        let opaque_before = fixture.raw(&unknown_id);
        if global_block {
            fixture
                .expect_blocked(independent, &format!("{case}-global"), &mut failures)
                .await;
        } else {
            let request = fixture.move_request(independent, 1, &format!("{case}-independent"));
            let response = fixture
                .service
                .dispatch(fixture.context.clone(), request)
                .await;
            if !response.ok || fixture.raw(&unknown_id) != opaque_before {
                failures.push(format!(
                    "{case}: independent branch failed or rewrote opaque bytes: {:?}",
                    response.error
                ));
            }
        }
        let case_id = match case {
            "known_source_unknown_role" => 10,
            "known_source_unknown_scope" => 11,
            "known_source_unknown_envelope" => 12,
            "missing_semantic_input" => 13,
            "missing_source_reference" => 14,
            "missing_ownership_reference" => 15,
            "unknown_track_scope" => 16,
            "unknown_sequence_scope" => 17,
            "unknown_entity_scope" => 18,
            _ => unreachable!("SCHEMA_FIXED_COMPATIBILITY_CASE"),
        };
        let mut request = Request::query(
            "projects.inspect",
            json!({"projection":"entity","entity_id":unknown_id}),
        );
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        let projected = fixture
            .service
            .dispatch(fixture.context.clone(), request)
            .await;
        conformance.observe(case_id, "projects.inspect", &projected);
        if case == "known_source_unknown_role" || case == "known_source_unknown_scope" {
            assert!(
                projected.result.as_ref().unwrap()["entity"]
                    .get("payload_json")
                    .is_none(),
                "SCHEMA_KNOWN_CODEC_STAYS_TYPED"
            );
        }
    }
    // A fresh and an undo-restored clip are separate fixtures so one regression cannot mask the other.
    for restored in [false, true] {
        let fixture = Fixture::new().await;
        let original = fixture.raw(&fixture.clips[0]);
        if restored {
            let moved = fixture
                .service
                .dispatch(
                    fixture.context.clone(),
                    fixture.move_request(0, 1, "nonzero-before-undo"),
                )
                .await;
            conformance.observe(5, "clips.move", &moved);
            assert!(moved.ok, "{:?}", moved.error);
            let undo = fixture.request("history.undo", "restore-original-bytes", json!({}));
            let undone = fixture
                .service
                .dispatch(fixture.context.clone(), undo)
                .await;
            conformance.observe(6, "history.undo", &undone);
            assert!(undone.ok, "{:?}", undone.error);
            assert_eq!(fixture.raw(&fixture.clips[0]), original);
            assert!(
                fixture
                    .service
                    .store
                    .project_read(fixture.project.as_str())
                    .unwrap()
                    .history()
                    .unwrap()
                    .summary()["can_redo"]
                    .as_bool()
                    .unwrap()
            );
        }
        let before = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .header_raw()
            .to_owned();
        let history_before = fixture.history_hash();
        let request = fixture.move_request(
            0,
            0,
            if restored {
                "restored-zero"
            } else {
                "fresh-zero"
            },
        );
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request.clone())
            .await;
        let retry = fixture
            .service
            .dispatch(fixture.context.clone(), request)
            .await;
        conformance.observe(if restored { 3 } else { 1 }, "clips.move", &response);
        conformance.observe(if restored { 4 } else { 2 }, "clips.move", &retry);
        let unchanged = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .header_raw()
            == before
            && fixture.raw(&fixture.clips[0]) == original
            && fixture.history_hash() == history_before;
        let no_change = response
            .result
            .as_ref()
            .is_some_and(|v| v["no_change"] == true && v["changed_ids"] == json!([]));
        let replayed = response.receipt_id.is_some()
            && response.receipt_id == retry.receipt_id
            && response.result == retry.result;
        if !response.ok || !no_change || !unchanged || !replayed {
            failures.push(format!("zero_delta restored={restored}: ok={}, no_change={no_change}, unchanged={unchanged}, replayed={replayed}",response.ok));
        }
    }
    assert!(
        failures.is_empty(),
        "I2/I4 project regression failures: {failures:#?}"
    );
    // Unsupported sequence codec remains a real opaque public sequence projection.
    let fixture = Fixture::new().await;
    let clip: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let mut sequence = fixture.entity(&clip.sequence_id);
    sequence.kind_version = 2;
    fixture.install_future_envelope(sequence);
    let mut ticket = Value::Null;
    for (case, command, params) in [
        (
            30,
            "projects.inspect",
            json!({"projection":"entity","entity_id":clip.sequence_id}),
        ),
        (
            31,
            "sequences.inspect",
            json!({"projection":"entity","sequence_id":clip.sequence_id}),
        ),
    ] {
        let mut params = params;
        if !ticket.is_null() {
            params["replace_snapshot"] = ticket;
        }
        let mut request = Request::query(command, params);
        request.project = Some(ProjectRef {
            id: fixture.project.to_string(),
            expected_revision: None,
        });
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request)
            .await;
        conformance.observe(case, command, &response);
        ticket = response.result.unwrap()["snapshot_id"].clone();
    }
    conformance.reject_copy(40, 12, |v| {
        v["entity"]["payload_json"] = json!({});
    });
    conformance.reject_copy(41, 11, |v| {
        let entity = v["entity"].as_object_mut().unwrap();
        for field in ["source_kind", "rgba", "duration"] {
            entity.remove(field);
        }
        entity.insert("payload_json".into(), json!("{}"));
    });
    conformance.finish().await;
}
