//! Retained snapshot contract and lifetime cases.
use super::*;

pub(in crate::runtime::read_model) fn input_contract_parser_controls() {
    let mut observed = 0;
    for (command, params, valid) in crate::input_conformance::literal_cases() {
        if !matches!(command, "projects.inspect" | "sequences.inspect") {
            continue;
        }
        let request = Request::query(command, params);
        assert_eq!(
            Query::parse(&request).is_ok(),
            valid,
            "R1_QUERY_PARSER_SCHEMA_DRIFT case={observed}"
        );
        observed += 1;
    }
    assert_eq!(observed, 39, "R1_QUERY_PARSER_CASE_SET_CHANGED");
}

pub(in crate::runtime::read_model) async fn exercise_real_snapshot_lifetime() {
    use nw_domain::commands::ProjectRef;
    let temporary = tempfile::tempdir().unwrap();
    let service = Service::open(temporary.path().join("data"), None)
        .await
        .unwrap();
    let context = service.owner();
    let scope = service
        .store
        .issue_scope_with_clock(&context.principal, || service.clock.now())
        .unwrap();
    let mut create = Request::query("projects.create", json!({"name":"Actual MVCC lifetime"}));
    create.replay_scope = Some(scope.clone());
    create.idempotency_key = Some("cow-create".into());
    let created = service.dispatch(context.clone(), create).await;
    assert!(created.ok, "{:?}", created.error);
    let created = created.result.unwrap();
    let project = created["project_id"].as_str().unwrap();
    let bin = created["root_bin_id"].as_str().unwrap();
    let sequence = |revision: u64| {
        let mut request = Request::query(
            "sequences.create",
            json!({"name":format!("Sequence Édit {revision}"),"settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"Video"}]}),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: Some(revision.to_string()),
        });
        request.replay_scope = Some(scope.clone());
        request.idempotency_key = Some(format!("cow-sequence-{revision}"));
        request
    };
    for revision in 0..2 {
        let response = service.dispatch(context.clone(), sequence(revision)).await;
        assert!(response.ok, "{:?}", response.error);
    }
    let blob = "x".repeat(512 * 1024);
    service
        .store
        .put(
            "unit/project-cow-churn",
            &json!({"iteration":0,"bytes":blob}),
        )
        .unwrap();
    let page_request = |cursor: Option<Value>| {
        let mut request = Request::query(
            "projects.inspect",
            json!({"projection":"bin_page","bin_id":bin,"limit":1,"cursor":cursor,"query":"éDIT"}),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        request
    };
    let first = service.dispatch(context.clone(), page_request(None)).await;
    assert!(first.ok, "{:?}", first.error);
    let first = first.result.unwrap();
    assert_eq!(first["items"][0]["name"], "Sequence Édit 0");
    assert_eq!(first["total_count"], 1);
    assert_eq!(first["count_accuracy"], "lower_bound");
    let ticket = first["snapshot_id"].as_str().unwrap().to_owned();
    assert_eq!(
        service
            .store
            .close_generation(&service.root_lease)
            .unwrap_err()
            .code,
        "OWNER_BUSY"
    );
    let moved = service.dispatch(context.clone(), sequence(2)).await;
    assert!(moved.ok, "{:?}", moved.error);
    let mut wrong_query = page_request(Some(first["next_cursor"].clone()));
    wrong_query.params["query"] = json!("different");
    let rejected = service.dispatch(context.clone(), wrong_query).await;
    assert_eq!(rejected.error.unwrap().code, "SNAPSHOT_EXPIRED");
    let old_page = service
        .dispatch(
            context.clone(),
            page_request(Some(first["next_cursor"].clone())),
        )
        .await;
    assert!(old_page.ok, "{:?}", old_page.error);
    let old_page = old_page.result.unwrap();
    assert_eq!(old_page["project_revision"], "2");
    assert_eq!(old_page["total_count"], 2);
    assert_eq!(old_page["items"][0]["name"], "Sequence Édit 1");
    assert_eq!(old_page["count_accuracy"], "exact");
    assert!(old_page["next_cursor"].is_null());
    assert_eq!(
        service
            .store
            .project_read(project)
            .unwrap()
            .header()
            .revision,
        Revision(3)
    );
    let baseline = service.snapshots.lock().unwrap().projects[&ticket].generation_bytes;
    let growth_created = service.snapshots.lock().unwrap().projects[&ticket].created;
    let mut observed_growth = false;
    // Real ordinary writes retain old redb pages. No synthetic pressure argument is used.
    for iteration in 1..=128 {
        service
            .store
            .put(
                "unit/project-cow-churn",
                &json!({"iteration":iteration,"bytes":blob}),
            )
            .unwrap();
        observed_growth |= service
            .store
            .project_generation_bytes()
            .unwrap()
            .saturating_sub(baseline)
            > 32 * 1024 * 1024;
        if observed_growth {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        observed_growth,
        "Write fixture must actually grow the retained generation beyond the observation threshold"
    );
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if !service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("Background growth observation must release the actual read");
    assert!(
        growth_created.elapsed() < LEASE,
        "Growth expiry must precede the independent TTL limit"
    );
    let stale = service
        .dispatch(
            context.clone(),
            page_request(Some(first["next_cursor"].clone())),
        )
        .await;
    assert_eq!(stale.error.unwrap().code, "SNAPSHOT_EXPIRED");
    // Successful close proves the cache released the real database read lease.
    service.store.close_generation(&service.root_lease).unwrap();
    service
        .store
        .reopen_current_generation(&service.root_lease)
        .unwrap();

    let fresh = service.dispatch(context.clone(), page_request(None)).await;
    assert!(fresh.ok, "{:?}", fresh.error);
    let fresh = fresh.result.unwrap();
    let ticket = fresh["snapshot_id"].as_str().unwrap().to_owned();
    let started = service.snapshots.lock().unwrap().projects[&ticket].created;
    assert_eq!(
        service
            .store
            .close_generation(&service.root_lease)
            .unwrap_err()
            .code,
        "OWNER_BUSY"
    );
    let mut writes = 0u64;
    // Do not query or invoke pressure cleanup during this real absolute TTL interval.
    tokio::time::timeout(LEASE + Duration::from_secs(5), async {
        loop {
            service
                .store
                .put("unit/project-ttl-unrelated", &writes)
                .unwrap();
            writes += 1;
            if !service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("Background TTL reaper must run during unrelated writes");
    assert!(started.elapsed() >= LEASE);
    assert!(writes > 1);
    service.store.close_generation(&service.root_lease).unwrap();
    service
        .store
        .reopen_current_generation(&service.root_lease)
        .unwrap();
    let stale = service
        .dispatch(
            context.clone(),
            page_request(Some(fresh["next_cursor"].clone())),
        )
        .await;
    assert_eq!(stale.error.unwrap().code, "SNAPSHOT_EXPIRED");

    let create_bin = |revision: &str, parent: &str, name: &str, key: &str| {
        let mut request = Request::query("bins.add", json!({"parent_id":parent,"name":name}));
        request.project = Some(nw_domain::commands::ProjectRef {
            id: project.into(),
            expected_revision: Some(revision.into()),
        });
        request.replay_scope = Some(scope.clone());
        request.idempotency_key = Some(key.into());
        request
    };
    let parent = service
        .dispatch(
            context.clone(),
            create_bin("3", bin, "Édit sources", "sources-bin"),
        )
        .await;
    assert!(parent.ok, "{:?}", parent.error);
    let parent = parent.result.unwrap();
    let parent_id = parent["created"]["bin_id"].as_str().unwrap();
    let child_request = create_bin("4", parent_id, "Rough cuts", "rough-cuts-bin");
    let child = service
        .dispatch(context.clone(), child_request.clone())
        .await;
    assert!(child.ok, "{:?}", child.error);
    let child_id = child.result.as_ref().unwrap()["created"]["bin_id"]
        .as_str()
        .unwrap();
    let replay = service.dispatch(context.clone(), child_request).await;
    assert_eq!(replay.receipt_id, child.receipt_id);
    let mut read_child = Request::query(
        "projects.inspect",
        json!({"projection":"bin_page","bin_id":parent_id,"query":"ROUGH"}),
    );
    read_child.project = Some(nw_domain::commands::ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let contents = service.dispatch(context.clone(), read_child).await;
    assert!(contents.ok, "{:?}", contents.error);
    let contents = contents.result.unwrap();
    assert_eq!(contents["items"][0]["id"], child_id);
    assert_eq!(contents["items"][0]["kind"], "bin");
    assert_eq!(contents["total_count"], 1);
    let make_filter = |filter: Value, limit: usize| {
        let mut request = Request::query(
            asset_query::COMMAND,
            json!({"bin_id":bin,"filter":filter,"limit":limit,"revision":"5"}),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        request
    };
    let filter = json!({
        "conditions":[
            {"field":"name","operator":"contains","text":"ÉDIT"},
            {"field":"kind","operator":"equals","text":"sequence"},
            {"field":"name","operator":"does_not_contain","text":"2"},
        ],
        "match_all":true,
        "case_sensitive":false,
    });
    let first = service
        .dispatch(context.clone(), make_filter(filter.clone(), 1))
        .await;
    assert!(first.ok, "{:?}", first.error);
    assert!(first.receipt_id.is_none());
    let first = first.result.unwrap();
    assert_eq!(first["items"][0]["name"], "Sequence Édit 0");
    assert_eq!(first["count_accuracy"], "lower_bound");
    let mut next = make_filter(filter.clone(), 1);
    next.params["cursor"] = first["next_cursor"].clone();
    let mut different = next.clone();
    different.params["filter"]["match_all"] = json!(false);
    let wrong_filter = service.dispatch(context.clone(), different).await;
    assert_eq!(wrong_filter.error.unwrap().code, "SNAPSHOT_EXPIRED");
    let second = service.dispatch(context.clone(), next).await;
    assert!(second.ok, "{:?}", second.error);
    let second = second.result.unwrap();
    assert_eq!(second["snapshot_id"], first["snapshot_id"]);
    assert_eq!(second["items"][0]["name"], "Sequence Édit 1");
    assert_eq!(second["total_count"], 2);

    let or_filter = json!({
        "conditions":[
            {"field":"name","operator":"starts_with","text":"É"},
            {"field":"name","operator":"ends_with","text":"1"},
        ],
        "match_all":false,
        "case_sensitive":true,
    });
    let or_page = service
        .dispatch(context.clone(), make_filter(or_filter, 128))
        .await;
    assert!(or_page.ok, "{:?}", or_page.error);
    let or_page = or_page.result.unwrap();
    assert_eq!(or_page["total_count"], 2);
    assert_eq!(or_page["count_accuracy"], "exact");
    assert_eq!(or_page["items"][0]["name"], "Sequence Édit 1");
    assert_eq!(or_page["items"][1]["id"], parent_id);

    let nested = json!({
        "conditions":[{"field":"name","operator":"equals","text":"Rough cuts"}],
        "match_all":true,"case_sensitive":true,
    });
    let single_bin = service
        .dispatch(context.clone(), make_filter(nested.clone(), 128))
        .await;
    assert!(single_bin.ok, "{:?}", single_bin.error);
    assert_eq!(single_bin.result.unwrap()["total_count"], 0);
    let mut whole_project = make_filter(nested, 128);
    whole_project
        .params
        .as_object_mut()
        .unwrap()
        .remove("bin_id");
    let whole_project = service.dispatch(context.clone(), whole_project).await;
    assert!(whole_project.ok, "{:?}", whole_project.error);
    let whole_project = whole_project.result.unwrap();
    assert_eq!(whole_project["items"][0]["id"], child_id);
    assert_eq!(whole_project["total_count"], 1);

    let mut descending = make_filter(Value::Null, 1);
    descending.params["sort"] = json!("name_desc");
    let last = service.dispatch(context.clone(), descending.clone()).await;
    assert!(last.ok, "{:?}", last.error);
    assert!(last.receipt_id.is_none());
    let last = last.result.unwrap();
    assert_eq!(last["project_revision"], "5");
    assert_eq!(last["items"][0]["id"], parent_id);
    assert_eq!(last["count_accuracy"], "lower_bound");
    descending.params["cursor"] = last["next_cursor"].clone();
    let mut wrong_sort = descending.clone();
    wrong_sort.params["sort"] = json!("name_asc");
    let wrong_sort = service.dispatch(context.clone(), wrong_sort).await;
    assert_eq!(wrong_sort.error.unwrap().code, "SNAPSHOT_EXPIRED");
    let previous = service.dispatch(context.clone(), descending.clone()).await;
    assert!(previous.ok, "{:?}", previous.error);
    let previous = previous.result.unwrap();
    assert_eq!(previous["snapshot_id"], last["snapshot_id"]);
    assert_eq!(previous["items"][0]["name"], "Sequence Édit 2");
    assert_eq!(previous["total_count"], 2);
    descending.params["bin_id"] = Value::Null;
    descending.params["cursor"] = Value::Null;
    let outside = service.dispatch(context.clone(), descending).await;
    assert_eq!(outside.error.unwrap().code, "VALIDATION_ERROR");
    let mut reversed_filter = make_filter(filter.clone(), 128);
    reversed_filter.params["sort"] = json!("name_desc");
    let reversed = service.dispatch(context.clone(), reversed_filter).await;
    assert!(reversed.ok, "{:?}", reversed.error);
    let reversed = reversed.result.unwrap();
    assert_eq!(reversed["items"][0]["name"], "Sequence Édit 1");
    assert_eq!(reversed["items"][1]["name"], "Sequence Édit 0");
    assert_eq!(reversed["count_accuracy"], "exact");
    assert_eq!(reversed["total_count"], 2);

    let mut invalid = filter;
    invalid["conditions"][0]["text"] = json!("É".repeat(65));
    let invalid = service
        .dispatch(context.clone(), make_filter(invalid, 128))
        .await;
    assert_eq!(invalid.error.unwrap().code, "VALIDATION_ERROR");

    bin_rename::exercise(&service, context, &scope, project, bin, parent_id, child_id).await;
    pressure::exercise_pressure_scheduling().await;
}
