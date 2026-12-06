//! Verify command metadata at the publication and discovery race boundaries.
use super::*;

fn metadata_query(project: &str, params: Value) -> Request {
    let mut request = Request::query("projects.inspect", params);
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    request
}

async fn metadata_sequence(
    f: &Fixture,
    owner: &Context,
    project: &str,
    revision: &str,
    name: &str,
) {
    let result = f.write_project(owner, "sequences.create", json!({"name":name,
        "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
        "tracks":[{"kind":"video","name":"Video"}]}),
        Some(ProjectRef { id:project.into(), expected_revision:Some(revision.into()) })).await;
    assert!(result["revision"].is_string());
}

fn metadata_busy(response: &Response) -> bool {
    !response.ok
        && response.result.is_none()
        && response.receipt_id.is_none()
        && response.error.as_ref().is_some_and(|error| {
            error.code == "RESOURCE_LIMIT"
                && error.message == "Snapshot service is busy; retry the query"
        })
}

// Only this concurrent metadata consumer retries the query's explicit mutex-busy
// refusal. Capacity, expiry, cancellation and policy failures are never retried.
// Eight attempts add at most seven10ms delays inside the unchanged race deadlines.
async fn metadata_available(
    service: &Arc<Service>,
    context: Context,
    request: Request,
    cancellation: CancellationToken,
) -> Response {
    assert_eq!(request.command.id, "projects.inspect");
    for attempt in 0..8 {
        let response = service
            .dispatch_cancel(context.clone(), request.clone(), cancellation.clone())
            .await;
        if !metadata_busy(&response) || cancellation.is_cancelled() || attempt == 7 {
            return response;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    unreachable!("The last bounded attempt returns its actual response")
}

pub(super) async fn metadata_publication_races() {
    // Establish the precise retryable condition using the actual retained mutex;
    // a refused query must not allocate a ticket or mutate retained bindings.
    {
        let f = Fixture::new().await;
        let owner = f.service.owner();
        let project = f.project(&owner, "Snapshot busy consumer").await;
        let request = metadata_query(&project, json!({"projection":"summary"}));
        let response = {
            let held = f.service.snapshots.lock().unwrap();
            let before = held.count();
            let error = f
                .service
                .project_query(&owner, &request, &CancellationToken::new())
                .unwrap_err();
            let response = Response::error(&request.request_id, error);
            assert!(metadata_busy(&response), "{response:?}");
            assert_eq!(held.count(), before);
            response
        };
        view(metadata_available(&f.service, owner, request, CancellationToken::new()).await);
        let mut unrelated = response;
        unrelated.error.as_mut().unwrap().message = "Snapshot capacity exhausted".into();
        assert!(!metadata_busy(&unrelated));
        unrelated.error.as_mut().unwrap().code = "SNAPSHOT_EXPIRED".into();
        assert!(!metadata_busy(&unrelated));
    }
    for phase in [
        CatalogPhase::ProjectFresh,
        CatalogPhase::ProjectReused,
        CatalogPhase::ProjectCursor,
    ] {
        for change in ["cancel", "expire", "read", "edit", "command", "disable"] {
            let f = Fixture::new().await;
            let owner = f.service.owner();
            let project = f.project(&owner, "Coherent metadata").await;
            metadata_sequence(&f, &owner, &project, "0", "A").await;
            metadata_sequence(&f, &owner, &project, "1", "B").await;
            let bin = view(
                metadata_available(
                    &f.service,
                    owner.clone(),
                    metadata_query(&project, json!({"projection":"summary"})),
                    CancellationToken::new(),
                )
                .await,
            )["root_bin_id"]
                .clone();
            let reader = f
                .profile("r2-publication", std::slice::from_ref(&project))
                .await;
            f.update(
                &reader,
                |input| {
                    input["object_grants"] =
                        json!([{"kind":"project","id":project,"actions":["read","edit"]}])
                },
            )
            .await;
            let (ticket, params) = if phase == CatalogPhase::ProjectFresh {
                (None, json!({"projection":"summary"}))
            } else if phase == CatalogPhase::ProjectReused {
                let summary = view(
                    metadata_available(
                        &f.service,
                        reader.clone(),
                        metadata_query(
                            &project,
                            json!({"projection":"summary","replace_snapshot":null}),
                        ),
                        CancellationToken::new(),
                    )
                    .await,
                );
                let ticket = summary["snapshot_id"].as_str().unwrap().to_owned();
                assert!(
                    f.service
                        .snapshots
                        .lock()
                        .unwrap()
                        .projects
                        .contains_key(&ticket)
                );
                metadata_sequence(&f, &owner, &project, "2", "C").await;
                let pinned = view(
                    metadata_available(
                        &f.service,
                        reader.clone(),
                        metadata_query(
                            &project,
                            json!({"projection":"entity","entity_id":bin,"revision":"2"}),
                        ),
                        CancellationToken::new(),
                    )
                    .await,
                );
                assert_eq!(pinned["project_revision"], "2");
                assert_eq!(pinned["authorization"]["observed_project_revision"], "3");
                assert_eq!(pinned["entity"]["member_count"], 2);
                (
                    Some(ticket),
                    json!({"projection":"bin_page","bin_id":bin,"revision":"2","limit":64}),
                )
            } else {
                let first = view(
                    metadata_available(
                        &f.service,
                        reader.clone(),
                        metadata_query(
                            &project,
                            json!({"projection":"bin_page","bin_id":bin,"limit":1}),
                        ),
                        CancellationToken::new(),
                    )
                    .await,
                );
                assert!(first["next_cursor"].is_string());
                metadata_sequence(&f, &owner, &project, "2", "C").await;
                let params = json!({"projection":"bin_page","bin_id":bin,"limit":1,"cursor":first["next_cursor"]});
                let pinned = view(
                    metadata_available(
                        &f.service,
                        reader.clone(),
                        metadata_query(&project, params.clone()),
                        CancellationToken::new(),
                    )
                    .await,
                );
                assert_eq!(pinned["project_revision"], "2");
                assert_eq!(pinned["authorization"]["observed_project_revision"], "3");
                assert_eq!(pinned["total_count"], 2);
                (
                    Some(first["snapshot_id"].as_str().unwrap().to_owned()),
                    params,
                )
            };
            let before = f.count();
            let bindings = ticket
                .as_ref()
                .map(|id| f.service.snapshots.lock().unwrap().projects[id].binding_count());
            let cancellation = CancellationToken::new();
            let token = cancellation.clone();
            let (ready, resume) = pause(&f.service, phase);
            let service = f.service.clone();
            let context = reader.clone();
            let request = metadata_query(&project, params);
            let task =
                tokio::spawn(
                    async move { metadata_available(&service, context, request, token).await },
                );
            reached(ready).await;
            match change {
                "cancel" => cancellation.cancel(),
                "read" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| {
                        // Public policies require Read on every grant; revoke the whole grant.
                        input["object_grants"] = json!([])
                    }),
                )
                .await
                .expect("R2_READ_REVOCATION_BLOCKED"),
                "edit" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| {
                        input["object_grants"] =
                            json!([{"kind":"project","id":project,"actions":["read"]}])
                    }),
                )
                .await
                .expect("R2_EDIT_REVOCATION_BLOCKED"),
                "command" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| {
                        input["allowed_command_ids"]
                            .as_array_mut()
                            .unwrap()
                            .retain(|id| id != "projects.inspect")
                    }),
                )
                .await
                .expect("R2_COMMAND_REVOCATION_BLOCKED"),
                "disable" => tokio::time::timeout(
                    Duration::from_secs(5),
                    f.update(&reader, |input| input["enabled"] = json!(false)),
                )
                .await
                .expect("R2_POLICY_DISABLE_BLOCKED"),
                "expire" => {}
                _ => unreachable!(),
            }
            resume.send(change == "expire").unwrap();
            let response = finish(task).await;
            assert!(response.result.is_none() && response.receipt_id.is_none());
            failed(
                response,
                match change {
                    "cancel" => "CANCELLED",
                    "disable" => "PERMISSION_DENIED",
                    _ => "SNAPSHOT_EXPIRED",
                },
            );
            assert_eq!(f.count(), before, "R2_REJECTED_PUBLICATION_RETAINED_TICKET");
            if let Some(id) = ticket {
                assert_eq!(
                    Some(f.service.snapshots.lock().unwrap().projects[&id].binding_count()),
                    bindings,
                    "R2_REJECTED_PUBLICATION_ADDED_BINDING"
                );
            }
        }
    }
    for change in ["cancel", "command", "disable", "revision"] {
        let f = Fixture::new().await;
        let owner = f.service.owner();
        let project = f.project(&owner, "Discovery publication").await;
        let reader = f
            .profile("r2-discovery-publication", std::slice::from_ref(&project))
            .await;
        f.update(&reader, |input| {
            input["allowed_command_ids"]
                .as_array_mut()
                .unwrap()
                .push(json!("commands.list"))
        })
        .await;
        let (ready, resume) = pause(&f.service, CatalogPhase::DiscoveryPublication);
        let token = CancellationToken::new();
        let cancellation = token.clone();
        let service = f.service.clone();
        let context = reader.clone();
        let task = tokio::spawn(async move {
            service
                .dispatch_cancel(context, Request::query("commands.list", json!({})), token)
                .await
        });
        reached(ready).await;
        match change {
            "cancel" => cancellation.cancel(),
            "command" => tokio::time::timeout(
                Duration::from_secs(5),
                f.update(&reader, |input| {
                    input["allowed_command_ids"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|id| id != "commands.list")
                }),
            )
            .await
            .expect("R2_DISCOVERY_REVOKE_BLOCKED"),
            "disable" => tokio::time::timeout(
                Duration::from_secs(5),
                f.update(&reader, |input| input["enabled"] = json!(false)),
            )
            .await
            .expect("R2_DISCOVERY_DISABLE_BLOCKED"),
            "revision" => tokio::time::timeout(
                Duration::from_secs(5),
                f.update(&reader, |input| input["owned_object_access"] = json!(true)),
            )
            .await
            .expect("R2_DISCOVERY_REVISION_BLOCKED"),
            _ => unreachable!(),
        }
        resume.send(false).unwrap();
        let response = finish(task).await;
        assert!(response.result.is_none());
        failed(
            response,
            if change == "cancel" {
                "CANCELLED"
            } else {
                "PERMISSION_DENIED"
            },
        );
    }
}
