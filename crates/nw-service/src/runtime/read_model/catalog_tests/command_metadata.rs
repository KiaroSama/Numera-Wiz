//! Verify catalog and discovery command metadata under current rights.
#[path = "command_metadata/bounds.rs"]
mod bounds;
#[path = "command_metadata/publication.rs"]
mod publication;

use self::bounds::{metadata_size_bounds, metadata_writer_observation};
use self::publication::metadata_publication_races;
use super::*;

pub(in super::super) async fn rights_and_command_metadata() {
    let mut conformance = crate::project_schema_batch(
        7,
        &[
            1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 50, 51, 52, 53,
            54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64,
        ],
    );
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let name = "R2 command metadata";
    let project = f.project(&owner, name).await;
    let reader = f
        .profile("r2-catalog-reader", std::slice::from_ref(&project))
        .await;
    let original = metadata_profile(&f, &reader, &project, json!(["read"]));
    assert!(!original.allows_command("clips.link"));
    assert!(!original.allows_command("clips.unlink"));
    f.update(&reader, |input| {
        let commands = input["allowed_command_ids"].as_array_mut().unwrap();
        commands.push(json!("clips.link"));
        commands.push(json!("clips.unlink"));
    })
    .await;
    let read_only = metadata_profile(&f, &reader, &project, json!(["read"]));
    let mut allowed = original.allowed_command_ids.clone();
    allowed.insert("clips.link".into());
    allowed.insert("clips.unlink".into());
    assert!(read_only.allowed_command_ids == allowed);
    assert!(read_only.revision > original.revision);
    let root = f.root.path().to_str().unwrap();
    let private = [
        owner.principal.as_str(),
        reader.principal.as_str(),
        reader.profile.as_deref().unwrap(),
        root,
    ];
    let first = metadata_catalog(
        conformance.capture(
            1,
            "projects.list",
            f.list(&reader, json!({"limit":64})).await,
        ),
        &project,
        name,
        &private,
    );
    // First intended behavioral RED, after public setup, legacy facts and privacy.
    assert_eq!(
        first["authorization"]["schema_version"].as_u64(),
        Some(1),
        "R2_AUTHORIZATION_SCHEMA_MISSING"
    );

    // UNEXECUTED until the marker boundary above passes in hosted execution.
    assert_command_metadata(&first["authorization"], &read_only, false, false);
    let first_detail = conformance.capture(
        4,
        "projects.inspect",
        metadata_detail(&f, &reader, &project).await,
    );
    assert_command_metadata(
        &view(first_detail)["authorization"],
        &read_only,
        false,
        false,
    );
    f.update(&reader, |input| {
        input["object_grants"] = json!([{"kind":"project","id":project,"actions":["read","edit"]}]);
    })
    .await;
    let editable = metadata_profile(&f, &reader, &project, json!(["read", "edit"]));
    assert!(editable.allowed_command_ids == read_only.allowed_command_ids);
    assert!(editable.revision > read_only.revision);
    let second = metadata_catalog(
        conformance.capture(
            2,
            "projects.list",
            f.list(&reader, json!({"limit":64})).await,
        ),
        &project,
        name,
        &private,
    );
    assert_command_metadata(&second["authorization"], &editable, true, false);
    let second_detail = conformance.capture(
        5,
        "projects.inspect",
        metadata_detail(&f, &reader, &project).await,
    );
    assert_command_metadata(
        &view(second_detail)["authorization"],
        &editable,
        true,
        false,
    );

    // UNEXECUTED until both preceding metadata stages pass.
    f.update(&reader, |input| {
        input["allowed_command_ids"]
            .as_array_mut()
            .unwrap()
            .retain(|id| id != "clips.link");
    })
    .await;
    let unlink_only = metadata_profile(&f, &reader, &project, json!(["read", "edit"]));
    allowed.remove("clips.link");
    assert!(unlink_only.allowed_command_ids == allowed);
    assert!(unlink_only.revision > editable.revision);
    let third = metadata_catalog(
        conformance.capture(
            3,
            "projects.list",
            f.list(&reader, json!({"limit":64})).await,
        ),
        &project,
        name,
        &private,
    );
    assert_command_metadata(&third["authorization"], &unlink_only, true, true);
    let third_detail = conformance.capture(
        6,
        "projects.inspect",
        metadata_detail(&f, &reader, &project).await,
    );
    assert_command_metadata(
        &view(third_detail)["authorization"],
        &unlink_only,
        true,
        true,
    );
    let owner_detail = conformance.capture(
        7,
        "projects.inspect",
        metadata_detail(&f, &owner, &project).await,
    );
    assert_eq!(view(owner_detail)["authorization"]["policy_revision"], "0");

    use nw_domain::projects::views::ProjectSummary;
    let known: ProjectSummary = serde_json::from_value(first.clone()).expect("R2_READER_DECODE");
    assert!(known.known_authorization().is_some());
    for newer in [false, true] {
        let mut copy = first.clone();
        if newer {
            copy["authorization"]["schema_version"] = json!(2);
        } else {
            copy.as_object_mut().unwrap().remove("authorization");
        }
        copy["read_only"] = json!(false);
        let historical: ProjectSummary =
            serde_json::from_value(copy).expect("R2_HISTORICAL_READER");
        assert!(
            historical.known_authorization().is_none(),
            "R2_UNKNOWN_MARKER_GRANTED_RIGHTS"
        );
    }
    conformance.reject_copy(50, 1, |v| {
        v["items"][0]
            .as_object_mut()
            .unwrap()
            .remove("authorization");
    });
    conformance.reject_copy(51, 1, |v| {
        v["items"][0]["authorization"]["schema_version"] = json!(2);
    });
    conformance.reject_copy(52, 1, |v| {
        let action = &mut v["items"][0]["authorization"]["actions"][0];
        action["state"] = json!("unavailable");
        action["reasons"] = json!(["unknown_reason"]);
    });
    conformance.reject_copy(53, 1, |v| {
        v["items"][0]["authorization"]["actions"]
            .as_array_mut()
            .unwrap()
            .swap(0, 2);
    });
    conformance.reject_copy(54, 1, |v| {
        v["items"][0]["authorization"]["actions"][0]["unchecked_gates"] = json!([]);
    });
    conformance.reject_copy(55, 1, |v| {
        v["items"][0]["authorization"]["actions"][0]["state"] = json!("ready");
    });
    conformance.reject_copy(56, 2, |v| {
        v["items"][0]["authorization"]["current_edit"]["state"] = json!("unavailable");
    });
    conformance.reject_copy(57, 1, |v| {
        v["items"][0]["authorization"]["extra_field"] = json!(true);
    });
    conformance.reject_copy(58, 1, |v| {
        v["items"][0]["authorization"]["policy_revision"] = json!(1);
    });
    conformance.reject_copy(59, 1, |v| {
        v["items"][0]["authorization"]["observed_project_revision"] = json!("01");
    });
    conformance.reject_copy(60, 1, |v| {
        v["items"][0]["authorization"]["current_edit"]["reasons"] =
            json!(["project_read_not_granted"]);
    });
    conformance.reject_copy(61, 1, |v| {
        v["items"][0]["authorization"]["actions"]
            .as_array_mut()
            .unwrap()
            .remove(0);
    });
    conformance.reject_copy(62, 1, |v| {
        let action = &mut v["items"][0]["authorization"]["actions"][0];
        action["state"] = json!("unavailable");
        action["reasons"] = json!(["command_not_allowed", "command_not_allowed"]);
    });
    conformance.reject_copy(63, 1, |v| {
        v["items"][0]["authorization"]["current_read"] = json!(true);
    });
    conformance.reject_copy(64, 7, |v| {
        v.as_object_mut().unwrap().remove("authorization");
    });
    metadata_runtime_discovery(&f, &reader, &project).await;
    metadata_size_bounds(&mut conformance).await;
    metadata_writer_observation().await;
    conformance.finish().await;
    // The existing reaper can wait on the snapshot mutex while a publication is paused.
    tokio::task::spawn_blocking(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
            .block_on(metadata_publication_races());
    })
    .await
    .unwrap();
}

