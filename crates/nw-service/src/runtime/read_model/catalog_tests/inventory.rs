//! Verify catalog headers, rights, retirement, and quotas.
use super::*;

pub(in super::super) async fn headers_and_rights() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let browser = f.service.profile_context("browser").unwrap();
    let own = f.project(&browser, "Browser project").await;
    let foreign = f.project(&owner, "Private owner project").await;
    // Upgraded profiles are changed only by this explicit owner-reviewed update.
    f.update(&browser, |input| {
        input["allowed_command_ids"]
            .as_array_mut()
            .unwrap()
            .retain(|id| id != "projects.list")
    })
    .await;
    failed(
        f.list(&browser, json!({"limit":64})).await,
        "PERMISSION_DENIED",
    );
    f.update(&browser, |input| {
        let commands = input["allowed_command_ids"].as_array_mut().unwrap();
        if !commands.iter().any(|id| id == "projects.list") {
            commands.push(json!("projects.list"));
        }
    })
    .await;
    let page = view(f.list(&browser, json!({"limit":64})).await);
    assert_eq!(page["total_count"], 1);
    assert_eq!(page["items"][0]["id"], own);
    assert!(!page.to_string().contains(&foreign));
    assert!(!page.to_string().contains(&owner.principal));
    assert_eq!(
        legacy_header(&page["items"][0]).as_object().unwrap().len(),
        6
    );
    let reader = f
        .profile("catalog-reader", std::slice::from_ref(&foreign))
        .await;
    let read = view(f.list(&reader, json!({})).await);
    assert_eq!(read["items"][0]["id"], foreign);
    assert_eq!(read["total_count"], 1);
    assert!(!read.to_string().contains(&own));
    let profile: AccessProfile = f
        .service
        .store
        .get("profile/catalog-reader")
        .unwrap()
        .unwrap();
    f.update(&reader, |input| input["object_grants"] = json!([]))
        .await;
    let updated: AccessProfile = f
        .service
        .store
        .get("profile/catalog-reader")
        .unwrap()
        .unwrap();
    assert_eq!(updated.read_roots, profile.read_roots);
    assert_eq!(updated.write_roots, profile.write_roots);
    assert_eq!(view(f.list(&reader, json!({})).await)["total_count"], 0);
    f.update(&reader, |input| {
        input["allowed_command_ids"] = json!(["access.replay_scope.create", "projects.inspect"])
    })
    .await;
    failed(f.list(&reader, json!({})).await, "PERMISSION_DENIED");
    let mut with_project = Request::query("projects.list", json!({}));
    with_project.project = Some(ProjectRef {
        id: own.clone(),
        expected_revision: None,
    });
    failed(
        f.service.dispatch(owner.clone(), with_project).await,
        "VALIDATION_ERROR",
    );
    for (replay_scope, idempotency_key) in [
        (Some("not-a-query-field".into()), None),
        (None, Some("not-a-query-field".into())),
    ] {
        let mut with_identity = Request::query("projects.list", json!({}));
        with_identity.replay_scope = replay_scope;
        with_identity.idempotency_key = idempotency_key;
        failed(
            f.service.dispatch(owner.clone(), with_identity).await,
            "VALIDATION_ERROR",
        );
    }

    // Unsupported common headers remain discoverable without any entities or journal.
    let id = "00000000-0000-4000-8000-000000000000";
    let key = format!("project/{id}");
    let name = "é".repeat(64);
    let raw = header(id, &owner.principal, &name);
    f.service.store.put(&key, &raw).unwrap();
    let catalog = view(f.list(&owner, json!({"limit":64})).await);
    assert_eq!(
        legacy_header(&catalog["items"][0]),
        json!({"id":id,"name":name,"revision":"18446744073709551615","schema_major":2,"envelope_version":7,"compatibility":"read_only_unsupported"})
    );
    assert!(!catalog.to_string().contains("private"));
    assert!(!catalog.to_string().contains("creator"));
    assert!(!catalog.to_string().contains("future"));
    let ids: Vec<_> = catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    assert!(serde_json::to_vec(&catalog).unwrap().len() < MAX_PAGE_BYTES);
    // A malformed unauthorized name must not be projected, counted or disclosed.
    let mut bad = raw.clone();
    bad["name"] = json!({"private":"wrong type"});
    f.service.store.put(&key, &bad).unwrap();
    assert_eq!(view(f.list(&browser, json!({})).await)["total_count"], 1);
    failed(f.list(&owner, json!({})).await, "PROJECT_CORRUPT");
    for (field, invalid) in [
        ("name", json!("")),
        ("name", json!("é".repeat(65))),
        ("name", json!("bad\nname")),
        ("revision", json!("01")),
        ("revision", json!(1)),
        ("revision", json!("18446744073709551616")),
        ("id", json!("AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA")),
        ("id", json!(foreign)),
        ("schema_major", json!("1")),
        ("envelope_version", json!(-1)),
    ] {
        let mut bad = raw.clone();
        bad[field] = invalid;
        f.service.store.put(&key, &bad).unwrap();
        failed(f.list(&owner, json!({})).await, "PROJECT_CORRUPT");
    }
    let mut bounded_header = raw.clone();
    bounded_header["opaque"] = json!("");
    let padding = 64 * 1024 - serde_json::to_vec(&bounded_header).unwrap().len();
    bounded_header["opaque"] = json!("x".repeat(padding));
    assert_eq!(
        serde_json::to_vec(&bounded_header).unwrap().len(),
        64 * 1024
    );
    f.service.store.put(&key, &bounded_header).unwrap();
    let bounded_page = view(f.list(&owner, json!({"limit":64})).await);
    assert!(serde_json::to_vec(&bounded_page).unwrap().len() < MAX_PAGE_BYTES);
    let mut oversized = bounded_header;
    oversized["opaque"] = json!("x".repeat(padding + 1));
    f.service.store.put(&key, &oversized).unwrap();
    failed(f.list(&owner, json!({})).await, "RESOURCE_LIMIT");
    failed(f.list(&browser, json!({})).await, "RESOURCE_LIMIT");
    f.service.store.put(&key, &raw).unwrap();
    // The finite header ceiling applies before authorization, even to an empty view.
    let empty = f.profile("empty", &[]).await;
    for index in 1..=61 {
        let id = format!("00000000-0000-4000-8000-{index:012}");
        f.service
            .store
            .put(
                &format!("project/{id}"),
                &header(&id, &owner.principal, "Bounded"),
            )
            .unwrap();
    }
    let bounded = view(f.list(&owner, json!({"limit":64})).await);
    assert_eq!(bounded["total_count"], 64);
    assert!(bounded["next_cursor"].is_null());
    assert_eq!(
        view(f.list(&owner, json!({"limit":512})).await)["total_count"],
        64
    );
    assert_eq!(f.count(), 0);
    let overflow = "00000000-0000-4000-8000-000000000062";
    f.service
        .store
        .put(
            &format!("project/{overflow}"),
            &header(overflow, &owner.principal, "Overflow"),
        )
        .unwrap();
    failed(f.list(&empty, json!({"limit":1})).await, "RESOURCE_LIMIT");
    assert_eq!(f.count(), 0);
}

