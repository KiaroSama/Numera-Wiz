//! Public link and unlink journey with observed schema results.
use super::{
    link_boundaries::{linked_split_right_group_collision, public_link_edges},
    unlink::{public_unlink_edges, unlink_images},
    *,
};

/// Public topology must persist a real group and expand a move from one seed.
pub(super) async fn public_link_producer() {
    async fn write(
        service: &Arc<Service>,
        context: &Context,
        scope: &str,
        project: Option<(&str, &str)>,
        command: &str,
        key: &str,
        params: Value,
    ) -> Response {
        let mut request = Request::query(command, params);
        request.request_id = key.into();
        request.replay_scope = Some(scope.into());
        request.idempotency_key = Some(key.into());
        request.project = project.map(|(id, revision)| ProjectRef {
            id: id.into(),
            expected_revision: Some(revision.into()),
        });
        service.dispatch(context.clone(), request).await
    }
    fn accepted(response: Response) -> Value {
        assert!(response.ok, "Public-link producer acceptance: {response:?}");
        assert!(response.error.is_none(), "{response:?}");
        Uuid::parse_str(response.receipt_id.as_deref().expect("Durable receipt")).unwrap();
        response.result.unwrap()
    }
    fn clip_facts(entity: &EntityEnvelope, ignore_start: bool) -> Value {
        let mut value = serde_json::to_value(entity).unwrap();
        let mut payload: Value = serde_json::from_str(&entity.payload_json).unwrap();
        payload.as_object_mut().unwrap().remove("link_group_id");
        if ignore_start {
            payload.as_object_mut().unwrap().remove("sequence_start");
        }
        let object = value.as_object_mut().unwrap();
        object.remove("payload_sha256");
        object.insert("payload_json".into(), payload);
        value
    }

    let mut conformance = crate::project_schema_batch(
        6,
        &[
            1, 2, 3, 4, 5, 6, 7, 8, 9, 20, 21, 22, 23, 30, 31, 32, 33, 40, 41, 42, 43, 50, 51, 52,
            53, 54, 55,
        ],
    );
    let root = tempfile::tempdir().unwrap();
    let service = Service::open(root.path().join("data"), None).await.unwrap();
    let context = service.owner();
    let scope_response = service
        .dispatch(
            context.clone(),
            Request::query("access.replay_scope.create", json!({})),
        )
        .await;
    assert!(scope_response.ok, "{scope_response:?}");
    assert!(scope_response.receipt_id.is_none(), "{scope_response:?}");
    let scope = scope_response.result.unwrap()["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let created = accepted(
        conformance.capture(
            1,
            "projects.create",
            write(
                &service,
                &context,
                &scope,
                None,
                "projects.create",
                "public-link-red-create",
                json!({"name":"Public two-solid link producer"}),
            )
            .await,
        ),
    );
    let project = ProjectId::parse(created["project_id"].as_str().unwrap()).unwrap();
    let bin = EntityId::parse(created["root_bin_id"].as_str().unwrap()).unwrap();
    assert_eq!(created["revision"], "0");
    let sequence = accepted(conformance.capture(2,"sequences.create",
        write(
            &service,
            &context,
            &scope,
            Some((project.as_str(), "0")),
            "sequences.create",
            "public-link-red-sequence",
            json!({
                "name":"Two video tracks",
                "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
                "tracks":[{"kind":"video","name":"First solid"},{"kind":"video","name":"Second solid"}]
            }),
        )
        .await));
    assert_eq!(sequence["base_revision"], "0");
    assert_eq!(sequence["revision"], "1");
    let sequence_id =
        EntityId::parse(sequence["created"]["sequence_id"].as_str().unwrap()).unwrap();
    let tracks = sequence["created"]["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    let track_ids = tracks
        .iter()
        .map(|track| {
            assert_eq!(track["kind"], "video");
            EntityId::parse(track["id"].as_str().unwrap()).unwrap()
        })
        .collect::<Vec<_>>();
    let mut clip_ids = Vec::new();
    let mut source_ids = Vec::new();
    for (index, revision, next_revision, source_range, sequence_start) in [
        (
            0usize,
            "1",
            "2",
            json!({"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}}),
            json!({"num":"0","den":"1"}),
        ),
        (
            1usize,
            "2",
            "3",
            json!({"start":{"num":"1","den":"1"},"end":{"num":"5","den":"2"}}),
            json!({"num":"1","den":"4"}),
        ),
    ] {
        let placed = accepted(conformance.capture(3 + index as u16,"clips.place",
            write(
                &service,
                &context,
                &scope,
                Some((project.as_str(), revision)),
                "clips.place",
                &format!("public-link-red-place-{index}"),
                json!({
                    "sequence_id":sequence_id,"track_id":track_ids[index],
                    "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                    "source_range":source_range,"sequence_start":sequence_start,"collision":"reject"
                }),
            )
            .await));
        assert_eq!(placed["base_revision"], revision);
        assert_eq!(placed["revision"], next_revision);
        assert_eq!(placed["created"]["clip_ids"].as_array().unwrap().len(), 1);
        clip_ids.push(EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap());
        source_ids.push(EntityId::parse(placed["created"]["source_id"].as_str().unwrap()).unwrap());
    }
    let mut expected_members = clip_ids.clone();
    expected_members.sort();
    let mut identities = vec![
        project.to_string(),
        bin.to_string(),
        sequence_id.to_string(),
    ];
    identities.extend(
        track_ids
            .iter()
            .chain(&source_ids)
            .chain(&clip_ids)
            .map(ToString::to_string),
    );
    let (before_clips, before_nonclips) = {
        let read = service.store.project_read(project.as_str()).unwrap();
        assert_eq!(read.header().revision, Revision(3));
        assert_eq!(read.header().entity_count, 8);
        assert_eq!(read.header().sequence_count, 1);
        assert_eq!(
            read.entity(&bin)
                .unwrap()
                .payload::<Bin>("bin")
                .unwrap()
                .member_count,
            3
        );
        assert_eq!(
            read.entity(&sequence_id)
                .unwrap()
                .payload::<Sequence>("sequence")
                .unwrap()
                .track_count,
            2
        );
        for track_id in &track_ids {
            let track: Track = read.entity(track_id).unwrap().payload("track").unwrap();
            assert_eq!(track.kind, TrackKind::Video);
            assert_eq!(track.grid, nw_domain::time::Rational::new(4, 1).unwrap());
            assert_eq!(track.clip_count, 1);
            assert_eq!(track.sequence_id, sequence_id);
        }
        let clips = clip_ids
            .iter()
            .map(|id| read.entity(id).unwrap())
            .collect::<Vec<_>>();
        for (index, entity) in clips.iter().enumerate() {
            let clip: Clip = entity.payload("clip").unwrap();
            identities.push(clip.occurrence_id.to_string());
            assert_eq!(clip.link_group_id, None);
            assert!(
                !entity
                    .references
                    .iter()
                    .any(|reference| reference.role == "link")
            );
            assert_eq!(entity.owner_id.as_ref(), Some(&track_ids[index]));
            assert_eq!(clip.sequence_id, sequence_id);
            assert_eq!(clip.track_id, track_ids[index]);
            assert_eq!(clip.source_id, source_ids[index]);
            assert_eq!(entity.references.len(), 2);
            assert!(entity.references.iter().any(
                |reference| reference.role == "source" && reference.target == source_ids[index]
            ));
            assert!(
                entity
                    .references
                    .iter()
                    .any(|reference| reference.role == "ownership"
                        && reference.target == track_ids[index])
            );
            assert_eq!(clip.rate, nw_domain::time::Rational::new(1, 1).unwrap());
            assert!(!clip.locked);
        }
        assert_eq!(
            serde_json::to_value(clips[0].payload::<Clip>("clip").unwrap()).unwrap()["source_range"],
            json!({"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}})
        );
        assert_eq!(
            serde_json::to_value(clips[1].payload::<Clip>("clip").unwrap()).unwrap()["source_range"],
            json!({"start":{"num":"1","den":"1"},"end":{"num":"5","den":"2"}})
        );
        let first: Clip = clips[0].payload("clip").unwrap();
        let second: Clip = clips[1].payload("clip").unwrap();
        assert_eq!(
            first.sequence_start,
            nw_domain::time::Rational::new(0, 1).unwrap()
        );
        assert_eq!(
            first.duration,
            nw_domain::time::Rational::new(2, 1).unwrap()
        );
        assert_eq!(
            first.end().unwrap(),
            nw_domain::time::Rational::new(2, 1).unwrap()
        );
        assert_eq!(
            second.sequence_start,
            nw_domain::time::Rational::new(1, 4).unwrap()
        );
        assert_eq!(
            second.duration,
            nw_domain::time::Rational::new(3, 2).unwrap()
        );
        assert_eq!(
            second.end().unwrap(),
            nw_domain::time::Rational::new(7, 4).unwrap()
        );
        let nonclips = std::iter::once(&bin)
            .chain(std::iter::once(&sequence_id))
            .chain(&track_ids)
            .chain(&source_ids)
            .map(|id| (id.clone(), read.raw_entity(id).unwrap().unwrap()))
            .collect::<Vec<_>>();
        (clips, nonclips)
    };
    identities.sort();
    identities.dedup();
    assert_eq!(
        identities.len(),
        11,
        "Project, eight entities and two occurrences must be distinct"
    );

    // Link and Unlink discovery must describe the callable shared producers.
    let listed = service
        .dispatch(context.clone(), Request::query("commands.list", json!({})))
        .await;
    assert!(listed.ok, "{listed:?}");
    assert!(listed.receipt_id.is_none(), "{listed:?}");
    let listing = listed
        .result
        .as_ref()
        .unwrap_or_else(|| panic!("{listed:?}"));
    assert!(listing.is_object(), "{listed:?}");
    assert_eq!(listing["release"], "development_only", "{listed:?}");
    assert_eq!(listing["full_release"], "blocked", "{listed:?}");
    let descriptors = listing["commands"]
        .as_array()
        .unwrap_or_else(|| panic!("{listed:?}"));
    let descriptor = descriptors
        .iter()
        .find(|descriptor| descriptor["id"] == "clips.link")
        .unwrap_or_else(|| panic!("{listed:?}"));
    assert_eq!(descriptor["version"], 1, "{listed:?}");
    assert_eq!(descriptor["state_class"], "durable_mutation", "{listed:?}");
    assert_eq!(
        descriptor["project_context"], "required_write",
        "{listed:?}"
    );
    assert!(descriptor.get("params_schema").is_none(), "{listed:?}");
    let schema = service
        .dispatch(
            context.clone(),
            Request::query("commands.schema", json!({"id":"clips.link"})),
        )
        .await;
    assert!(
        schema.ok && schema.error.is_none() && schema.receipt_id.is_none(),
        "{schema:?}"
    );
    let descriptor = schema.result.as_ref().unwrap();
    assert_eq!(
        descriptor["params_schema"]["additionalProperties"], false,
        "{listed:?}"
    );
    let required = descriptor["params_schema"]["required"]
        .as_array()
        .unwrap_or_else(|| panic!("{listed:?}"));
    assert_eq!(required.len(), 2, "{listed:?}");
    assert!(
        required.contains(&json!("clip_ids")) && required.contains(&json!("link_policy")),
        "{listed:?}"
    );
    let clip_schema = &descriptor["params_schema"]["properties"]["clip_ids"];
    assert_eq!(clip_schema["minItems"], 1, "{listed:?}");
    assert_eq!(clip_schema["maxItems"], 128, "{listed:?}");
    assert_eq!(clip_schema["uniqueItems"], true, "{listed:?}");
    assert_eq!(
        descriptor["params_schema"]["$defs"]["LinkPolicy"]["enum"],
        json!(["expand"]),
        "{listed:?}"
    );
    let registered = commands::descriptor("clips.link").unwrap_or_else(|| panic!("{listed:?}"));
    assert_eq!(
        serde_json::to_value(registered).unwrap(),
        *descriptor,
        "{listed:?}"
    );
    assert_eq!(
        commands::registry()
            .iter()
            .filter(|row| row.id == "clips.link")
            .count(),
        1,
        "{listed:?}"
    );
    {
        let command = "clips.unlink";
        let descriptor = descriptors
            .iter()
            .find(|row| row["id"] == command)
            .unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!(descriptor["version"], 1, "{listed:?}");
        assert_eq!(descriptor["descriptor_schema_version"], 2, "{listed:?}");
        assert_eq!(descriptor["state_class"], "durable_mutation", "{listed:?}");
        assert_eq!(
            descriptor["project_context"], "required_write",
            "{listed:?}"
        );
        assert!(descriptor.get("result_schema").is_none(), "{listed:?}");
        let schema = service
            .dispatch(
                context.clone(),
                Request::query("commands.schema", json!({"id":command})),
            )
            .await;
        assert!(
            schema.ok && schema.error.is_none() && schema.receipt_id.is_none(),
            "{schema:?}"
        );
        let descriptor = schema.result.as_ref().unwrap();
        assert!(
            descriptor
                .get("result_schema")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|schema| !schema.is_empty()),
            "{listed:?}"
        );
        let params = &descriptor["params_schema"];
        assert_eq!(params["additionalProperties"], false, "{listed:?}");
        let required = params["required"]
            .as_array()
            .unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!(required.len(), 2, "{listed:?}");
        assert!(
            required.contains(&json!("clip_ids")) && required.contains(&json!("link_policy")),
            "{listed:?}"
        );
        assert_eq!(
            params["properties"]["clip_ids"]["minItems"], 1,
            "{listed:?}"
        );
        assert_eq!(
            params["properties"]["clip_ids"]["maxItems"], 128,
            "{listed:?}"
        );
        assert_eq!(
            params["properties"]["clip_ids"]["uniqueItems"], true,
            "{listed:?}"
        );
        assert_eq!(
            params["$defs"]["LinkPolicy"]["enum"],
            json!(["expand"]),
            "{listed:?}"
        );
        assert!(commands::ACTIVE_COMMANDS.contains(&command), "{listed:?}");
        let registered = commands::descriptor(command).unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!(
            serde_json::to_value(registered).unwrap(),
            *descriptor,
            "{listed:?}"
        );
        assert_eq!(
            commands::registry()
                .iter()
                .filter(|row| row.id == command)
                .count(),
            1,
            "{listed:?}"
        );
    }

    // The prior hosted A failure was this real Link request's UNKNOWN_COMMAND.
    let linked = accepted(
        conformance.capture(
            5,
            "clips.link",
            write(
                &service,
                &context,
                &scope,
                Some((project.as_str(), "3")),
                "clips.link",
                "public-link-red-link",
                json!({"clip_ids":clip_ids,"link_policy":"expand"}),
            )
            .await,
        ),
    );
    assert_eq!(linked["project_id"], project.as_str());
    assert_eq!(linked["base_revision"], "3");
    assert_eq!(linked["revision"], "4");
    OperationId::parse(linked["operation_id"].as_str().unwrap()).unwrap();
    assert!(linked.get("no_change").is_none());
    let group = EntityId::parse(linked["created"]["link_group_id"].as_str().unwrap()).unwrap();
    assert!(!identities.contains(&group.to_string()));
    assert_eq!(
        linked["created"],
        json!({"link_group_id":group,"clip_ids":expected_members})
    );
    assert_eq!(linked["changed_ids"], json!(expected_members));
    {
        let read = service.store.project_read(project.as_str()).unwrap();
        assert_eq!(read.header().revision, Revision(4));
        assert_eq!(read.header().entity_count, 8);
        assert!(read.raw_entity(&group).unwrap().is_none());
        assert_eq!(read.dependents(&group, 128).unwrap(), expected_members);
        for before in &before_clips {
            let after = read.entity(&before.id).unwrap();
            let clip: Clip = after.payload("clip").unwrap();
            assert_eq!(clip.link_group_id.as_ref(), Some(&group));
            assert_eq!(clip_facts(&after, false), clip_facts(before, false));
            assert!(
                !after
                    .references
                    .iter()
                    .any(|reference| reference.role == "link")
            );
        }
        for (id, raw) in &before_nonclips {
            assert_eq!(read.raw_entity(id).unwrap().as_ref(), Some(raw));
        }
    }
    let moved = accepted(conformance.capture(6,"clips.move",
        write(
            &service,
            &context,
            &scope,
            Some((project.as_str(), "4")),
            "clips.move",
            "public-link-red-single-seed-move",
            json!({"clip_ids":[clip_ids[0]],"delta":{"num":"1","den":"4"},"collision":"reject","link_policy":"expand"}),
        )
        .await));
    assert_eq!(moved["project_id"], project.as_str());
    assert_eq!(moved["base_revision"], "4");
    assert_eq!(moved["revision"], "5");
    assert_eq!(moved["changed_ids"], json!(expected_members));
    OperationId::parse(moved["operation_id"].as_str().unwrap()).unwrap();
    assert!(moved.get("no_change").is_none());
    let read = service.store.project_read(project.as_str()).unwrap();
    assert_eq!(read.header().revision, Revision(5));
    assert_eq!(read.header().entity_count, 8);
    assert!(read.raw_entity(&group).unwrap().is_none());
    assert_eq!(read.dependents(&group, 128).unwrap(), expected_members);
    for before in &before_clips {
        let after = read.entity(&before.id).unwrap();
        assert_eq!(
            after
                .payload::<Clip>("clip")
                .unwrap()
                .link_group_id
                .as_ref(),
            Some(&group)
        );
        assert_eq!(clip_facts(&after, true), clip_facts(before, true));
    }
    let first: Clip = read.entity(&clip_ids[0]).unwrap().payload("clip").unwrap();
    let second: Clip = read.entity(&clip_ids[1]).unwrap().payload("clip").unwrap();
    assert_eq!(
        first.sequence_start,
        nw_domain::time::Rational::new(1, 4).unwrap()
    );
    assert_eq!(
        first.end().unwrap(),
        nw_domain::time::Rational::new(9, 4).unwrap()
    );
    assert_eq!(
        second.sequence_start,
        nw_domain::time::Rational::new(1, 2).unwrap()
    );
    assert_eq!(
        second.end().unwrap(),
        nw_domain::time::Rational::new(2, 1).unwrap()
    );
    assert_eq!(
        second
            .sequence_start
            .checked_sub(first.sequence_start)
            .unwrap(),
        nw_domain::time::Rational::new(1, 4).unwrap()
    );
    for (id, raw) in &before_nonclips {
        assert_eq!(read.raw_entity(id).unwrap().as_ref(), Some(raw));
    }
    let moved_clips = clip_ids
        .iter()
        .map(|id| read.entity(id).unwrap())
        .collect::<Vec<_>>();
    drop(read);
    public_link_edges(&mut conformance).await;

    let before_unlink = unlink_images(&service, &project, &clip_ids, std::slice::from_ref(&group));
    // Actual hosted missing-handler RED reached this public request after every Link oracle.
    let unlinked = accepted(
        conformance.capture(
            7,
            "clips.unlink",
            write(
                &service,
                &context,
                &scope,
                Some((project.as_str(), "5")),
                "clips.unlink",
                "public-link-red-unlink",
                json!({"clip_ids":[clip_ids[1]],"link_policy":"expand"}),
            )
            .await,
        ),
    );
    assert_eq!(unlinked["project_id"], project.as_str());
    assert_eq!(unlinked["base_revision"], "5");
    assert_eq!(unlinked["revision"], "6");
    OperationId::parse(unlinked["operation_id"].as_str().unwrap()).unwrap();
    assert!(unlinked.get("no_change").is_none());
    assert_eq!(unlinked["created"], json!({"clip_ids":expected_members}));
    assert_eq!(unlinked["changed_ids"], json!(expected_members));
    let read = service.store.project_read(project.as_str()).unwrap();
    assert_eq!(read.header().revision, Revision(6));
    assert_eq!(read.header().entity_count, 8);
    assert!(read.raw_entity(&group).unwrap().is_none());
    assert!(read.dependents(&group, 128).unwrap().is_empty());
    for before in &moved_clips {
        let after = read.entity(&before.id).unwrap();
        assert_eq!(after.payload::<Clip>("clip").unwrap().link_group_id, None);
        assert_eq!(clip_facts(&after, false), clip_facts(before, false));
        assert!(
            !after
                .references
                .iter()
                .any(|reference| reference.role == "link")
        );
    }
    for (id, raw) in &before_nonclips {
        assert_eq!(read.raw_entity(id).unwrap().as_ref(), Some(raw));
    }
    drop(read);
    let after_unlink = unlink_images(&service, &project, &clip_ids, std::slice::from_ref(&group));
    let undone = accepted(
        conformance.capture(
            8,
            "history.undo",
            write(
                &service,
                &context,
                &scope,
                Some((project.as_str(), "6")),
                "history.undo",
                "public-unlink-undo",
                json!({}),
            )
            .await,
        ),
    );
    assert_eq!(undone["base_revision"], "6");
    assert_eq!(undone["revision"], "7");
    assert_eq!(
        unlink_images(&service, &project, &clip_ids, std::slice::from_ref(&group)),
        before_unlink
    );
    let restored = service.store.project_read(project.as_str()).unwrap();
    assert_eq!(restored.header().entity_count, 8);
    assert_eq!(restored.dependents(&group, 128).unwrap(), expected_members);
    for id in &clip_ids {
        assert_eq!(
            restored
                .entity(id)
                .unwrap()
                .payload::<Clip>("clip")
                .unwrap()
                .link_group_id
                .as_ref(),
            Some(&group)
        );
    }
    drop(restored);
    let redone = accepted(
        conformance.capture(
            9,
            "history.redo",
            write(
                &service,
                &context,
                &scope,
                Some((project.as_str(), "7")),
                "history.redo",
                "public-unlink-redo",
                json!({}),
            )
            .await,
        ),
    );
    assert_eq!(redone["base_revision"], "7");
    assert_eq!(redone["revision"], "8");
    assert_eq!(
        unlink_images(&service, &project, &clip_ids, std::slice::from_ref(&group)),
        after_unlink
    );
    assert_eq!(
        service
            .store
            .project_read(project.as_str())
            .unwrap()
            .header()
            .entity_count,
        8
    );
    public_unlink_edges(&mut conformance).await;
    linked_split_right_group_collision().await;
    conformance.reject_copy(50, 5, |v| {
        let item = v["created"]["clip_ids"][0].clone();
        v["created"]["clip_ids"] = json!([item.clone(), item]);
    });
    conformance.reject_copy(51, 7, |v| {
        let item = v["created"]["clip_ids"][0].clone();
        v["created"]["clip_ids"] = json!([item.clone(), item]);
    });
    conformance.reject_copy(52, 21, |v| {
        v["no_change"] = json!(false);
    });
    conformance.reject_copy(53, 40, |v| {
        v["no_change"] = Value::Null;
    });
    conformance.reject_copy(54, 40, |v| {
        v.as_object_mut().unwrap().remove("no_change");
    });
    conformance.reject_copy(55, 40, |v| {
        v["changed_ids"] = json!([v["project_id"].clone()]);
    });
    conformance.finish().await;
}
