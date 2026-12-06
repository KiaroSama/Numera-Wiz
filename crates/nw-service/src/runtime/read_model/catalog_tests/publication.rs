//! Verify cursor and publication behavior across policy changes and cancellation.
use super::*;

pub(in super::super) async fn cursor_and_publication() {
    // The unchanged reaper may block on the cache mutex held by a phase seam.
    // Keep another worker available for real policy updates; do not change the
    // original test attribute or production reaper to accommodate the fixture.
    tokio::task::spawn_blocking(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
            .block_on(cursor_and_publication_cases());
    })
    .await
    .unwrap();
}

async fn cursor_and_publication_cases() {
    let f = Fixture::new().await;
    let owner = f.service.owner();
    let projects = [
        f.project(&owner, "Pinned one").await,
        f.project(&owner, "Pinned two").await,
    ];
    let reader = f.profile("cursor", &projects).await;
    let other = f.profile("cursor-other", &projects).await;
    let first = view(f.list(&reader, json!({"limit":1})).await);
    let cursor = first["next_cursor"].as_str().unwrap();
    for (context, params) in [
        (&other, json!({"limit":1,"cursor":cursor})),
        (&owner, json!({"limit":1,"cursor":cursor})),
        (&reader, json!({"limit":2,"cursor":cursor})),
        (&reader, json!({"limit":1,"cursor":format!("{cursor}x")})),
    ] {
        failed(f.list(context, params).await, "SNAPSHOT_EXPIRED");
    }
    for command in ["assets.list", "jobs.list", "artifacts.list", "batches.list"] {
        failed(
            f.service
                .dispatch(
                    reader.clone(),
                    Request::query(command, json!({"limit":1,"cursor":cursor})),
                )
                .await,
            "SNAPSHOT_EXPIRED",
        );
    }
    for params in [
        json!({"limit":0}),
        json!({"limit":513}),
        json!({"limit":1,"cursor":cursor,"replace_snapshot":first["snapshot_id"]}),
        json!({"cursor":"x".repeat(257)}),
        json!({"replace_snapshot":"x".repeat(129)}),
    ] {
        failed(f.list(&reader, params).await, "VALIDATION_ERROR");
    }
    let later = f.project(&owner, "After capture").await;
    let remaining = projects
        .iter()
        .find(|id| first["items"][0]["id"] != id.as_str())
        .unwrap();
    let changed = f.write_project(&owner, "sequences.create", json!({"name":"Pinned header change",
        "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
        "tracks":[{"kind":"video","name":"Video"}]}), Some(ProjectRef { id:remaining.clone(), expected_revision:Some("0".into()) })).await;
    assert_eq!(changed["revision"], "1");
    let continued = view(f.list(&reader, json!({"limit":1,"cursor":cursor})).await);
    assert_eq!(continued["snapshot_id"], first["snapshot_id"]);
    assert_eq!(continued["total_count"], 2);
    assert_eq!(continued["items"][0]["id"], remaining.as_str());
    assert_eq!(continued["items"][0]["revision"], "0");
    assert!(!continued.to_string().contains(&later));
    let latest = view(f.list(&reader, json!({"limit":64})).await);
    assert_eq!(
        latest["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == remaining.as_str())
            .unwrap()["revision"],
        "1"
    );
    f.update(&reader, |input| {
        input["allowed_command_ids"]
            .as_array_mut()
            .unwrap()
            .push(json!("commands.list"))
    })
    .await;
    failed(
        f.list(&reader, json!({"limit":1,"cursor":cursor})).await,
        "SNAPSHOT_EXPIRED",
    );
    view(
        f.list(
            &reader,
            json!({"limit":64,"replace_snapshot":first["snapshot_id"]}),
        )
        .await,
    );
    let fresh = view(f.list(&reader, json!({"limit":1})).await);
    f.service
        .snapshots
        .lock()
        .unwrap()
        .entries
        .get_mut(fresh["snapshot_id"].as_str().unwrap())
        .unwrap()
        .created = Instant::now() - Duration::from_secs(31);
    failed(
        f.list(&reader, json!({"limit":1,"cursor":fresh["next_cursor"]}))
            .await,
        "SNAPSHOT_EXPIRED",
    );

    // Post-dispatch denial must precede retirement, even with a valid old ticket.
    for discovery in [false, true] {
        let reader = f.profile("cursor", &projects).await;
        let ticket = f.ticket(&reader, &projects[0], None).await;
        let (ready, resume) = pause(&f.service, CatalogPhase::Entry);
        let worker = f.service.clone();
        let context = reader.clone();
        let token = ticket.clone();
        let task = tokio::spawn(async move {
            worker
                .dispatch(
                    context,
                    Request::query(
                        "projects.list",
                        json!({"limit":64,"replace_snapshot":token}),
                    ),
                )
                .await
        });
        reached(ready).await;
        tokio::time::timeout(
            Duration::from_secs(5),
            f.update(&reader, |input| {
                input["allowed_command_ids"] = json!(["access.replay_scope.create"]);
                if discovery {
                    input["mode"] = json!("discovery");
                    input["object_grants"] = json!([]);
                    input["owned_object_access"] = json!(false);
                    input["read_roots"] = json!([]);
                }
            }),
        )
        .await
        .expect("Policy update blocked by query");
        resume.send(false).unwrap();
        failed(finish(task).await, "PERMISSION_DENIED");
        assert!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket)
        );
        failed(
            f.list(&reader, json!({"limit":64,"replace_snapshot":ticket}))
                .await,
            "PERMISSION_DENIED",
        );
        assert!(
            f.service
                .snapshots
                .lock()
                .unwrap()
                .projects
                .contains_key(&ticket)
        );
        let reader = f.profile("cursor", &projects).await;
        view(
            f.list(&reader, json!({"limit":64,"replace_snapshot":ticket}))
                .await,
        );
    }
    let reader = f.profile("cursor", &projects).await;
    let ticket = f.ticket(&reader, &projects[0], None).await;
    let cancellation = CancellationToken::new();
    let token = cancellation.clone();
    let (ready, resume) = pause(&f.service, CatalogPhase::Entry);
    let worker = f.service.clone();
    let context = reader.clone();
    let replacement = ticket.clone();
    let task = tokio::spawn(async move {
        worker
            .dispatch_cancel(
                context,
                Request::query(
                    "projects.list",
                    json!({"limit":64,"replace_snapshot":replacement}),
                ),
                token,
            )
            .await
    });
    reached(ready).await;
    cancellation.cancel();
    resume.send(false).unwrap();
    failed(finish(task).await, "CANCELLED");
    assert!(
        f.service
            .snapshots
            .lock()
            .unwrap()
            .projects
            .contains_key(&ticket)
    );
    view(
        f.list(&reader, json!({"limit":64,"replace_snapshot":ticket}))
            .await,
    );
    publication_races(&f, &projects).await;
}