pub(in super::super) async fn retirement_and_quotas() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let mut projects = Vec::new();
    for index in 0..6 {
        projects.push(f.project(&owner, &format!("Navigation {index}")).await);
    }
    let reader = f.profile("navigation", &projects).await;
    let other = f.profile("other", &projects).await;
    let browser = f.service.profile_context("browser").unwrap();
    let browser_project = f.project(&browser, "Browser ticket").await;
    let browser_ticket = f.ticket(&browser, &browser_project, None).await;
    let ticket = f.ticket(&reader, &projects[0], None).await;
    let edited = f.write_project(&owner, "sequences.create", json!({"name":"After capture",
        "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
        "tracks":[{"kind":"video","name":"Video"}]}), Some(ProjectRef { id:projects[0].clone(), expected_revision:Some("0".into()) })).await;
    assert_eq!(edited["revision"], "1");
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&ticket),
        "The retired ticket must really retain the older project revision"
    );
    {
        let cache = f.service.snapshots.lock().unwrap();
        let retained = &cache.projects[&ticket];
        assert!(retained.owned_by(&reader));
        // Predicate-only test, not an authenticated alternate-profile request.
        let same_principal_other_profile = Context {
            principal: reader.principal.clone(),
            profile: Some("other".into()),
        };
        assert!(!retained.owned_by(&same_principal_other_profile));
    }
    for context in [&owner, &other] {
        view(
            f.list(context, json!({"limit":64,"replace_snapshot":ticket}))
                .await,
        );
        assert!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket)
        );
    }
    view(
        f.list(
            &owner,
            json!({"limit":64,"replace_snapshot":browser_ticket}),
        )
        .await,
    );
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&browser_ticket)
    );
    for command in ["assets.list", "jobs.list", "artifacts.list", "batches.list"] {
        view(
            f.service
                .dispatch(
                    reader.clone(),
                    Request::query(command, json!({"limit":64,"replace_snapshot":ticket})),
                )
                .await,
        );
        assert!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket),
            "Only the new catalog may retire a project ticket"
        );
    }
    // Old inspect replacement is still restricted to the same project.
    let second = f.ticket(&reader, &projects[1], Some(&ticket)).await;
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&ticket)
    );
    view(
        f.list(&reader, json!({"limit":64,"replace_snapshot":second}))
            .await,
    );
    f.update(&reader, |input| input["object_grants"] = json!([]))
        .await;
    let released = view(
        f.list(&reader, json!({"limit":64,"replace_snapshot":ticket}))
            .await,
    );
    assert_eq!(released["total_count"], 0);
    assert!(
        !f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&ticket)
    );
    let before = f.count();
    for _ in 0..5 {
        view(
            f.list(&reader, json!({"limit":64,"replace_snapshot":ticket}))
                .await,
        );
    }
    assert_eq!(
        f.count(),
        before,
        "Exact unretained retirement retries cannot accumulate catalog leases"
    );
    view(
        f.list(
            &browser,
            json!({"limit":64,"replace_snapshot":browser_ticket}),
        )
        .await,
    );
    let reader = f.profile("navigation", &projects).await;
    let mut previous = None;
    for project in &projects {
        view(
            f.list(&reader, json!({"limit":64,"replace_snapshot":previous}))
                .await,
        );
        if let Some(id) = &previous {
            assert!(
                !f.service
                    .snapshots
                    .lock()
                    .unwrap()
                    .projects
                    .contains_key(id)
            );
        }
        previous = Some(f.ticket(&reader, project, None).await);
        assert_eq!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .principal_count(&reader.principal),
            1
        );
    }
    view(
        f.list(&reader, json!({"limit":64,"replace_snapshot":previous}))
            .await,
    );

    // A real retained asset inventory must never be retired by a catalog request.
    for index in 0..2 {
        let asset = super::tests::asset(&format!("catalog-owned-{index}"), &owner.principal);
        f.service
            .store
            .put(&format!("asset/{}", asset.id), &asset)
            .unwrap();
    }
    let assets = view(
        f.service
            .dispatch(
                owner.clone(),
                Request::query("assets.list", json!({"limit":1})),
            )
            .await,
    );
    view(
        f.list(
            &owner,
            json!({"limit":64,"replace_snapshot":assets["snapshot_id"]}),
        )
        .await,
    );
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .entries
            .contains_key(assets["snapshot_id"].as_str().unwrap())
    );
    let catalog = view(f.list(&owner, json!({"limit":1})).await);
    view(
        f.list(
            &owner,
            json!({"limit":64,"replace_snapshot":catalog["snapshot_id"]}),
        )
        .await,
    );
    failed(
        f.list(&owner, json!({"limit":1,"cursor":catalog["next_cursor"]}))
            .await,
        "SNAPSHOT_EXPIRED",
    );
    // The legacy inventory admission remains early, even for an unretained page.
    for _ in 0..3 {
        view(
            f.service
                .dispatch(
                    owner.clone(),
                    Request::query("assets.list", json!({"limit":1})),
                )
                .await,
        );
    }
    failed(
        f.service
            .dispatch(
                owner.clone(),
                Request::query("assets.list", json!({"limit":64})),
            )
            .await,
        "RESOURCE_LIMIT",
    );
    view(f.list(&owner, json!({"limit":64})).await);
    failed(f.list(&owner, json!({"limit":1})).await, "RESOURCE_LIMIT");

    unrelated_inventories().await;
    quota_matrix().await;
}