async fn metadata_detail(f: &Fixture, context: &Context, project: &str) -> Response {
    let mut request = Request::query("projects.inspect", json!({"projection":"summary"}));
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    f.service.dispatch(context.clone(), request).await
}

async fn metadata_runtime_discovery(f: &Fixture, reader: &Context, project: &str) {
    let owner = f.service.owner();
    let fingerprint = commands::registry_fingerprint();
    f.update(reader, |input| {
        let allowed = input["allowed_command_ids"].as_array_mut().unwrap();
        for command in ["commands.list", "commands.schema"] {
            if !allowed.iter().any(|value| value == command) {
                allowed.push(json!(command));
            }
        }
    })
    .await;
    let profile = metadata_profile(f, reader, project, json!(["read", "edit"]));
    let expected_revision = profile.revision.to_string();
    let pure = crate::CommandService
        .dispatch(
            crate::Principal::DiscoveryAgent,
            Request::query("commands.list", json!({})),
        )
        .result
        .unwrap();
    assert!(
        pure.get("authorization").is_none(),
        "R2_PURE_DISCOVERY_HAS_LIVE_FACTS"
    );
    let mut results = Vec::new();
    for (kind, context) in [("owner", owner.clone()), ("delegated", reader.clone())] {
        let response = f
            .service
            .dispatch(context, Request::query("commands.list", json!({})))
            .await;
        let bytes = serde_json::to_vec(&response).unwrap().len();
        assert!(
            response.ok && bytes <= commands::MAX_RESULT_BYTES,
            "R2_DISCOVERY_RESPONSE_BOUND"
        );
        eprintln!("R2_SIZE kind=discovery actor={kind} response_bytes={bytes}");
        let listing = view(response);
        assert!(
            listing["commands"] == pure["commands"],
            "R2_DISCOVERY_STATIC_ROWS_CHANGED"
        );
        assert_eq!(listing["authorization"].as_object().unwrap().len(), 3);
        assert_eq!(listing["authorization"]["schema_version"], 1);
        assert!(listing["authorization"].get("current_read").is_none());
        assert!(listing["authorization"].get("current_edit").is_none());
        let visible = listing.to_string();
        for private in [
            reader.principal.as_str(),
            reader.profile.as_deref().unwrap(),
            owner.principal.as_str(),
            f.root.path().to_str().unwrap(),
        ] {
            assert!(!visible.contains(private), "R2_DISCOVERY_PRIVATE_FACT");
        }
        results.push(listing);
    }
    assert_eq!(results[0]["authorization"]["policy_revision"], "0");
    assert!(
        results[1]["authorization"]["policy_revision"].as_str() == Some(expected_revision.as_str())
    );
    let rows = results[0]["commands"].as_array().unwrap();
    let expected: std::collections::BTreeSet<_> =
        crate::schema_validation::COMMANDS.into_iter().collect();
    let family: Vec<_> = rows
        .iter()
        // The version1 runtime observation retains its closed13-command family.
        // Additional tools publish static requirements without widening this codec.
        .filter(|row| row["id"].as_str().is_some_and(|id| expected.contains(id)))
        .collect();
    assert_eq!(family.len(), 13);
    for result in &results {
        assert_eq!(
            result["authorization"]["actions"].as_array().unwrap().len(),
            13
        );
    }
    assert_eq!(
        family
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>(),
        expected
    );
    for (index, row) in family.iter().enumerate() {
        let command = row["id"].as_str().unwrap();
        let owner_action = &results[0]["authorization"]["actions"][index];
        let action = &results[1]["authorization"]["actions"][index];
        assert_eq!(owner_action["command_id"], command);
        assert_eq!(owner_action["state"], "requires_request_validation");
        assert_eq!(owner_action["reasons"], json!([]));
        assert_eq!(action["command_id"], command);
        assert!(action["unchecked_gates"] == row["authorization_requirements"]["request_gates"]);
        if profile.allows_command(command) {
            assert_eq!(action["state"], "requires_request_validation");
            assert_eq!(action["reasons"], json!([]));
        } else {
            assert_eq!(action["state"], "unavailable");
            assert_eq!(action["reasons"], json!(["command_not_allowed"]));
        }
        if row["authorization_requirements"]["project_action"].is_string() {
            let gates = action["unchecked_gates"].as_array().unwrap();
            assert!(
                gates.contains(&json!("project_context"))
                    && gates.contains(&json!("project_rights"))
            );
        }
    }
    for id in ["projects.create", "projects.list", "clips.link"] {
        let request = Request::query("commands.schema", json!({"id":id}));
        let static_result = crate::CommandService
            .dispatch(crate::Principal::DiscoveryAgent, request.clone())
            .result
            .unwrap();
        let response = f.service.dispatch(reader.clone(), request).await;
        assert!(
            response.ok
                && serde_json::to_vec(&response).unwrap().len() <= commands::MAX_RESULT_BYTES
        );
        assert!(
            response.result.as_ref() == Some(&static_result),
            "R2_SCHEMA_CARRIES_LIVE_AUTHORITY"
        );
        assert!(static_result.get("authorization").is_none());
    }
    f.update(reader, |input| {
        input["allowed_command_ids"]
            .as_array_mut()
            .unwrap()
            .retain(|id| id != "commands.list")
    })
    .await;
    let denied = f
        .service
        .dispatch(reader.clone(), Request::query("commands.list", json!({})))
        .await;
    assert!(denied.result.is_none());
    failed(denied, "PERMISSION_DENIED");
    f.update(reader, |input| input["enabled"] = json!(false))
        .await;
    failed(
        f.service
            .dispatch(
                reader.clone(),
                Request::query("commands.schema", json!({"id":"clips.link"})),
            )
            .await,
        "PERMISSION_DENIED",
    );
    assert_eq!(
        commands::registry_fingerprint(),
        fingerprint,
        "R2_LIVE_POLICY_CHANGED_STATIC_FINGERPRINT"
    );
}

