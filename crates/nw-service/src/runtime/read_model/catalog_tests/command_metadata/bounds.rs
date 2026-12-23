//! Verify command metadata payload sizes and observed writer status.
use super::*;

pub(super) async fn metadata_size_bounds(conformance: &mut crate::schema_validation::Batch) {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let limits = [1, 64, 128, 512];
    for (index, limit) in limits.into_iter().enumerate() {
        let response = f.list(&owner, json!({"limit":limit})).await;
        metadata_size(&response, 0, limit, 0);
        conformance.observe(10 + index as u16, "projects.list", &response);
    }
    let name = "é".repeat(64);
    assert_eq!(name.len(), 128);
    // Public profile grants must refer to real existing projects.
    let mut ids = Vec::new();
    for _ in 0..64 {
        ids.push(f.project(&owner, &name).await);
    }
    let single = f.profile("r2-size-single", &ids[..1]).await;
    let all = f.profile("r2-size-all", &ids).await;
    // Only maximal revision/unknown-header widths use storage-boundary fixtures.
    for reader in [&single, &all] {
        let key = format!("profile/{}", reader.profile.as_deref().unwrap());
        let mut maximal: AccessProfile = f.service.store.get(&key).unwrap().unwrap();
        maximal.revision = u64::MAX;
        f.service.store.put(&key, &maximal).unwrap();
    }
    for id in &ids {
        f.service
            .store
            .put(
                &format!("project/{id}"),
                &header(id, &owner.principal, &name),
            )
            .unwrap();
    }
    for (stage, count, reader) in [(0u16, 1usize, &single), (1, 64, &all)] {
        let mut replacement = Value::Null;
        for (index, limit) in limits.into_iter().enumerate() {
            let response = f
                .list(
                    reader,
                    json!({"limit":limit,"replace_snapshot":replacement}),
                )
                .await;
            metadata_size(&response, count, limit, limit.min(count));
            let page = response.result.as_ref().unwrap();
            assert_eq!(page["total_count"], count);
            for row in page["items"].as_array().unwrap() {
                assert_eq!(row["name"], name);
                let encoded = serde_json::to_vec(row).unwrap();
                let decoded: nw_domain::projects::views::ProjectSummary =
                    serde_json::from_slice(&encoded).unwrap();
                assert_eq!(decoded.name, name);
                let auth = decoded
                    .known_authorization()
                    .expect("R2_BOUNDARY_METADATA_UNKNOWN");
                let maximum = u64::MAX.to_string();
                assert!(auth.policy_revision.as_str() == maximum.as_str());
                assert!(auth.observed_project_revision.as_str() == maximum.as_str());
                assert_eq!(auth.current_read.state, nw_domain::projects::authorization::AvailabilityState::RequiresRequestValidation);
                assert_eq!(
                    auth.current_edit.reasons,
                    [nw_domain::projects::authorization::BlockReason::ProjectEditNotGranted]
                );
                let place = metadata_action(&row["authorization"], "clips.place");
                assert_eq!(
                    place["reasons"],
                    json!([
                        "command_not_allowed",
                        "project_edit_not_granted",
                        "unsupported_project_schema"
                    ])
                );
                assert_eq!(place["unchecked_gates"].as_array().unwrap().len(), 8);
            }
            replacement = page["snapshot_id"].clone();
            conformance.observe(14 + stage * 4 + index as u16, "projects.list", &response);
        }
        assert_eq!(f.count(), 0, "R2_BOUNDARY_SINGLE_PAGE_RETAINED");
    }
    let extra = "00000000-0000-4000-8000-000000000064";
    f.service
        .store
        .put(
            &format!("project/{extra}"),
            &header(extra, &owner.principal, &name),
        )
        .unwrap();
    let overflow = f.list(&all, json!({"limit":512})).await;
    assert!(overflow.result.is_none());
    assert!(serde_json::to_vec(&overflow).unwrap().len() <= commands::MAX_RESULT_BYTES);
    failed(overflow, "RESOURCE_LIMIT");
    assert_eq!(f.count(), 0);
}