async fn unrelated_inventories() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    f.project(&owner, "Catalog navigation").await;
    // Storage-only summary fixtures. These do not execute or qualify media jobs.
    for index in 0..2 {
        let id = format!("inventory-{index}");
        let asset = super::tests::asset(&id, &owner.principal);
        f.service.store.put(&format!("asset/{id}"), &asset).unwrap();
        let mut plan = Plan {
            cover_add: None,
            cover_edit: None,
            video_signaling: None,
            video_sample_aspect_ratio: None,
            audio_normalization: Vec::new(),
            packet_cut: None,
            subtitle_burn: None,
            audio_edit: None,
            media_join: None,
            video_retime: None,
            avc_export: None,
            nvidia_binding: None,
            added_tracks: Vec::new(),
            execution_limits: None,
            file_times: None,
            schema_version: 1,
            required_rights: None,
            creation_audit: None,
            id: id.clone(),
            creator: owner.principal.clone(),
            hash: String::new(),
            source: asset.clone(),
            output: format!("/private/{id}.mkv"),
            ffmpeg: asset.identity.clone(),
            ffprobe: asset.identity.clone(),
            resolution: nw_domain::mux::CleanResolution {
                action: nw_domain::mux::CleanAction::CopyUnchanged,
                streams: Vec::new(),
                outcomes: Vec::new(),
                reasons: Vec::new(),
                warnings: Vec::new(),
                preservation: Default::default(),
                metadata_patch: None,
                chapter_import: None,
            },
            argv_template: Vec::new(),
            created_at: "0".into(),
            expires_at: "0".into(),
            verification_scope: "Summary fixture only".into(),
        };
        plan.hash = nw_engine::plan_digest(&plan).unwrap();
        let job = Job {
            native_nvidia_closure: None,
            remux_progress: None,
            progress: None,
            file_times: None,
            id: id.clone(),
            creator: owner.principal.clone(),
            plan,
            state: JobState::Succeeded,
            prepared_argv: None,
            prepared_stages: Vec::new(),
            owned_staging: Some(nw_domain::records::StagingIntent {
                job_id: id.clone(),
                directory: "/private/staging".into(),
                payload: "/private/staging/payload".into(),
            }),
            artifact: Some(asset.identity.clone()),
            verification: Some("Summary fixture only".into()),
            error: None,
        };
        f.service.store.put(&format!("job/{id}"), &job).unwrap();
        let publication = Publication {
            read_purpose_version: 1,
            job_id: id.clone(),
            proof: "fixture".into(),
            output: job.plan.output.clone(),
            identity: asset.identity,
            verified: "Summary fixture only".into(),
            published: true,
        };
        f.service
            .store
            .put(&format!("publication/{id}"), &publication)
            .unwrap();
        let batch = nw_domain::batches::Batch {
            schema_version: 1,
            id: id.clone(),
            creator: owner.principal.clone(),
            plan_id: id.clone(),
            plan_hash: job.plan.hash.clone(),
            members: vec![nw_domain::batches::BatchMember {
                index: 0,
                job_id: Some(id.clone()),
            }],
            accepted_at: "0".into(),
        };
        f.service.store.put(&format!("batch/{id}"), &batch).unwrap();
    }
    let mut inventories = Vec::new();
    for command in ["assets.list", "jobs.list", "artifacts.list", "batches.list"] {
        let page = view(
            f.service
                .dispatch(owner.clone(), Request::query(command, json!({"limit":1})))
                .await,
        );
        assert_eq!(page["total_count"], 2);
        assert!(page["next_cursor"].is_string());
        inventories.push((command, page));
    }
    assert_eq!(f.count(), 4);
    for (command, page) in inventories {
        view(
            f.list(
                &owner,
                json!({"limit":64,"replace_snapshot":page["snapshot_id"]}),
            )
            .await,
        );
        assert!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .entries
                .contains_key(page["snapshot_id"].as_str().unwrap())
        );
        view(
            f.service
                .dispatch(
                    owner.clone(),
                    Request::query(command, json!({"limit":1,"cursor":page["next_cursor"]})),
                )
                .await,
        );
        assert_eq!(f.count(), 4);
    }
}