fn metadata_profile(f: &Fixture, reader: &Context, project: &str, actions: Value) -> AccessProfile {
    let profile: AccessProfile = f
        .service
        .store
        .get(&format!("profile/{}", reader.profile.as_ref().unwrap()))
        .unwrap()
        .unwrap();
    assert!(
        profile.principal == reader.principal,
        "R2_PRINCIPAL_CHANGED"
    );
    assert!(
        Some(&profile.id) == reader.profile.as_ref(),
        "R2_PROFILE_CHANGED"
    );
    assert!(!profile.owned_object_access);
    assert!(
        serde_json::to_value(&profile.object_grants).unwrap()
            == json!([{"kind":"project","id":project,"actions":actions}]),
        "R2_EXPLICIT_PROJECT_GRANTS_CHANGED"
    );
    profile
}

fn metadata_catalog(response: Response, project: &str, name: &str, private: &[&str]) -> Value {
    assert!(response.ok, "R2_CATALOG_NOT_OK");
    assert!(response.error.is_none(), "R2_CATALOG_ERROR");
    assert!(response.receipt_id.is_none(), "R2_CATALOG_RECEIPT");
    let page = response.result.expect("R2_CATALOG_RESULT_MISSING");
    assert!(page["schema_version"] == 1, "R2_CATALOG_SCHEMA_CHANGED");
    assert!(
        page["projection"] == "projects.summary.v1",
        "R2_CATALOG_PROJECTION_CHANGED"
    );
    assert!(
        page.get("project_revision") == Some(&Value::Null),
        "R2_CATALOG_REVISION_CHANGED"
    );
    assert!(page["total_count"] == 1, "R2_CATALOG_COUNT_CHANGED");
    assert!(
        page["count_accuracy"] == "exact",
        "R2_CATALOG_ACCURACY_CHANGED"
    );
    assert!(
        page.get("next_cursor") == Some(&Value::Null),
        "R2_CATALOG_CURSOR_PRESENT"
    );
    let rows = page["items"].as_array().expect("R2_CATALOG_ITEMS_MISSING");
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    let mut legacy = row.clone();
    let _ = legacy
        .as_object_mut()
        .expect("R2_CATALOG_ROW_NOT_OBJECT")
        .remove("authorization");
    assert!(
        legacy
            == json!({"id":project,"name":name,"revision":"0","schema_major":1,
            "envelope_version":1,"compatibility":"supported"}),
        "R2_LEGACY_HEADER_CHANGED"
    );
    let serialized = page.to_string();
    for forbidden in private.iter().copied().chain([
        "creator",
        "principal",
        "profile",
        "read_roots",
        "write_roots",
        "private_path",
        "source_identity",
        "\"path\"",
        "\"paths\"",
        "\"root\"",
        "\"roots\"",
        "\"private\"",
        "\"payload\"",
        "future",
    ]) {
        let encoded = serde_json::to_string(forbidden).unwrap();
        assert!(
            !serialized.contains(forbidden) && !serialized.contains(&encoded[1..encoded.len() - 1]),
            "R2_CATALOG_PRIVACY_LEAK"
        );
    }
    row.clone()
}