async fn publication_races(f: &Fixture, projects: &[String]) {
    // Empty entry/final, after the last rendered row, and cursor publication.
    for (phase, empty, continuation) in [
        (CatalogPhase::Entry, true, false),
        (CatalogPhase::Fresh, true, false),
        (CatalogPhase::Fresh, false, false),
        (CatalogPhase::Cursor, false, true),
    ] {
        for action in ["cancel", "expire", "revoke", "disable", "revision", "edit"] {
            if phase == CatalogPhase::Entry && action != "cancel" {
                continue;
            }
            if action == "edit" && empty {
                continue;
            }
            let reader = f
                .profile("publication", if empty { &[] } else { projects })
                .await;
            if action == "edit" {
                f.update(&reader, |input| {
                    input["object_grants"] = json!(
                        projects
                            .iter()
                            .map(|id| {
                                json!({"kind":"project","id":id,"actions":["read","edit"]})
                            })
                            .collect::<Vec<_>>()
                    );
                })
                .await;
            }
            let first = if continuation {
                Some(view(f.list(&reader, json!({"limit":1})).await))
            } else {
                None
            };
            let before = f.count();
            let params = first.as_ref().map_or(
                json!({"limit":1}),
                |page| json!({"limit":1,"cursor":page["next_cursor"]}),
            );
            let cancellation = CancellationToken::new();
            let token = cancellation.clone();
            let (ready, resume) = pause(&f.service, phase);
            let worker = f.service.clone();
            let context = reader.clone();
            let task = tokio::spawn(async move {
                worker
                    .dispatch_cancel(context, Request::query("projects.list", params), token)
                    .await
            });
            reached(ready).await;
            match action {
                "cancel" => cancellation.cancel(),
                "revoke" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| {
                        input["allowed_command_ids"] = json!(["access.replay_scope.create"])
                    }),
                )
                .await
                .expect("Revocation blocked by cache mutex"),
                "disable" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| input["enabled"] = json!(false)),
                )
                .await
                .expect("Profile revocation blocked by cache mutex"),
                "revision" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| input["object_grants"] = json!([])),
                )
                .await
                .expect("Policy revision blocked by cache mutex"),
                "edit" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| {
                        input["object_grants"] = json!(
                            projects
                                .iter()
                                .map(|id| { json!({"kind":"project","id":id,"actions":["read"]}) })
                                .collect::<Vec<_>>()
                        );
                    }),
                )
                .await
                .expect("Edit revocation blocked by cache mutex"),
                "expire" => {}
                _ => unreachable!(),
            }
            resume.send(action == "expire").unwrap();
            let expected = match action {
                "cancel" => "CANCELLED",
                "revoke" | "disable" => "PERMISSION_DENIED",
                _ => "SNAPSHOT_EXPIRED",
            };
            failed(finish(task).await, expected);
            assert_eq!(
                f.count(),
                before,
                "Final rejection must not retain a new catalog"
            );
            let reader = f.profile("publication", projects).await;
            if let Some(first) = first {
                view(
                    f.list(
                        &reader,
                        json!({"limit":64,"replace_snapshot":first["snapshot_id"]}),
                    )
                    .await,
                );
            }
        }
    }
}