fn metadata_size(response: &Response, total: usize, limit: usize, delivered: usize) {
    assert!(
        response.ok && response.error.is_none() && response.receipt_id.is_none(),
        "R2_SIZE_QUERY_FAILED"
    );
    let page = response.result.as_ref().expect("R2_SIZE_RESULT_MISSING");
    assert_eq!(page["items"].as_array().unwrap().len(), delivered);
    let result_bytes = serde_json::to_vec(page).unwrap().len();
    let response_bytes = serde_json::to_vec(response).unwrap().len();
    assert!(
        result_bytes <= MAX_PAGE_BYTES && response_bytes <= commands::MAX_RESULT_BYTES,
        "R2_SIZE_EXCEEDED"
    );
    if total <= limit {
        assert!(
            page.get("next_cursor") == Some(&Value::Null),
            "R2_SIZE_SILENT_PAGINATION"
        );
    }
    eprintln!(
        "R2_SIZE kind=catalog total={total} limit={limit} delivered={delivered} result_bytes={result_bytes} response_bytes={response_bytes}"
    );
}

fn metadata_action<'a>(authorization: &'a Value, command: &str) -> &'a Value {
    authorization["actions"]
        .as_array()
        .expect("R2_ACTIONS_MISSING")
        .iter()
        .find(|action| action["command_id"] == command)
        .expect("R2_ACTION_MISSING")
}

pub(super) async fn metadata_writer_observation() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let project = f.project(&owner, "Writer observation").await;
    let summary = view(metadata_detail(&f, &owner, &project).await);
    let bin = summary["root_bin_id"].as_str().unwrap().to_owned();
    let reader = f.profile("r2-writer", std::slice::from_ref(&project)).await;
    f.update(&reader, |input| {
        input["allowed_command_ids"]
            .as_array_mut()
            .unwrap()
            .extend([json!("clips.link"), json!("clips.unlink")]);
    })
    .await;
    f.service.project_writers.lock().unwrap().clear();
    let held = nw_platform::project_lease::ProjectWriterLease::acquire(
        &nw_domain::projects::ProjectId::parse(&project).unwrap(),
    )
    .unwrap();
    let read_only = view(metadata_detail(&f, &reader, &project).await);
    assert_eq!(read_only["writer_status"], "other_owner_read_only");
    assert_eq!(
        read_only["authorization"]["current_edit"],
        json!({"state":"unavailable","reasons":["project_edit_not_granted"]})
    );
    assert_eq!(
        metadata_action(&read_only["authorization"], "clips.link")["reasons"],
        json!(["project_edit_not_granted", "writer_observed_unavailable"])
    );
    f.update(
        &reader,
        |input| {
            input["object_grants"] =
                json!([{"kind":"project","id":project,"actions":["read","edit"]}])
        },
    )
    .await;
    let editable = view(metadata_detail(&f, &reader, &project).await);
    assert_eq!(
        editable["authorization"]["current_edit"],
        json!({"state":"requires_request_validation","reasons":[]})
    );
    assert_eq!(
        metadata_action(&editable["authorization"], "clips.link")["reasons"],
        json!(["writer_observed_unavailable"])
    );
    let mut request = Request::query(
        "projects.inspect",
        json!({"projection":"entity","entity_id":bin}),
    );
    request.project = Some(ProjectRef {
        id: project.clone(),
        expected_revision: None,
    });
    let entity = view(f.service.dispatch(reader.clone(), request).await);
    assert!(entity.get("writer_status").is_none());
    let unobserved = metadata_action(&entity["authorization"], "clips.link");
    assert_eq!(unobserved["state"], "requires_request_validation");
    assert_eq!(unobserved["reasons"], json!([]));
    assert!(
        unobserved["unchecked_gates"]
            .as_array()
            .unwrap()
            .contains(&json!("writer_lease"))
    );
    drop(held);
    let available = view(metadata_detail(&f, &reader, &project).await);
    assert_eq!(available["writer_status"], "available");
    assert_eq!(
        metadata_action(&available["authorization"], "clips.link")["state"],
        "requires_request_validation"
    );
    assert!(
        metadata_action(&available["authorization"], "clips.link")["unchecked_gates"]
            .as_array()
            .unwrap()
            .contains(&json!("writer_lease"))
    );
}