fn assert_command_metadata(auth: &Value, profile: &AccessProfile, edit: bool, link_removed: bool) {
    let fields = auth.as_object().expect("R2_AUTHORIZATION_NOT_OBJECT");
    assert_eq!(fields.len(), 6);
    assert!(
        auth["schema_version"] == 1,
        "R2_AUTHORIZATION_SCHEMA_CHANGED"
    );
    let expected_policy_revision = profile.revision.to_string();
    assert!(
        auth["policy_revision"].as_str() == Some(expected_policy_revision.as_str()),
        "R2_POLICY_REVISION_CHANGED"
    );
    assert!(
        auth["observed_project_revision"] == "0",
        "R2_OBSERVED_REVISION_CHANGED"
    );
    assert!(
        auth["current_read"] == json!({"state":"requires_request_validation","reasons":[]}),
        "R2_CURRENT_READ_CHANGED"
    );
    assert!(
        auth["current_edit"]
            == if edit {
                json!({"state":"requires_request_validation","reasons":[]})
            } else {
                json!({"state":"unavailable","reasons":["project_edit_not_granted"]})
            },
        "R2_CURRENT_EDIT_CHANGED"
    );
    let commands = [
        "projects.inspect",
        "sequences.create",
        "sequences.inspect",
        "clips.place",
        "clips.move",
        "clips.link",
        "clips.unlink",
        "clips.split",
        "clips.trim",
        "clips.remove",
        "history.undo",
        "history.redo",
    ];
    let reasons = [
        "command_not_allowed",
        "project_read_not_granted",
        "project_edit_not_granted",
        "unsupported_project_schema",
        "writer_observed_unavailable",
    ];
    let gates = [
        "current_policy",
        "project_context",
        "project_rights",
        "request_parameters",
        "expected_revision",
        "writer_lease",
        "affected_scope",
        "history_state",
        "source_object_rights",
        "source_path_and_identity",
    ];
    let actions = auth["actions"].as_array().expect("R2_ACTIONS_NOT_ARRAY");
    assert_eq!(actions.len(), commands.len());
    for (action, command) in actions.iter().zip(commands) {
        assert_eq!(action.as_object().expect("R2_ACTION_NOT_OBJECT").len(), 4);
        assert!(action["command_id"] == command, "R2_ACTION_ORDER_CHANGED");
        assert_finite_metadata_labels(&action["reasons"], &reasons);
        assert_finite_metadata_labels(&action["unchecked_gates"], &gates);
        let blocked = !action["reasons"].as_array().unwrap().is_empty();
        assert!(
            action["state"]
                == if blocked {
                    "unavailable"
                } else {
                    "requires_request_validation"
                },
            "R2_ACTION_STATE_CHANGED"
        );
        let unchecked = action["unchecked_gates"].as_array().unwrap();
        assert!(unchecked.contains(&json!("current_policy")));
        assert!(unchecked.contains(&json!("request_parameters")));
        if command == "clips.link" || command == "clips.unlink" {
            let expected_reasons = if !edit {
                json!(["project_edit_not_granted"])
            } else if command == "clips.link" && link_removed {
                json!(["command_not_allowed"])
            } else {
                json!([])
            };
            assert!(
                action["reasons"] == expected_reasons,
                "R2_LINK_UNLINK_REASONS_CHANGED"
            );
            assert!(
                action["unchecked_gates"]
                    == json!([
                        "current_policy",
                        "project_context",
                        "request_parameters",
                        "expected_revision",
                        "writer_lease",
                        "affected_scope"
                    ]),
                "R2_LINK_UNLINK_GATES_CHANGED"
            );
        }
    }
}

fn assert_finite_metadata_labels(value: &Value, vocabulary: &[&str]) {
    let labels = value.as_array().expect("R2_LABELS_NOT_ARRAY");
    assert!(labels.len() <= vocabulary.len());
    let positions: Vec<_> = labels
        .iter()
        .map(|label| {
            vocabulary
                .iter()
                .position(|known| label.as_str() == Some(*known))
                .expect("R2_UNKNOWN_METADATA_LABEL")
        })
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
}