async fn quota_matrix() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let projects = [
        f.project(&owner, "Quota one").await,
        f.project(&owner, "Quota two").await,
    ];
    let mut contexts = Vec::new();
    let mut tickets = Vec::new();
    let mut cursors = Vec::new();
    for index in 0..8 {
        let context = f.profile(&format!("quota-{index}"), &projects).await;
        let ticket = f.ticket(&context, &projects[0], None).await;
        for _ in 0..3 {
            let page = view(f.list(&context, json!({"limit":1})).await);
            assert!(page["next_cursor"].is_string());
            cursors.push((context.clone(), page["next_cursor"].clone()));
        }
        assert_eq!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .principal_count(&context.principal),
            4
        );
        view(f.list(&context, json!({"limit":64})).await);
        failed(
            f.list(&context, json!({"limit":1,"replace_snapshot":"unknown"}))
                .await,
            "RESOURCE_LIMIT",
        );
        tickets.push(ticket);
        contexts.push(context);
    }
    assert_eq!(f.count(), 32);
    assert!(f.service.snapshots.lock().unwrap().bytes() + MAX_PAGE_BYTES < MAX_GLOBAL_BYTES);
    let empty = f.profile("quota-empty", &[]).await;
    view(f.list(&empty, json!({"limit":1})).await);
    for artifact_reader in [&contexts[0], &empty] {
        let page = view(
            f.service
                .dispatch(
                    artifact_reader.clone(),
                    Request::query("artifacts.list", json!({"limit":64})),
                )
                .await,
        );
        assert_eq!(page["total_count"], 0);
        assert!(page["next_cursor"].is_null());
        assert_eq!(f.count(), MAX_SNAPSHOTS);
    }
    view(f.list(&owner, json!({"limit":64})).await);
    failed(f.list(&owner, json!({"limit":1})).await, "RESOURCE_LIMIT");
    // Unknown and foreign handles have the same ordinary admission outcome.
    for replacement in ["unknown", tickets[1].as_str()] {
        failed(
            f.list(
                &contexts[0],
                json!({"limit":1,"replace_snapshot":replacement}),
            )
            .await,
            "RESOURCE_LIMIT",
        );
        assert_eq!(f.count(), 32);
    }
    let (context, cursor) = &cursors[0];
    view(f.list(context, json!({"limit":1,"cursor":cursor})).await);
    assert_eq!(f.count(), 32, "Continuation consumes no new slot");

    // A same-sized project successor has room at the exact count and byte ceilings.
    let accounting_id = cursor.as_str().unwrap().split(':').next().unwrap();
    let padding = {
        let mut cache = f.service.snapshots.lock().unwrap();
        let padding = MAX_GLOBAL_BYTES - MAX_PAGE_BYTES - cache.bytes();
        cache.entries.get_mut(accounting_id).unwrap().bytes += padding;
        padding
    };
    let retiree = tickets[0].clone();
    tickets[0] = f.ticket(context, &projects[0], Some(&retiree)).await;
    assert_ne!(tickets[0], retiree);
    {
        let mut cache = f.service.snapshots.lock().unwrap();
        assert_eq!(cache.count(), MAX_SNAPSHOTS);
        assert_eq!(cache.principal_count(&context.principal), MAX_PER_PRINCIPAL);
        assert_eq!(cache.bytes() + MAX_PAGE_BYTES, MAX_GLOBAL_BYTES);
        assert!(!cache.projects.contains_key(&retiree));
        cache.entries.get_mut(accounting_id).unwrap().bytes -= padding;
    }

    let replacement = view(
        f.list(
            &contexts[0],
            json!({"limit":1,"replace_snapshot":tickets[0]}),
        )
        .await,
    );
    assert_eq!(f.count(), 32);
    assert!(
        !f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&tickets[0])
    );
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .entries
            .contains_key(replacement["snapshot_id"].as_str().unwrap())
    );
    // Retained paged queries are bounded queries, not durable receipt replays.
    failed(
        f.list(
            &contexts[0],
            json!({"limit":1,"replace_snapshot":tickets[0]}),
        )
        .await,
        "RESOURCE_LIMIT",
    );
    view(
        f.list(
            &contexts[0],
            json!({"limit":64,"replace_snapshot":replacement["snapshot_id"]}),
        )
        .await,
    );
    assert_eq!(f.count(), 31);
    let owner_page = view(f.list(&owner, json!({"limit":1})).await);
    assert!(owner_page["next_cursor"].is_string());
    assert_eq!(f.count(), 32);
    // Revoking Read leaves four genuine retained tickets until retirement/expiry;
    // an empty unretained projection must still pass the principal count ceiling.
    f.update(&contexts[1], |input| input["object_grants"] = json!([]))
        .await;
    assert_eq!(
        view(f.list(&contexts[1], json!({"limit":1})).await)["total_count"],
        0
    );
    assert_eq!(f.count(), 32);
    // Accounting fault fixture on a real retained entry: count exemptions never
    // exempt single/empty pages from the independent shared byte ceiling.
    let id = owner_page["snapshot_id"].as_str().unwrap();
    let original_bytes = {
        let mut cache = f.service.snapshots.lock().unwrap();
        let entry = cache.entries.get_mut(id).unwrap();
        let bytes = entry.bytes;
        entry.bytes = MAX_GLOBAL_BYTES;
        bytes
    };
    failed(f.list(&owner, json!({"limit":64})).await, "RESOURCE_LIMIT");
    failed(f.list(&empty, json!({"limit":1})).await, "RESOURCE_LIMIT");
    failed(
        f.service
            .dispatch(
                empty.clone(),
                Request::query("artifacts.list", json!({"limit":64})),
            )
            .await,
        "RESOURCE_LIMIT",
    );
    f.service
        .snapshots
        .lock()
        .unwrap()
        .entries
        .get_mut(id)
        .unwrap()
        .bytes = original_bytes;
    f.update(&empty, |input| {
        input["allowed_command_ids"] = json!(["projects.list"])
    })
    .await;
    failed(
        f.service
            .dispatch(empty, Request::query("artifacts.list", json!({"limit":64})))
            .await,
        "PERMISSION_DENIED",
    );
    assert_eq!(f.count(), MAX_SNAPSHOTS);
}
