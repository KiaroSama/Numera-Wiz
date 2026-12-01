//! Review regressions use isolated projects and retain the original test entrypoints.
#[path = "regression_tests/asset_presets.rs"]
mod asset_presets;
#[path = "regression_tests/clipboard.rs"]
mod clipboard;
#[path = "regression_tests/package_plan.rs"]
mod package_plan;
#[path = "regression_tests/picture_effect_contracts.rs"]
mod picture_effect_contracts;
#[path = "regression_tests/notes.rs"]
mod project_notes;
#[path = "regression_tests/relink.rs"]
mod relink;
#[path = "regression_tests/relocate.rs"]
mod relocate;
#[path = "regression_tests/shortcut_map.rs"]
mod shortcut_map;
#[path = "regression_tests/source_patch.rs"]
mod source_patch;
#[path = "regression_tests/viewport.rs"]
mod viewport_session;
use super::*;
use nw_domain::commands::ProjectRef;
use nw_domain::projects::edit::ProjectRead;

struct Fixture {
    service: Arc<Service>,
    context: Context,
    scope: String,
    project: ProjectId,
    clips: Vec<EntityId>,
    sources: Vec<EntityId>,
    _root: tempfile::TempDir,
}
impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let context = service.owner();
        let scope = service
            .store
            .issue_scope_with_clock(&context.principal, || service.clock.now())
            .unwrap();
        let mut create = Request::query("projects.create", json!({"name":"Review regression"}));
        create.replay_scope = Some(scope.clone());
        create.idempotency_key = Some("review-project".into());
        let response = service.dispatch(context.clone(), create).await;
        assert!(response.ok, "{:?}", response.error);
        let project =
            ProjectId::parse(response.result.unwrap()["project_id"].as_str().unwrap()).unwrap();
        let mut fixture = Self {
            service,
            context,
            scope,
            project,
            clips: Vec::new(),
            sources: Vec::new(),
            _root: root,
        };
        let mut sequences = Vec::new();
        for number in 0..2 {
            let request = fixture.request("sequences.create", &format!("review-sequence-{number}"), json!({
                "name":format!("Sequence {number}"),
                "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
                "tracks":[{"kind":"video","name":"First"},{"kind":"video","name":"Second"}]
            }));
            let response = fixture
                .service
                .dispatch(fixture.context.clone(), request)
                .await;
            assert!(response.ok, "{:?}", response.error);
            sequences.push(response.result.unwrap()["created"].clone());
        }
        for (number, sequence, track, start) in [
            (0usize, 0usize, 0usize, 0i64),
            (1, 0, 0, 4),
            (2, 0, 1, 0),
            (3, 1, 0, 0),
        ] {
            let request = fixture.request("clips.place", &format!("review-place-{number}"), json!({
                "sequence_id":sequences[sequence]["sequence_id"],"track_id":sequences[sequence]["tracks"][track]["id"],
                "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                "sequence_start":{"num":start.to_string(),"den":"1"},"collision":"reject"
            }));
            let response = fixture
                .service
                .dispatch(fixture.context.clone(), request)
                .await;
            assert!(response.ok, "{:?}", response.error);
            let result = response.result.unwrap();
            fixture
                .clips
                .push(EntityId::parse(result["created"]["clip_ids"][0].as_str().unwrap()).unwrap());
            fixture
                .sources
                .push(EntityId::parse(result["created"]["source_id"].as_str().unwrap()).unwrap());
        }
        fixture
    }
    fn request(&self, command: &str, key: &str, params: Value) -> Request {
        let revision = self
            .service
            .store
            .project_read(self.project.as_str())
            .unwrap()
            .header()
            .revision;
        let mut request = Request::query(command, params);
        request.project = Some(ProjectRef {
            id: self.project.to_string(),
            expected_revision: Some(revision.to_string()),
        });
        request.replay_scope = Some(self.scope.clone());
        request.idempotency_key = Some(key.into());
        request
    }
    fn move_request(&self, clip: usize, delta: i64, key: &str) -> Request {
        self.request("clips.move", key, json!({"clip_ids":[self.clips[clip]],"delta":{"num":delta.to_string(),"den":"4"},"collision":"reject","link_policy":"expand"}))
    }
    fn raw(&self, id: &EntityId) -> String {
        self.service
            .store
            .project_read(self.project.as_str())
            .unwrap()
            .raw_entity(id)
            .unwrap()
            .unwrap()
    }
    fn entity(&self, id: &EntityId) -> EntityEnvelope {
        serde_json::from_str(&self.raw(id)).unwrap()
    }
    fn history_hash(&self) -> String {
        self.service
            .store
            .project_fact_hash(&format!("project-history/{}", self.project))
            .unwrap()
    }
    /// Simulate a retained future producer's envelope using the actual index transaction,
    /// so ancestor-scope regressions exercise index_rows instead of hand-building its answer.
    fn install_future_envelope(&self, entity: EntityEnvelope) {
        self.install_envelopes(vec![entity]);
    }
    fn install_envelopes(&self, entities: Vec<EntityEnvelope>) {
        let read = self
            .service
            .store
            .project_read(self.project.as_str())
            .unwrap();
        let request =
            self.move_request(0, 0, &format!("install-fixture-{}", read.header().revision));
        let changes = entities
            .into_iter()
            .map(|entity| EntityChange {
                before: read.raw_entity(&entity.id).unwrap(),
                after: Some(entity.bytes().unwrap()),
                id: entity.id,
            })
            .collect();
        let prepared = ProjectCommit {
            header: read.header().clone(),
            expected_header: Some(read.header_raw().into()),
            patch: ProjectPatch { changes },
            operation_id: OperationId::parse(Uuid::new_v4().to_string()).unwrap(),
            history_action: HistoryAction::Normal,
            created: json!({}),
            expected_records: Vec::new(),
        };
        drop(read);
        self.service
            .store
            .commit_project_with_clock(&self.context.principal, &request, prepared, || {
                self.service.clock.now()
            })
            .unwrap();
    }
    fn through_edit_query(&self, clip: &Clip) -> Request {
        let revision = self
            .service
            .store
            .project_read(self.project.as_str())
            .unwrap()
            .header()
            .revision;
        let mut request = Request::query(
            through_edits::COMMAND,
            json!({
                "sequence_id":clip.sequence_id,"track_id":clip.track_id,"revision":revision,
                "range":{"start":{"num":"1","den":"2"},"end":{"num":"1","den":"1"}}
            }),
        );
        request.project = Some(ProjectRef {
            id: self.project.to_string(),
            expected_revision: None,
        });
        request
    }
    async fn list_through_edits(&self, request: Request) -> Value {
        let before = self.history_hash();
        let response = self.service.dispatch(self.context.clone(), request).await;
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_none());
        assert_eq!(before, self.history_hash());
        response.result.unwrap()["candidates"].clone()
    }
    async fn accept(&self, request: Request) -> Value {
        let response = self.service.dispatch(self.context.clone(), request).await;
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_some());
        response.result.unwrap()
    }
    async fn accept_observed(
        &self,
        conformance: &mut crate::schema_validation::Batch,
        id: u16,
        request: Request,
    ) -> Value {
        let command = request.command.id.clone();
        let response = self.service.dispatch(self.context.clone(), request).await;
        conformance.observe(id, &command, &response);
        assert!(response.ok, "{:?}", response.error);
        assert!(response.receipt_id.is_some());
        response.result.unwrap()
    }
    async fn reject_unchanged(&self, request: Request, code: &str) {
        let before = self
            .service
            .store
            .project_read(self.project.as_str())
            .unwrap()
            .header_raw()
            .to_owned();
        let history = self.history_hash();
        let response = self
            .service
            .dispatch(self.context.clone(), request.clone())
            .await;
        assert_eq!(response.error.unwrap().code, code);
        assert!(response.receipt_id.is_none());
        assert_eq!(
            self.service
                .store
                .project_read(self.project.as_str())
                .unwrap()
                .header_raw(),
            before
        );
        assert_eq!(self.history_hash(), history);
        assert!(
            self.service
                .store
                .replay_with_clock(&self.context.principal, &request, || self
                    .service
                    .clock
                    .now())
                .unwrap()
                .is_none()
        );
    }
    async fn expect_blocked(&self, clip: usize, key: &str, failures: &mut Vec<String>) {
        for delta in [1, 0] {
            let key = format!("{key}-delta-{delta}");
            let before = self
                .service
                .store
                .project_read(self.project.as_str())
                .unwrap()
                .header_raw()
                .to_owned();
            let entity_before = self.raw(&self.clips[clip]);
            let history_before = self.history_hash();
            let request = self.move_request(clip, delta, &key);
            let response = self
                .service
                .dispatch(self.context.clone(), request.clone())
                .await;
            let code = response
                .error
                .as_ref()
                .map(|e| e.code.as_str())
                .unwrap_or("accepted");
            let recognized = [
                "PROJECT_READ_ONLY",
                "UNSUPPORTED_SEMANTIC_NODE",
                "OBJECT_NOT_FOUND",
                "PROJECT_CORRUPT",
                "VALIDATION_ERROR",
            ]
            .contains(&code);
            let current = self
                .service
                .store
                .project_read(self.project.as_str())
                .unwrap();
            let unchanged = current.header_raw() == before
                && self.raw(&self.clips[clip]) == entity_before
                && self.history_hash() == history_before;
            let no_receipt = self
                .service
                .store
                .replay_with_clock(&self.context.principal, &request, || {
                    self.service.clock.now()
                })
                .unwrap()
                .is_none();
            if response.ok
                || !recognized
                || response.receipt_id.is_some()
                || !unchanged
                || !no_receipt
            {
                failures.push(format!(
                    "{key}: result={code}, unchanged={unchanged}, no_receipt={no_receipt}"
                ));
            }
        }
    }
}

pub(in crate::runtime) async fn compatibility_and_zero_delta() {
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

pub(in crate::runtime) async fn linked_edits() {
    let mut conformance = crate::project_schema_batch(
        5,
        &[
            1, 2, 3, 4, 5, 6, 7, 20, 21, 22, 23, 24, 30, 31, 32, 33, 34, 35, 40, 41, 42, 43, 44, 45,
        ],
    );
    clip_effects_preserve_history(&mut conformance).await;
    dip_to_black_keeps_both_clips_atomic().await;
    relocate::cases().await;
    source_patch::cases().await;
    clipboard::cases().await;
    project_notes::survive_other_edits().await;
    relink::cases().await;
    package_plan::direct_collection_observes_one_revision_without_disclosing_source_paths().await;
    shortcut_map::cases().await;
    asset_presets::cases().await;
    viewport_session::cases().await;

    let fixture = Fixture::new().await;
    let group = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let mut first = fixture.entity(&fixture.clips[0]);
    let mut second = fixture.entity(&fixture.clips[2]);
    for entity in [&mut first, &mut second] {
        let mut clip: Clip = entity.payload("clip").unwrap();
        clip.link_group_id = Some(group.clone());
        entity.update(&clip).unwrap();
    }
    // A one-way edge exercises incoming expansion when selecting its target.
    first.references.push(EntityReference {
        role: "link".into(),
        target: second.id.clone(),
    });
    fixture.install_envelopes(vec![first, second]);
    let mut locked = fixture.entity(&fixture.clips[0]);
    let mut clip: Clip = locked.payload("clip").unwrap();
    clip.locked = true;
    locked.update(&clip).unwrap();
    fixture.install_future_envelope(locked.clone());
    fixture
        .reject_unchanged(fixture.move_request(2, 1, "linked-locked"), "ENTITY_LOCKED")
        .await;
    fixture
        .reject_unchanged(
            fixture.move_request(2, 0, "linked-locked-zero"),
            "ENTITY_LOCKED",
        )
        .await;
    clip.locked = false;
    locked.update(&clip).unwrap();
    fixture.install_future_envelope(locked);
    fixture.reject_unchanged(fixture.request("clips.split","linked-off-grid",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"1","den":"3"},"link_policy":"expand"})),"OFF_GRID").await;
    let boundary=fixture.accept_observed(&mut conformance,1,fixture.request("clips.split","linked-boundary",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"0","den":"1"},"link_policy":"expand"}))).await;
    assert_eq!(boundary["no_change"], true);
    let moved = fixture
        .accept_observed(
            &mut conformance,
            2,
            fixture.move_request(2, 1, "linked-incoming-move"),
        )
        .await;
    assert_eq!(moved["changed_ids"].as_array().unwrap().len(), 2);
    for id in [&fixture.clips[0], &fixture.clips[2]] {
        assert_eq!(
            fixture
                .entity(id)
                .payload::<Clip>("clip")
                .unwrap()
                .sequence_start,
            nw_domain::time::Rational::new(1, 4).unwrap()
        );
    }
    let split=fixture.accept_observed(&mut conformance,3,fixture.request("clips.split","linked-split",json!({"clip_id":fixture.clips[2],"at_sequence":{"num":"3","den":"4"},"link_policy":"expand"}))).await;
    let right_ids = split["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntityId::parse(id.as_str().unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(right_ids.len(), 2);
    let right_entities = right_ids
        .iter()
        .map(|id| fixture.entity(id))
        .collect::<Vec<_>>();
    let right_group = right_entities[0]
        .payload::<Clip>("clip")
        .unwrap()
        .link_group_id
        .unwrap();
    assert_ne!(right_group, group);
    for right in &right_entities {
        let right_clip: Clip = right.payload("clip").unwrap();
        assert_eq!(right_clip.link_group_id.as_ref(), Some(&right_group));
        let left_id = [&fixture.clips[0], &fixture.clips[2]]
            .into_iter()
            .find(|id| {
                fixture
                    .entity(id)
                    .payload::<Clip>("clip")
                    .unwrap()
                    .source_id
                    == right_clip.source_id
            })
            .unwrap();
        let left: Clip = fixture.entity(left_id).payload("clip").unwrap();
        assert_eq!(left.link_group_id.as_ref(), Some(&group));
        assert_eq!(left.source_range.start, nw_domain::time::Rational::ZERO);
        assert_eq!(left.source_range.end, right_clip.source_range.start);
        assert_eq!(
            right_clip.source_range.end,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
        assert_eq!(left.end().unwrap(), right_clip.sequence_start);
        assert_ne!(left.occurrence_id, right_clip.occurrence_id);
        for reference in right.references.iter().filter(|r| r.role == "link") {
            assert!(
                right_ids.contains(&reference.target),
                "Right split edge must target the right closure"
            );
        }
    }
    // Remove explicit right edges after proving their remapping: the following
    // move/lift must now expand the shared group index on its own.
    let unchanged_right = right_entities
        .iter()
        .find(|entity| {
            !entity
                .references
                .iter()
                .any(|reference| reference.role == "link")
        })
        .unwrap();
    let unchanged_id = unchanged_right.id.clone();
    let unchanged_bytes = fixture.raw(&unchanged_id);
    // Only the source of the one-way edge changes; its target is already group-only.
    let grouped_only = right_entities
        .into_iter()
        .filter(|entity| {
            entity
                .references
                .iter()
                .any(|reference| reference.role == "link")
        })
        .map(|mut entity| {
            entity
                .references
                .retain(|reference| reference.role != "link");
            entity
        })
        .collect::<Vec<_>>();
    assert_eq!(
        grouped_only.len(),
        1,
        "Exactly the one-way explicit edge must be removed"
    );
    fixture.install_envelopes(grouped_only);
    assert_eq!(fixture.raw(&unchanged_id), unchanged_bytes);
    for id in &right_ids {
        let entity = fixture.entity(id);
        assert!(
            !entity
                .references
                .iter()
                .any(|reference| reference.role == "link")
        );
        assert_eq!(
            entity
                .payload::<Clip>("clip")
                .unwrap()
                .link_group_id
                .as_ref(),
            Some(&right_group)
        );
    }
    let left_bytes = [
        fixture.raw(&fixture.clips[0]),
        fixture.raw(&fixture.clips[2]),
    ];
    let moved=fixture.accept_observed(&mut conformance,4,fixture.request("clips.move","right-group-move",json!({"clip_ids":[right_ids[0]],"delta":{"num":"1","den":"4"},"collision":"reject","link_policy":"expand"}))).await;
    assert_eq!(moved["changed_ids"].as_array().unwrap().len(), 2);
    assert_eq!(
        [
            fixture.raw(&fixture.clips[0]),
            fixture.raw(&fixture.clips[2])
        ],
        left_bytes
    );
    let right_before = right_ids
        .iter()
        .map(|id| fixture.raw(id))
        .collect::<Vec<_>>();
    fixture
        .accept_observed(
            &mut conformance,
            5,
            fixture.request(
                "clips.remove",
                "right-group-lift",
                json!({"clip_ids":[right_ids[0]],"mode":"lift","link_policy":"expand"}),
            ),
        )
        .await;
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    for id in &right_ids {
        assert!(read.raw_entity(id).unwrap().is_none());
    }
    for id in &fixture.sources {
        assert!(read.raw_entity(id).unwrap().is_some());
    }
    drop(read);
    fixture
        .accept_observed(
            &mut conformance,
            6,
            fixture.request("history.undo", "right-group-restore", json!({})),
        )
        .await;
    for (id, before) in right_ids.iter().zip(right_before) {
        assert_eq!(fixture.raw(id), before);
    }

    let different = Fixture::new().await;
    let mut first = different.entity(&different.clips[0]);
    let mut second = different.entity(&different.clips[2]);
    first.references.push(EntityReference {
        role: "link".into(),
        target: second.id.clone(),
    });
    let mut shorter: Clip = second.payload("clip").unwrap();
    shorter.duration = nw_domain::time::Rational::new(1, 2).unwrap();
    shorter.source_range.end = shorter.duration;
    second.update(&shorter).unwrap();
    different.install_envelopes(vec![first, second]);
    let incoming = different
        .accept_observed(
            &mut conformance,
            7,
            different.move_request(2, 1, "incoming-edge-without-group"),
        )
        .await;
    assert_eq!(incoming["changed_ids"].as_array().unwrap().len(), 2);
    different.reject_unchanged(different.request("clips.split","linked-non-interior",json!({"clip_id":different.clips[0],"at_sequence":{"num":"1","den":"1"},"link_policy":"expand"})),"VALIDATION_ERROR").await;
    let input = |head, tail| json!({"clip_ids":[right_ids[0]],"head":head,"tail":tail,"link_policy":"expand"});
    let quarter = nw_domain::time::Rational::new(1, 4).unwrap();
    let zero = nw_domain::time::Rational::ZERO;
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.trim",
                "consumes-linked-clips",
                input(quarter, quarter),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let before: Vec<_> = right_ids.iter().map(|id| fixture.raw(id)).collect();
    let trimmed = fixture
        .accept(fixture.request("clips.trim", "trim-linked-head", input(quarter, zero)))
        .await;
    assert_eq!(trimmed["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in right_ids.iter().zip(&before) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let actual: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(
            actual.sequence_start,
            original.sequence_start.checked_add(quarter).unwrap()
        );
        assert_eq!(
            actual.source_range.start,
            original.source_range.start.checked_add(quarter).unwrap()
        );
        assert_eq!(actual.source_range.end, original.source_range.end);
        assert_eq!(actual.duration, quarter);
        assert_eq!(actual.occurrence_id, original.occurrence_id);
        assert_eq!(actual.link_group_id, original.link_group_id);
    }
    let noop = fixture
        .accept(fixture.request("clips.trim", "trim-no-change", input(zero, zero)))
        .await;
    assert_eq!(noop["no_change"], true);
    fixture
        .accept(fixture.request("history.undo", "trim-linked-undo", json!({})))
        .await;
    for (id, raw) in right_ids.iter().zip(before) {
        assert_eq!(fixture.raw(id), raw);
    }
    let before_slip: Vec<_> = right_ids.iter().map(|id| fixture.raw(id)).collect();
    let slip = |num: &str, den: &str| {
        json!({
            "clip_ids":[right_ids[0]],"delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    for (key, offset, error) in [
        ("slip-before-source", slip("-1", "1"), "VALIDATION_ERROR"),
        ("slip-off-grid", slip("1", "8"), "OFF_GRID"),
    ] {
        fixture
            .reject_unchanged(fixture.request("clips.slip", key, offset), error)
            .await;
    }
    let slipped = fixture
        .accept(fixture.request("clips.slip", "slip-linked-back", slip("-1", "4")))
        .await;
    assert_eq!(slipped["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in right_ids.iter().zip(&before_slip) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(current.source_range.start, quarter);
        assert_eq!(
            current.source_range.end,
            nw_domain::time::Rational::new(3, 4).unwrap()
        );
        assert_eq!(current.sequence_start, original.sequence_start);
        assert_eq!(current.duration, original.duration);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
    }
    let no_slip = fixture
        .accept(fixture.request("clips.slip", "slip-zero", slip("0", "1")))
        .await;
    assert_eq!(no_slip["no_change"], true);
    fixture
        .accept(fixture.request("history.undo", "slip-undo", json!({})))
        .await;
    for (id, raw) in right_ids.iter().zip(before_slip) {
        assert_eq!(fixture.raw(id), raw);
    }
    let through = Fixture::new().await;
    through
        .accept(through.request(
            "clips.link",
            "link-through-edit",
            json!({
                "clip_ids":[through.clips[0],through.clips[2]],"link_policy":"expand"
            }),
        ))
        .await;
    let first_ids = [&through.clips[0], &through.clips[2]];
    let before_split: Vec<_> = first_ids.iter().map(|id| through.entity(id)).collect();
    let split = through.accept(through.request("clips.split", "split-through-edit", json!({
        "clip_id":through.clips[0],"at_sequence":{"num":"1","den":"2"},"link_policy":"expand"
    }))).await;
    let right_ids: Vec<_> = split["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntityId::parse(id.as_str().unwrap().to_owned()).unwrap())
        .collect();
    let left_clip: Clip = before_split[0].payload("clip").unwrap();
    let right = right_ids
        .iter()
        .find(|id| {
            through.entity(id).payload::<Clip>("clip").unwrap().track_id == left_clip.track_id
        })
        .unwrap();
    let query = through.through_edit_query(&left_clip);
    let candidate = json!([{
        "left_id":through.clips[0],"right_id":right,"boundary":{"num":"1","den":"2"}
    }]);
    assert_eq!(through.list_through_edits(query.clone()).await, candidate);
    let mut before_cut = query.clone();
    before_cut.params["range"] = json!({"start":{"num":"0","den":"1"},"end":{"num":"1","den":"2"}});
    assert_eq!(through.list_through_edits(before_cut).await, json!([]));

    let linked_clip = through
        .entity(first_ids[1])
        .payload::<Clip>("clip")
        .unwrap();
    through
        .accept(through.request(
            "tracks.set_locked",
            "lock-through-linked-track",
            json!({"track_id":linked_clip.track_id,"locked":true}),
        ))
        .await;
    let stale = through
        .service
        .dispatch(through.context.clone(), query)
        .await;
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
    assert_eq!(
        through
            .list_through_edits(through.through_edit_query(&left_clip))
            .await,
        json!([])
    );
    through
        .accept(through.request("history.undo", "unlock-through-linked-track", json!({})))
        .await;
    assert_eq!(
        through
            .list_through_edits(through.through_edit_query(&left_clip))
            .await,
        candidate
    );
    through
        .reject_unchanged(
            through.request(
                "clips.join_through_edit",
                "refuse-different-source",
                json!({
                    "left_id":through.clips[0],"right_id":through.clips[1]
                }),
            ),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    let split_images: Vec<_> = first_ids
        .into_iter()
        .chain(right_ids.iter())
        .map(|id| (id.clone(), through.raw(id)))
        .collect();
    let roll = |num: &str, den: &str| {
        json!({
            "left_id":first_ids[0],"right_id":right,"delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    through
        .reject_unchanged(
            through.request("clips.roll", "roll-off-grid", roll("1", "8")),
            "OFF_GRID",
        )
        .await;
    let unchanged = through
        .accept(through.request("clips.roll", "roll-zero", roll("0", "1")))
        .await;
    assert_eq!(unchanged["no_change"], true);
    let rolled = through
        .accept(through.request("clips.roll", "roll-linked-cut", roll("1", "4")))
        .await;
    assert_eq!(rolled["changed_ids"].as_array().unwrap().len(), 4);
    let cut = nw_domain::time::Rational::new(3, 4).unwrap();
    for (id, raw) in &split_images {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = through.entity(id).payload("clip").unwrap();
        assert_eq!(current.source_id, original.source_id);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
        if first_ids.contains(&id) {
            assert_eq!(current.sequence_start, original.sequence_start);
            assert_eq!(current.end().unwrap(), cut);
            assert_eq!(current.source_range.end, cut);
        } else {
            assert_eq!(current.sequence_start, cut);
            assert_eq!(current.end().unwrap(), original.end().unwrap());
            assert_eq!(current.source_range.start, cut);
        }
    }
    through
        .accept(through.request("history.undo", "undo-linked-roll", json!({})))
        .await;
    for (id, raw) in &split_images {
        assert_eq!(through.raw(id), *raw);
    }
    let joined = through
        .accept(through.request(
            "clips.join_through_edit",
            "join-original-halves",
            json!({
                "left_id":through.clips[0],"right_id":right
            }),
        ))
        .await;
    assert_eq!(joined["changed_ids"].as_array().unwrap().len(), 6);
    for original in before_split {
        let before: Clip = original.payload("clip").unwrap();
        let after: Clip = through.entity(&original.id).payload("clip").unwrap();
        assert_eq!(after.source_range, before.source_range);
        assert_eq!(after.sequence_start, before.sequence_start);
        assert_eq!(after.duration, before.duration);
        assert_eq!(after.occurrence_id, before.occurrence_id);
        assert_eq!(after.link_group_id, before.link_group_id);
    }
    {
        let read = through
            .service
            .store
            .project_read(through.project.as_str())
            .unwrap();
        assert!(
            right_ids
                .iter()
                .all(|id| read.raw_entity(id).unwrap().is_none())
        );
    }
    through
        .accept(through.request("history.undo", "restore-through-split", json!({})))
        .await;
    for (id, raw) in split_images {
        assert_eq!(through.raw(&id), raw);
    }
    let gap_fixture = Fixture::new().await;
    let left: Clip = gap_fixture
        .entity(&gap_fixture.clips[1])
        .payload("clip")
        .unwrap();
    let right: Clip = gap_fixture
        .entity(&gap_fixture.clips[2])
        .payload("clip")
        .unwrap();
    gap_fixture
        .accept(gap_fixture.move_request(2, 16, "move-gap-linked-tail"))
        .await;
    gap_fixture
        .accept(gap_fixture.request(
            "clips.link",
            "link-gap-tail",
            json!({
                "clip_ids":[gap_fixture.clips[1],gap_fixture.clips[2]],"link_policy":"expand"
            }),
        ))
        .await;
    let close_gap = |tracks, start| {
        json!({
            "sequence_id":left.sequence_id,"track_ids":tracks,
            "range":{"start":{"num":start,"den":"1"},"end":{"num":"4","den":"1"}}
        })
    };
    let both = [&left.track_id, &right.track_id];
    gap_fixture
        .reject_unchanged(
            gap_fixture.request("timeline.remove_gap", "gap-not-empty", close_gap(both, "0")),
            "GAP_NOT_EMPTY",
        )
        .await;
    gap_fixture
        .reject_unchanged(
            gap_fixture.request(
                "timeline.remove_gap",
                "gap-link-outside",
                close_gap([&left.track_id, &left.track_id], "1"),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let mut one_track = close_gap(both, "1");
    one_track["track_ids"] = json!([left.track_id]);
    gap_fixture
        .reject_unchanged(
            gap_fixture.request("timeline.remove_gap", "gap-link-other-track", one_track),
            "LINKED_TRACKS_REQUIRED",
        )
        .await;
    let before: Vec<_> = gap_fixture.clips[1..3]
        .iter()
        .map(|id| gap_fixture.raw(id))
        .collect();
    let actual = gap_fixture
        .accept(gap_fixture.request("timeline.remove_gap", "close-gap", close_gap(both, "1")))
        .await;
    assert_eq!(actual["changed_ids"].as_array().unwrap().len(), 2);
    for (id, raw) in gap_fixture.clips[1..3].iter().zip(&before) {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let after: Clip = gap_fixture.entity(id).payload("clip").unwrap();
        assert_eq!(
            after.sequence_start,
            nw_domain::time::Rational::new(1, 1).unwrap()
        );
        assert_eq!(after.source_range, original.source_range);
        assert_eq!(after.duration, original.duration);
        assert_eq!(after.link_group_id, original.link_group_id);
    }
    gap_fixture
        .accept(gap_fixture.request("history.undo", "undo-close-gap", json!({})))
        .await;
    for (id, raw) in gap_fixture.clips[1..3].iter().zip(before) {
        assert_eq!(gap_fixture.raw(id), raw);
    }
    let mixer = Fixture::new().await;
    let sequence = mixer.accept(mixer.request("sequences.create", "setup-audio-gain", json!({
        "name":"Gain fixture","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"audio","name":"Bus"},{"kind":"video","name":"Video"}]
    }))).await;
    let audio = EntityId::parse(
        sequence["created"]["tracks"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
    )
    .unwrap();
    let picture = &sequence["created"]["tracks"][1]["id"];
    let original = mixer.raw(&audio);
    mixer
        .reject_unchanged(
            mixer.request(
                "mixer.set_track_gain",
                "reject-picture-gain",
                json!({"track_id":picture,"gain_centidb":600}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    mixer
        .reject_unchanged(
            mixer.request(
                "mixer.set_track_gain",
                "reject-overgain",
                json!({"track_id":audio,"gain_centidb":3000}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let adjusted = mixer
        .accept(mixer.request(
            "mixer.set_track_gain",
            "attenuate-bus",
            json!({"track_id":audio,"gain_centidb":-2000}),
        ))
        .await;
    assert_eq!(adjusted["changed_ids"], json!([audio]));
    let track = mixer.entity(&audio);
    assert_eq!(track.kind_version, 2);
    assert_eq!(track.track_gain_centidb().unwrap(), -2000);
    {
        let payload: Track = track.payload("track").unwrap();
        let read = mixer
            .service
            .store
            .project_read(mixer.project.as_str())
            .unwrap();
        let rows = read
            .track_page(&payload.sequence_id, None, 16, 65536)
            .unwrap();
        let projected = rows
            .items
            .iter()
            .find(|row| row["id"] == audio.as_str())
            .unwrap();
        assert_eq!(projected["gain_centidb"], -2000);
    }
    let changed = mixer.raw(&audio);
    mixer
        .accept(mixer.request("history.undo", "restore-unity-gain", json!({})))
        .await;
    assert_eq!(mixer.raw(&audio), original);
    mixer
        .accept(mixer.request("history.redo", "restore-track-attenuation", json!({})))
        .await;
    assert_eq!(mixer.raw(&audio), changed);
    mixer
        .accept(mixer.request(
            "mixer.set_track_gain",
            "reset-track-level",
            json!({"track_id":audio,"gain_centidb":0}),
        ))
        .await;
    assert_eq!(mixer.raw(&audio), original);
    let track_fixture = Fixture::new().await;
    let clip: Clip = track_fixture
        .entity(&track_fixture.clips[0])
        .payload("clip")
        .unwrap();
    let original_track = track_fixture.raw(&clip.track_id);
    let disable = json!({"track_id":clip.track_id,"enabled":false});
    let changed = track_fixture
        .accept(track_fixture.request("tracks.set_enabled", "disable-video-track", disable.clone()))
        .await;
    assert_eq!(changed["changed_ids"], json!([clip.track_id]));
    assert!(!track_fixture.entity(&clip.track_id).enabled);
    let read = track_fixture
        .service
        .store
        .project_read(track_fixture.project.as_str())
        .unwrap();
    let tracks = read
        .track_page(&clip.sequence_id, None, 16, 64 * 1024)
        .unwrap();
    let track = tracks
        .items
        .iter()
        .find(|row| row["id"] == clip.track_id.as_str())
        .unwrap();
    assert_eq!(track["enabled"], false);
    let capture = nw_domain::media::capture_mixed_frame(
        &read,
        &clip.sequence_id,
        read.header().revision,
        clip.sequence_start,
    )
    .unwrap();
    assert!(capture.tracks.iter().all(|track| track.id != clip.track_id));
    drop(read);
    let noop = track_fixture
        .accept(track_fixture.request("tracks.set_enabled", "already-disabled", disable))
        .await;
    assert_eq!(noop["no_change"], true);
    track_fixture
        .accept(track_fixture.request("history.undo", "enable-video-track-undo", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    let set_lock = |locked| json!({"track_id":clip.track_id,"locked":locked});
    let locked = track_fixture
        .accept(track_fixture.request("tracks.set_locked", "lock-picture-track", set_lock(true)))
        .await;
    assert_eq!(locked["changed_ids"], json!([clip.track_id]));
    let raw_locked = track_fixture.raw(&clip.track_id);
    let mut forged = track_fixture.entity(&clip.track_id);
    let mut forged_track: Track = forged.payload("track").unwrap();
    assert!(forged_track.locked);
    {
        let read = track_fixture
            .service
            .store
            .project_read(track_fixture.project.as_str())
            .unwrap();
        let rows = read
            .track_page(&clip.sequence_id, None, 16, 65_536)
            .unwrap();
        let projected = rows
            .items
            .iter()
            .find(|row| row["id"] == clip.track_id.as_str())
            .unwrap();
        assert_eq!(projected["locked"], true);
        forged_track.locked = false;
        forged.label = "Changed alongside the lock".into();
        forged.update(&forged_track).unwrap();
        let patch = ProjectPatch {
            changes: vec![EntityChange {
                id: clip.track_id.clone(),
                before: Some(raw_locked.clone()),
                after: Some(forged.bytes().unwrap()),
            }],
        };
        assert_eq!(
            nw_domain::projects::edit::check_compatibility(&read, &patch)
                .unwrap_err()
                .code,
            "ENTITY_LOCKED"
        );
    }
    track_fixture
        .reject_unchanged(
            track_fixture.request(
                "tracks.set_enabled",
                "reject-disable-locked-track",
                json!({"track_id":clip.track_id,"enabled":false}),
            ),
            "ENTITY_LOCKED",
        )
        .await;
    let unchanged = track_fixture
        .accept(track_fixture.request(
            "tracks.set_locked",
            "already-locked-picture-track",
            set_lock(true),
        ))
        .await;
    assert_eq!(unchanged["no_change"], true);
    track_fixture
        .accept(track_fixture.request("history.undo", "undo-picture-track-lock", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    track_fixture
        .accept(track_fixture.request("history.redo", "redo-picture-track-lock", json!({})))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), raw_locked);
    track_fixture
        .accept(track_fixture.request("tracks.set_locked", "unlock-picture-track", set_lock(false)))
        .await;
    assert_eq!(track_fixture.raw(&clip.track_id), original_track);
    conformance.reject_copy(20, 1, |v| {
        v["no_change"] = json!(false);
    });
    conformance.reject_copy(21, 1, |v| {
        v["no_change"] = Value::Null;
    });
    conformance.reject_copy(22, 1, |v| {
        v.as_object_mut().unwrap().remove("no_change");
    });
    conformance.reject_copy(23, 1, |v| {
        v["changed_ids"] = json!([v["project_id"].clone()]);
    });
    conformance.reject_copy(24, 3, |v| {
        v["created"]["no_change"] = json!(true);
    });
    conformance.finish().await;
    slide_moves_linked_clips_between_fixed_outer_edges().await;
    clip_locks_change_only_the_linked_lock_flags().await;
}

async fn dip_to_black_keeps_both_clips_atomic() {
    use nw_domain::projects::transitions::{ADD, REMOVE};
    let fixture = Fixture::new().await;
    let left = &fixture.clips[0];
    let right = &fixture.clips[1];
    let params = json!({"outgoing_clip":left,"incoming_clip":right,"frames_per_side":2});
    fixture
        .reject_unchanged(
            fixture.request(ADD, "reject-gap", params.clone()),
            "VALIDATION_ERROR",
        )
        .await;
    fixture
        .accept(fixture.move_request(1, -12, "make-adjacent"))
        .await;
    let plain = (fixture.raw(left), fixture.raw(right));
    let add = fixture.request(ADD, "attach-dip", params);
    let placed = fixture.accept(add.clone()).await;
    assert_eq!(fixture.accept(add).await, placed);
    let id = placed["created"]["transition_id"].as_str().unwrap();
    for clip in [left, right] {
        assert_eq!(
            fixture.entity(clip).clip_effects().unwrap()[0].id.as_str(),
            id
        );
    }
    let attached = (fixture.raw(left), fixture.raw(right));
    fixture
        .reject_unchanged(
            fixture.move_request(1, 1, "reject-unpaired-move"),
            "TRANSITION_ATTACHED",
        )
        .await;
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.remove",
                "reject-single-arm-removal",
                json!({"clip_id":right,"effect_id":id}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), attached);
    fixture
        .accept(fixture.request(
            REMOVE,
            "remove-pair-from-incoming",
            json!({"clip_id":right,"transition_id":id}),
        ))
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), plain);
    fixture
        .accept(fixture.request("history.undo", "restore-transition", json!({})))
        .await;
    assert_eq!((fixture.raw(left), fixture.raw(right)), attached);
}

async fn clip_effects_preserve_history(conformance: &mut crate::schema_validation::Batch) {
    let fixture = Fixture::new().await;
    let clip = &fixture.clips[0];
    fixture.reject_unchanged(fixture.request(
        "effects.add", "reject-full-canvas-crop", json!({
            "clip_id":clip,
            "effect":{"capability_id":"nw.video.mask.crop","bypass":false,
                "margins":{"left_basis_points":4000,"top_basis_points":0,"right_basis_points":6000,"bottom_basis_points":0}},
        }),
    ), "VALIDATION_ERROR").await;
    let mut previous_clip = fixture.entity(clip);
    let keys = json!([
        {"id":Uuid::new_v4().to_string(),"source_time":{"num":"0","den":"1"},"enabled":false},
        {"id":Uuid::new_v4().to_string(),"source_time":{"num":"1","den":"2"},"enabled":true}
    ]);
    let effect = json!({
        "capability_id":"nw.video.color.invert_channels",
        "channels":"red", "mix_basis_points":10000, "bypass":false, "enable_keys":keys
    });
    let add = fixture.request(
        "effects.add",
        "add-invert",
        json!({"clip_id":clip,"effect":effect}),
    );
    let created = fixture.accept(add.clone()).await;
    let after_add = fixture.raw(clip);
    let effect_id = &created["created"]["effect_id"];
    assert_eq!(fixture.accept(add).await, created);
    let entity = fixture.entity(clip);
    assert_eq!(entity.kind_version, 2);
    let stack = entity.clip_effects().unwrap();
    assert_eq!(Some(stack[0].id.as_str()), effect_id.as_str());
    assert!(!stack[0].effect.enabled_at(nw_domain::time::Rational::ZERO));
    assert!(
        stack[0]
            .effect
            .enabled_at(nw_domain::time::Rational::new(1, 2).unwrap())
    );

    let mut malformed = effect.clone();
    malformed["enable_keys"].as_array_mut().unwrap().reverse();
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.update",
                "invalid-keys",
                json!({"clip_id":clip,"effect_id":effect_id,"effect":malformed}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    assert_eq!(fixture.raw(clip), after_add);
    let split = fixture
        .accept(fixture.request(
            "clips.split",
            "split-invert",
            json!({
                "clip_id":clip,"at_sequence":{"num":"1","den":"2"},"link_policy":"expand"
            }),
        ))
        .await;
    let right =
        EntityId::parse(split["created"]["clip_ids"][0].as_str().unwrap().to_owned()).unwrap();
    assert_eq!(fixture.entity(&right).clip_effects().unwrap(), stack);
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request(
            "effects.remove",
            "right-unaffected",
            json!({"clip_id":right,"effect_id":effect_id}),
        ))
        .await;
    let join = json!({"left_id":clip,"right_id":right});
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.join_through_edit",
                "avoid-different-stack",
                join.clone(),
            ),
            "THROUGH_EDIT_REQUIRED",
        )
        .await;
    fixture
        .accept(fixture.request("history.undo", "restore-right-stack", json!({})))
        .await;
    fixture
        .accept(fixture.request("clips.join_through_edit", "join-same-stack", join))
        .await;
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request(
            "effects.remove",
            "remove-invert",
            json!({"clip_id":clip,"effect_id":effect_id}),
        ))
        .await;
    // Split and join overlay the typed clip fields in canonical key order.
    // Removing the final effect must restore the version 1 envelope and keep
    // the original timeline facts after that overlay.
    let original_payload: Clip = previous_clip.payload("clip").unwrap();
    previous_clip.update(&original_payload).unwrap();
    assert_eq!(fixture.raw(clip), previous_clip.bytes().unwrap());
    let before_undo = fixture.raw(clip);
    fixture
        .accept(fixture.request("history.undo", "restore-invert", json!({})))
        .await;
    assert_eq!(fixture.entity(clip).clip_effects().unwrap(), stack);
    fixture
        .accept(fixture.request("history.redo", "remove-invert-again", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), before_undo);
    fixture
        .accept(fixture.request("history.undo", "keep-original-processor", json!({})))
        .await;
    let correction = json!({
        "capability_id":"nw.video.color.brightness_contrast", "signal_domain":"rgb8",
        "brightness_steps":75, "contrast_basis_points":15000, "bypass": false,
    });
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.update",
                "preserve-invert-identity",
                json!({"clip_id":clip,"effect_id":effect_id,"effect":correction}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let mut out_of_range = correction.clone();
    out_of_range["brightness_steps"] = json!(256);
    fixture
        .reject_unchanged(
            fixture.request(
                "effects.add",
                "reject-excess-brightness",
                json!({"clip_id":clip,"effect":out_of_range}),
            ),
            "VALIDATION_ERROR",
        )
        .await;
    let correction_id = fixture
        .accept(fixture.request(
            "effects.add",
            "add-color-correction",
            json!({"clip_id":clip,"effect":correction}),
        ))
        .await["created"]["effect_id"]
        .clone();
    let old_order = fixture.raw(clip);
    fixture
        .accept(fixture.request(
            "effects.update",
            "reorder-color-correction",
            json!({"clip_id":clip,"effect_id":correction_id,"effect":correction,"index":0}),
        ))
        .await;
    assert_eq!(
        Some(fixture.entity(clip).clip_effects().unwrap()[0].id.as_str()),
        correction_id.as_str()
    );
    fixture
        .accept(fixture.request("history.undo", "undo-reorder-color-correction", json!({})))
        .await;
    assert_eq!(fixture.raw(clip), old_order);
    picture_effect_contracts::exercise(&fixture, clip, conformance).await;
}

async fn clip_locks_change_only_the_linked_lock_flags() {
    let fixture = Fixture::new().await;
    let ids = [&fixture.clips[0], &fixture.clips[2]];
    fixture
        .accept(fixture.request(
            "clips.link",
            "link-clip-lock-fixture",
            json!({"clip_ids":ids,"link_policy":"expand"}),
        ))
        .await;
    let mut extended = fixture.entity(ids[0]);
    let extension = r#"{"exact":900719925474099312345678901,"escaped":"\u0061"}"#;
    extended
        .update(&BTreeMap::from([(
            "opaque",
            serde_json::value::RawValue::from_string(extension.to_owned()).unwrap(),
        )]))
        .unwrap();
    fixture.install_future_envelope(extended);
    let set = |locked| json!({"clip_ids":[ids[0]],"locked":locked,"link_policy":"expand"});
    let member: Clip = fixture.entity(ids[1]).payload("clip").unwrap();
    let track_lock = |locked| json!({"track_id":member.track_id,"locked":locked});
    fixture
        .accept(fixture.request("tracks.set_locked", "clip-parent-lock", track_lock(true)))
        .await;
    fixture
        .reject_unchanged(
            fixture.request("clips.set_locked", "locked-parent-clip-lock", set(true)),
            "ENTITY_LOCKED",
        )
        .await;
    fixture
        .accept(fixture.request("tracks.set_locked", "clip-parent-unlock", track_lock(false)))
        .await;
    let sequence = fixture.entity(&member.sequence_id);
    let mut locked_sequence = sequence.clone();
    locked_sequence.update(&json!({"locked":true})).unwrap();
    fixture.install_future_envelope(locked_sequence);
    fixture
        .reject_unchanged(
            fixture.request("clips.set_locked", "locked-sequence-clip-noop", set(false)),
            "ENTITY_LOCKED",
        )
        .await;
    fixture.install_future_envelope(sequence);
    let before = ids.map(|id| fixture.raw(id));
    let request = fixture.request("clips.set_locked", "lock-linked-clips", set(true));
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert_eq!(accepted.receipt_id, replay.receipt_id);
    assert_eq!(accepted.result, replay.result);
    assert_eq!(
        accepted.result.unwrap()["changed_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for id in ids {
        assert!(fixture.entity(id).payload::<Clip>("clip").unwrap().locked);
    }
    assert!(fixture.entity(ids[0]).payload_json.contains(extension));
    let locked = ids.map(|id| fixture.raw(id));
    let unchanged = fixture
        .accept(fixture.request("clips.set_locked", "repeat-clip-lock", set(true)))
        .await;
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(ids.map(|id| fixture.raw(id)), locked);
    fixture
        .reject_unchanged(
            fixture.move_request(2, 1, "move-locked-clip"),
            "ENTITY_LOCKED",
        )
        .await;

    {
        let mut forged = fixture.entity(ids[0]);
        forged.update(&json!({"locked":false})).unwrap();
        forged.label = "Changed along with the lock".into();
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let patch = ProjectPatch {
            changes: vec![EntityChange {
                id: ids[0].clone(),
                before: Some(locked[0].clone()),
                after: Some(forged.bytes().unwrap()),
            }],
        };
        assert_eq!(
            check_compatibility(&read, &patch).unwrap_err().code,
            "ENTITY_LOCKED"
        );
    }
    fixture
        .accept(fixture.request("history.undo", "undo-clip-locks", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), before);
    fixture
        .accept(fixture.request("history.redo", "redo-clip-locks", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), locked);
    fixture
        .accept(fixture.request("clips.set_locked", "unlock-linked-clips", set(false)))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), before);

    let mut legacy = fixture.entity(ids[0]);
    let mut fields: BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_str(&legacy.payload_json).unwrap();
    fields.remove("locked");
    legacy.payload_json = serde_json::to_string(&fields).unwrap();
    legacy.payload_sha256 = domain::hash(legacy.payload_json.as_bytes());
    let mut companion = fixture.entity(ids[1]);
    companion.update(&json!({"locked":true})).unwrap();
    fixture.install_envelopes(vec![legacy, companion]);
    let mixed = ids.map(|id| fixture.raw(id));
    let result = fixture
        .accept(fixture.request("clips.set_locked", "complete-mixed-clip-lock", set(true)))
        .await;
    assert_eq!(result["changed_ids"], json!([ids[0]]));
    assert_eq!(fixture.raw(ids[1]), mixed[1]);
    fixture
        .accept(fixture.request("history.undo", "undo-mixed-clip-lock", json!({})))
        .await;
    assert_eq!(ids.map(|id| fixture.raw(id)), mixed);
}

async fn slide_moves_linked_clips_between_fixed_outer_edges() {
    let fixture = Fixture::new().await;
    let mut sides: [Vec<EntityId>; 3] = Default::default();
    for track_seed in [&fixture.clips[0], &fixture.clips[2]] {
        let track: Clip = fixture.entity(track_seed).payload("clip").unwrap();
        for (side, clips) in sides.iter_mut().enumerate() {
            let placed = fixture
                .accept(fixture.request(
                    "clips.place",
                    &format!("slide-place-{}-{side}", track.track_id),
                    json!({
                        "sequence_id":track.sequence_id,"track_id":track.track_id,
                        "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                        "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}},
                        "sequence_start":{"num":(6 + side).to_string(),"den":"1"},"collision":"reject"
                    }),
                ))
                .await;
            clips.push(
                EntityId::parse(
                    placed["created"]["clip_ids"][0]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
                .unwrap(),
            );
        }
    }
    let slide = |num: &str, den: &str| {
        json!({
            "left_id":sides[0][0],"clip_id":sides[1][0],"right_id":sides[2][0],
            "delta":{"num":num,"den":den},"link_policy":"expand"
        })
    };
    let mut gap = slide("1", "4");
    gap["left_id"] = json!(fixture.clips[1]);
    fixture
        .reject_unchanged(
            fixture.request("clips.slide", "slide-gap", gap),
            "SLIDE_BOUNDARIES_REQUIRED",
        )
        .await;
    for (side, clips) in sides.iter().enumerate() {
        fixture
            .accept(fixture.request(
                "clips.link",
                &format!("slide-link-{side}"),
                json!({"clip_ids":clips,"link_policy":"expand"}),
            ))
            .await;
        if side == 0 {
            fixture
                .reject_unchanged(
                    fixture.request("clips.slide", "slide-partial-link", slide("1", "4")),
                    "SLIDE_BOUNDARIES_REQUIRED",
                )
                .await;
        }
    }
    for (key, delta, code) in [
        ("slide-off-grid", slide("1", "8"), "OFF_GRID"),
        ("slide-empty-neighbor", slide("1", "1"), "VALIDATION_ERROR"),
    ] {
        fixture
            .reject_unchanged(fixture.request("clips.slide", key, delta), code)
            .await;
    }
    let paired: Clip = fixture.entity(&sides[1][1]).payload("clip").unwrap();
    for (key, locked) in [("slide-lock-track", true), ("slide-unlock-track", false)] {
        fixture
            .accept(fixture.request(
                "tracks.set_locked",
                key,
                json!({"track_id":paired.track_id,"locked":locked}),
            ))
            .await;
        if locked {
            fixture
                .reject_unchanged(
                    fixture.request("clips.slide", "slide-locked-track", slide("1", "4")),
                    "ENTITY_LOCKED",
                )
                .await;
        }
    }
    let before: Vec<_> = sides.iter().flatten().map(|id| fixture.raw(id)).collect();
    let unchanged = fixture
        .accept(fixture.request("clips.slide", "slide-zero", slide("0", "1")))
        .await;
    assert_eq!(unchanged["no_change"], true);
    assert_eq!(
        before,
        sides
            .iter()
            .flatten()
            .map(|id| fixture.raw(id))
            .collect::<Vec<_>>()
    );

    let request = fixture.request("clips.slide", "slide-linked-right", slide("1", "4"));
    let accepted = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(accepted.receipt_id.is_some());
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert_eq!(accepted.receipt_id, replay.receipt_id);
    assert_eq!(accepted.result, replay.result);
    assert_eq!(
        accepted.result.unwrap()["changed_ids"]
            .as_array()
            .unwrap()
            .len(),
        6
    );

    let quarter_ticks = |ticks| nw_domain::time::Rational::new(ticks, 4).unwrap();
    for ((side, id), raw) in sides
        .iter()
        .enumerate()
        .flat_map(|(side, clips)| clips.iter().map(move |id| (side, id)))
        .zip(&before)
    {
        let original: EntityEnvelope = serde_json::from_str(raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        let (start, end, source_in, source_out) =
            [(24, 29, 4, 9), (29, 33, 4, 8), (33, 36, 5, 8)][side];
        assert_eq!(current.sequence_start, quarter_ticks(start));
        assert_eq!(current.end().unwrap(), quarter_ticks(end));
        assert_eq!(current.source_range.start, quarter_ticks(source_in));
        assert_eq!(current.source_range.end, quarter_ticks(source_out));
        assert_eq!(current.source_id, original.source_id);
        assert_eq!(current.occurrence_id, original.occurrence_id);
        assert_eq!(current.link_group_id, original.link_group_id);
    }
    let after: Vec<_> = sides.iter().flatten().map(|id| fixture.raw(id)).collect();
    for (command, key, expected) in [
        ("history.undo", "slide-undo", &before),
        ("history.redo", "slide-redo", &after),
    ] {
        fixture
            .accept(fixture.request(command, key, json!({})))
            .await;
        for (id, raw) in sides.iter().flatten().zip(expected) {
            assert_eq!(fixture.raw(id), *raw);
        }
    }
    fixture
        .accept(fixture.request("clips.slide", "slide-linked-left", slide("-1", "4")))
        .await;
    for (id, raw) in sides.iter().flatten().zip(before) {
        let original: EntityEnvelope = serde_json::from_str(&raw).unwrap();
        let original: Clip = original.payload("clip").unwrap();
        let current: Clip = fixture.entity(id).payload("clip").unwrap();
        assert_eq!(current.sequence_start, original.sequence_start);
        assert_eq!(current.duration, original.duration);
        assert_eq!(current.source_range, original.source_range);
    }
}

/// Public topology must persist a real group and expand a move from one seed.
pub(in crate::runtime) async fn public_link_producer() {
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

// Public validation and real-store deterministic allocation models, after A's literal oracles.
async fn public_link_edges(conformance: &mut crate::schema_validation::Batch) {
    let fixture = Fixture::new().await;
    for (key, seeds) in [
        ("empty", vec![]),
        (
            "duplicate",
            vec![fixture.clips[0].clone(), fixture.clips[0].clone()],
        ),
        ("singleton", vec![fixture.clips[0].clone()]),
        (
            "cross-sequence",
            vec![fixture.clips[0].clone(), fixture.clips[3].clone()],
        ),
    ] {
        fixture
            .reject_unchanged(
                fixture.request(
                    "clips.link",
                    &format!("link-{key}"),
                    json!({"clip_ids":seeds,"link_policy":"expand"}),
                ),
                "VALIDATION_ERROR",
            )
            .await;
    }
    fixture
        .reject_unchanged(
            fixture.request(
                "clips.link",
                "link-too-many",
                json!({"clip_ids":vec![fixture.clips[0].clone();129],"link_policy":"expand"}),
            ),
            "RESOURCE_LIMIT",
        )
        .await;
    for (key, params) in [
        (
            "policy",
            json!({"clip_ids":[fixture.clips[0],fixture.clips[2]],"link_policy":"ignore"}),
        ),
        (
            "field",
            json!({"clip_ids":[fixture.clips[0],fixture.clips[2]],"link_policy":"expand","group":"caller-group"}),
        ),
    ] {
        fixture
            .reject_unchanged(
                fixture.request("clips.link", &format!("link-{key}"), params),
                "VALIDATION_ERROR",
            )
            .await;
    }
    let linked = fixture
        .accept_observed(
            conformance,
            20,
            fixture.request(
                "clips.link",
                "link-model-group",
                json!({"clip_ids":[fixture.clips[0],fixture.clips[2]],"link_policy":"expand"}),
            ),
        )
        .await;
    let group = EntityId::parse(linked["created"]["link_group_id"].as_str().unwrap()).unwrap();
    let mut members = vec![fixture.clips[0].clone(), fixture.clips[2].clone()];
    members.sort();
    assert_eq!(linked["changed_ids"], json!(members));

    // No-op validates a complete group from one seed and preserves project/history bytes.
    let raw = members.iter().map(|id| fixture.raw(id)).collect::<Vec<_>>();
    let history = fixture.history_hash();
    let header = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header_raw()
        .to_owned();
    let request = fixture.request(
        "clips.link",
        "link-existing-group",
        json!({"clip_ids":[fixture.clips[2]],"link_policy":"expand"}),
    );
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request.clone())
        .await;
    conformance.observe(21, "clips.link", &response);
    assert!(response.ok && response.receipt_id.is_some(), "{response:?}");
    let result = response.result.as_ref().unwrap();
    assert_eq!(result["no_change"], true);
    assert_eq!(result["revision"], linked["revision"]);
    assert_eq!(result["base_revision"], linked["revision"]);
    assert_eq!(result["changed_ids"], json!([]));
    assert_eq!(
        result["created"],
        json!({"link_group_id":group,"clip_ids":members})
    );
    assert_eq!(fixture.history_hash(), history);
    assert_eq!(
        fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .header_raw(),
        header
    );
    assert_eq!(
        members.iter().map(|id| fixture.raw(id)).collect::<Vec<_>>(),
        raw
    );
    let replay = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    conformance.observe(22, "clips.link", &replay);
    assert_eq!(replay.receipt_id, response.receipt_id);
    assert_eq!(replay.result, response.result);

    // Add an unlinked partner to clip 1 by public placement; A's project is untouched.
    let clip: Clip = fixture.entity(&fixture.clips[1]).payload("clip").unwrap();
    let placed = fixture
        .accept_observed(conformance,23,fixture.request(
            "clips.place",
            "link-model-extra",
            json!({
                "sequence_id":clip.sequence_id,"track_id":clip.track_id,
                "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                "sequence_start":{"num":"6","den":"1"},"collision":"reject"
            }),
        ))
        .await;
    let extra = EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let seeds = vec![fixture.clips[1].clone(), extra.clone()];
    let intent = || {
        ProjectEditIntent::Link(
            commands::parse(json!({"clip_ids":seeds,"link_policy":"expand"})).unwrap(),
        )
    };
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    assert!(read.raw_entity(&group).unwrap().is_none());
    assert_eq!(read.dependents(&group, 128).unwrap(), members);
    assert_eq!(
        read.dependents(&group, 1).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    assert!(read.has_dependency_target(&group).unwrap());
    let unchanged = resolve_edit(
        &read,
        ProjectEditIntent::Link(
            commands::parse(json!({"clip_ids":[members[0]],"link_policy":"expand"})).unwrap(),
        ),
        AllocatedIds(VecDeque::new()),
    )
    .unwrap();
    assert!(unchanged.forward.changes.is_empty() && unchanged.inverse.changes.is_empty());
    assert_eq!(
        unchanged.created,
        json!({"link_group_id":group,"clip_ids":members})
    );
    let header = read.header_raw().to_owned();
    let before = seeds
        .iter()
        .map(|id| read.raw_entity(id).unwrap().unwrap())
        .collect::<Vec<_>>();
    for candidate in [read.header().root_bin_id.clone(), group.clone()] {
        let error = resolve_edit(&read, intent(), AllocatedIds(VecDeque::from([candidate])))
            .expect_err("Occupied identity must reject the single candidate");
        assert_eq!(error.code, "OBJECT_CONFLICT");
    }
    let free = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    assert!(!read.has_dependency_target(&free).unwrap());
    assert!(read.raw_entity(&free).unwrap().is_none());
    let resolved = resolve_edit(
        &read,
        intent(),
        AllocatedIds(VecDeque::from([free.clone()])),
    )
    .unwrap();
    let mut sorted_seeds = seeds.clone();
    sorted_seeds.sort();
    assert_eq!(resolved.changed_ids, sorted_seeds);
    assert_eq!(
        resolved.created,
        json!({"link_group_id":free,"clip_ids":sorted_seeds})
    );
    assert_eq!(resolved.forward.changes.len(), 2);
    for change in &resolved.forward.changes {
        let after: EntityEnvelope = serde_json::from_str(change.after.as_ref().unwrap()).unwrap();
        assert_eq!(
            after
                .payload::<Clip>("clip")
                .unwrap()
                .link_group_id
                .as_ref(),
            Some(&free)
        );
        assert_eq!(change.before, read.raw_entity(&change.id).unwrap());
    }
    assert_eq!(read.header_raw(), header);
    assert_eq!(
        seeds
            .iter()
            .map(|id| read.raw_entity(id).unwrap().unwrap())
            .collect::<Vec<_>>(),
        before
    );
    drop(read);

    // Injected MODEL only: a known nonclip semantic_input occupies the same target namespace.
    let occupied = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let mut source = fixture.entity(&fixture.sources[3]);
    source.references.push(EntityReference {
        role: "semantic_input".into(),
        target: occupied.clone(),
    });
    fixture.install_future_envelope(source);
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    assert!(read.raw_entity(&occupied).unwrap().is_none());
    assert_eq!(
        read.dependents(&occupied, 128).unwrap(),
        vec![fixture.sources[3].clone()]
    );
    assert!(read.has_dependency_target(&occupied).unwrap());
    assert_eq!(
        resolve_edit(&read, intent(), AllocatedIds(VecDeque::from([occupied])))
            .expect_err("Any dependency role occupies a candidate")
            .code,
        "OBJECT_CONFLICT"
    );
    drop(read);

    // Injected relations exercise strict Link behavior without replacing legacy linked fixtures.
    for relation in [
        "incoming-nonclip",
        "outgoing-nonclip",
        "semantic-input",
        "incoming-clip",
    ] {
        let fixture = Fixture::new().await;
        let (id, target, role) = match relation {
            "incoming-nonclip" => (&fixture.sources[3], &fixture.clips[0], "link"),
            "outgoing-nonclip" => (&fixture.clips[0], &fixture.sources[3], "link"),
            "semantic-input" => (&fixture.sources[3], &fixture.clips[0], "semantic_input"),
            _ => (&fixture.clips[2], &fixture.clips[0], "link"),
        };
        let mut entity = fixture.entity(id);
        entity.references.push(EntityReference {
            role: role.into(),
            target: target.clone(),
        });
        fixture.install_future_envelope(entity);
        let seeds = if relation == "incoming-clip" {
            vec![fixture.clips[0].clone()]
        } else {
            vec![fixture.clips[0].clone(), fixture.clips[2].clone()]
        };
        let request = fixture.request(
            "clips.link",
            relation,
            json!({"clip_ids":seeds,"link_policy":"expand"}),
        );
        if relation.ends_with("nonclip") {
            fixture.reject_unchanged(request, "VALIDATION_ERROR").await;
        } else {
            let result = fixture.accept(request).await;
            let mut expected = vec![fixture.clips[0].clone(), fixture.clips[2].clone()];
            expected.sort();
            assert_eq!(result["changed_ids"], json!(expected));
            assert!(
                fixture
                    .entity(id)
                    .references
                    .iter()
                    .any(|r| r.role == role && &r.target == target)
            );
        }
    }
}

// Metadata/model evidence only: compare exact entity bytes and real derived index values.
fn unlink_images(
    service: &Arc<Service>,
    project: &ProjectId,
    clips: &[EntityId],
    groups: &[EntityId],
) -> Value {
    let read = service.store.project_read(project.as_str()).unwrap();
    let mut entities = BTreeMap::new();
    let mut targets = std::collections::BTreeSet::new();
    targets.extend(groups.iter().cloned());
    let mut keys = Vec::new();
    for id in clips {
        let entity = read.entity(id).unwrap();
        let clip: Clip = entity.payload("clip").unwrap();
        let track: Track = read
            .entity(&clip.track_id)
            .unwrap()
            .payload("track")
            .unwrap();
        let tick = grid_tick(clip.sequence_start, track.grid).unwrap();
        keys.push(format!(
            "project-clip/{project}/{}/{}/{tick:016x}/{id}",
            clip.sequence_id, clip.track_id
        ));
        targets.extend([
            id.clone(),
            clip.source_id.clone(),
            clip.track_id.clone(),
            clip.sequence_id.clone(),
        ]);
    }
    targets.insert(read.header().root_bin_id.clone());
    for id in &targets {
        if let Some(raw) = read.raw_entity(id).unwrap() {
            entities.insert(id.to_string(), raw);
        }
    }
    let mut dependencies = BTreeMap::new();
    for target in &targets {
        let members = read.dependents(target, 256).unwrap();
        for member in &members {
            keys.push(format!("project-dependency/{project}/{target}/{member}"));
        }
        dependencies.insert(target.to_string(), members);
    }
    let indexes = keys
        .into_iter()
        .map(|key| {
            let hash = service.store.project_fact_hash(&key).unwrap();
            (key, hash)
        })
        .collect::<BTreeMap<_, _>>();
    json!({"entities":entities,"dependencies":dependencies,"indexes":indexes})
}

fn unlink_unchanged_facts(fixture: &Fixture, groups: &[EntityId]) -> Value {
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let history = read.history().unwrap();
    let mut keys = history
        .undo
        .iter()
        .chain(&history.redo)
        .map(|entry| format!("project-patch/{}/{}", fixture.project, entry.id))
        .collect::<Vec<_>>();
    keys.extend(
        fixture
            .sources
            .iter()
            .map(|source| format!("project-reference/{}/{source}", fixture.project)),
    );
    let retained = keys
        .into_iter()
        .map(|key| {
            let hash = fixture.service.store.project_fact_hash(&key).unwrap();
            (key, hash)
        })
        .collect::<BTreeMap<_, _>>();
    json!({"header":read.header_raw(),"history":fixture.history_hash(),"retained":retained,
        "images":unlink_images(&fixture.service, &fixture.project, &fixture.clips, groups)})
}

fn install_unlink_raw_clip(fixture: &Fixture, index: usize) {
    let mut entity = fixture.entity(&fixture.clips[index]);
    entity.payload_json = format!(
        "{{ \"future_number\": 9007199254740993, \"future_escape\":\"\\u0061\", {} }}",
        &entity.payload_json[1..entity.payload_json.len() - 1]
    );
    entity.payload_sha256 = domain::hash(entity.payload_json.as_bytes());
    entity.extensions.insert(
        "future_optional".into(),
        serde_json::from_str("[9007199254740993,\"\\u0062\"]").unwrap(),
    );
    fixture.install_future_envelope(entity);
}

async fn public_unlink_edges(conformance: &mut crate::schema_validation::Batch) {
    let fixture = Fixture::new().await;
    for (key, params, code) in [
        (
            "empty",
            json!({"clip_ids":[],"link_policy":"expand"}),
            "VALIDATION_ERROR",
        ),
        (
            "duplicate",
            json!({"clip_ids":[fixture.clips[0],fixture.clips[0]],"link_policy":"expand"}),
            "VALIDATION_ERROR",
        ),
        (
            "oversized",
            json!({"clip_ids":vec![fixture.clips[0].clone();129],"link_policy":"expand"}),
            "RESOURCE_LIMIT",
        ),
        (
            "cross-sequence",
            json!({"clip_ids":[fixture.clips[0],fixture.clips[3]],"link_policy":"expand"}),
            "VALIDATION_ERROR",
        ),
        (
            "policy",
            json!({"clip_ids":[fixture.clips[0]],"link_policy":"ignore"}),
            "VALIDATION_ERROR",
        ),
        (
            "missing-policy",
            json!({"clip_ids":[fixture.clips[0]]}),
            "VALIDATION_ERROR",
        ),
        (
            "unknown-field",
            json!({"clip_ids":[fixture.clips[0]],"link_policy":"expand","group":"supplied"}),
            "VALIDATION_ERROR",
        ),
    ] {
        let before = unlink_unchanged_facts(&fixture, &[]);
        fixture
            .reject_unchanged(
                fixture.request("clips.unlink", &format!("unlink-{key}"), params),
                code,
            )
            .await;
        assert_eq!(unlink_unchanged_facts(&fixture, &[]), before);
    }
    public_unlink_mixed(conformance).await;
    public_unlink_noop(conformance).await;
    public_unlink_relations().await;
}

async fn public_unlink_mixed(conformance: &mut crate::schema_validation::Batch) {
    let fixture = Fixture::new().await;
    // A/B are grouped by the public producer; C's deliberately noncanonical bytes are admitted.
    install_unlink_raw_clip(&fixture, 0);
    install_unlink_raw_clip(&fixture, 1);
    let c_raw = fixture.raw(&fixture.clips[1]);
    let linked = fixture
        .accept_observed(
            conformance,
            30,
            fixture.request(
                "clips.link",
                "unlink-mixed-link",
                json!({"clip_ids":[fixture.clips[0],fixture.clips[2]],"link_policy":"expand"}),
            ),
        )
        .await;
    let group = EntityId::parse(linked["created"]["link_group_id"].as_str().unwrap()).unwrap();
    let mut members = vec![
        fixture.clips[0].clone(),
        fixture.clips[1].clone(),
        fixture.clips[2].clone(),
    ];
    members.sort();
    let mut changing = vec![fixture.clips[0].clone(), fixture.clips[2].clone()];
    changing.sort();
    let params = json!({"clip_ids":[fixture.clips[0],fixture.clips[1]],"link_policy":"expand"});
    // The untouched member must still receive every compatibility/lock/reference check.
    for (case, code) in [
        ("locked", "ENTITY_LOCKED"),
        ("unsupported", "PROJECT_READ_ONLY"),
        ("required", "OBJECT_NOT_FOUND"),
    ] {
        let mut c: EntityEnvelope = serde_json::from_str(&c_raw).unwrap();
        match case {
            "locked" => {
                let mut clip: Clip = c.payload("clip").unwrap();
                clip.locked = true;
                c.update(&clip).unwrap();
            }
            "unsupported" => c.semantic_scope = "future_scope".into(),
            _ => c.references.push(EntityReference {
                role: "semantic_input".into(),
                target: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
            }),
        }
        fixture.install_future_envelope(c);
        let before = unlink_unchanged_facts(&fixture, std::slice::from_ref(&group));
        fixture
            .reject_unchanged(
                fixture.request(
                    "clips.unlink",
                    &format!("unlink-mixed-{case}"),
                    params.clone(),
                ),
                code,
            )
            .await;
        assert_eq!(
            unlink_unchanged_facts(&fixture, std::slice::from_ref(&group)),
            before
        );
        fixture.install_future_envelope(serde_json::from_str(&c_raw).unwrap());
        assert_eq!(fixture.raw(&fixture.clips[1]), c_raw);
    }
    let before = unlink_images(
        &fixture.service,
        &fixture.project,
        &fixture.clips,
        std::slice::from_ref(&group),
    );
    let source_raw = fixture
        .sources
        .iter()
        .map(|id| fixture.raw(id))
        .collect::<Vec<_>>();
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let entity_count = read.header().entity_count;
    let resolved = resolve_edit(
        &read,
        ProjectEditIntent::Unlink(commands::parse(params.clone()).unwrap()),
        AllocatedIds(VecDeque::new()),
    )
    .unwrap();
    assert_eq!(resolved.created, json!({"clip_ids":members}));
    assert_eq!(resolved.changed_ids, changing);
    assert_eq!(resolved.forward.changes.len(), 2);
    assert!(
        !resolved
            .forward
            .changes
            .iter()
            .any(|change| change.id == fixture.clips[1])
    );
    assert_eq!(
        serde_json::to_value(&resolved.inverse).unwrap(),
        serde_json::to_value(resolved.forward.inverse()).unwrap()
    );
    drop(read);
    let result = fixture
        .accept_observed(
            conformance,
            31,
            fixture.request("clips.unlink", "unlink-mixed", params),
        )
        .await;
    assert_eq!(result["created"], json!({"clip_ids":members}));
    assert_eq!(result["changed_ids"], json!(changing));
    assert_eq!(fixture.raw(&fixture.clips[1]), c_raw);
    assert_eq!(
        fixture
            .sources
            .iter()
            .map(|id| fixture.raw(id))
            .collect::<Vec<_>>(),
        source_raw
    );
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    assert_eq!(read.header().entity_count, entity_count);
    assert!(read.raw_entity(&group).unwrap().is_none());
    assert!(read.dependents(&group, 128).unwrap().is_empty());
    for (id, raw) in before["entities"].as_object().unwrap() {
        let id = EntityId::parse(id).unwrap();
        if !changing.contains(&id) {
            assert_eq!(read.raw_entity(&id).unwrap().as_deref(), raw.as_str());
        }
    }
    for id in &changing {
        let old: EntityEnvelope =
            serde_json::from_str(before["entities"][id.to_string()].as_str().unwrap()).unwrap();
        let mut expected: Clip = old.payload("clip").unwrap();
        expected.link_group_id = None;
        let after = read.entity(id).unwrap();
        assert_eq!(
            serde_json::to_value(after.payload::<Clip>("clip").unwrap()).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&after.references).unwrap(),
            serde_json::to_value(&old.references).unwrap()
        );
        assert_eq!(after.owner_id, old.owner_id);
        if id == &fixture.clips[0] {
            let old_payload: BTreeMap<String, Box<serde_json::value::RawValue>> =
                serde_json::from_str(&old.payload_json).unwrap();
            let new_payload: BTreeMap<String, Box<serde_json::value::RawValue>> =
                serde_json::from_str(&after.payload_json).unwrap();
            for key in ["future_number", "future_escape"] {
                assert_eq!(new_payload[key].get(), old_payload[key].get());
            }
            assert_eq!(
                after.extensions["future_optional"].get(),
                old.extensions["future_optional"].get()
            );
        }
    }
    drop(read);
    let after = unlink_images(
        &fixture.service,
        &fixture.project,
        &fixture.clips,
        std::slice::from_ref(&group),
    );
    let operation = OperationId::parse(result["operation_id"].as_str().unwrap()).unwrap();
    let stored = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .patch(&operation)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&stored.forward).unwrap(),
        serde_json::to_value(resolved.forward).unwrap()
    );
    fixture
        .accept_observed(
            conformance,
            32,
            fixture.request("history.undo", "unlink-mixed-undo", json!({})),
        )
        .await;
    assert_eq!(
        unlink_images(
            &fixture.service,
            &fixture.project,
            &fixture.clips,
            std::slice::from_ref(&group)
        ),
        before
    );
    fixture
        .accept_observed(
            conformance,
            33,
            fixture.request("history.redo", "unlink-mixed-redo", json!({})),
        )
        .await;
    assert_eq!(
        unlink_images(
            &fixture.service,
            &fixture.project,
            &fixture.clips,
            std::slice::from_ref(&group)
        ),
        after
    );
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    assert_eq!(read.history().unwrap().undo.last().unwrap().id, operation);
    let redone = read.patch(&operation).unwrap();
    assert_eq!(
        serde_json::to_value(redone.forward).unwrap(),
        serde_json::to_value(stored.forward).unwrap()
    );
    assert_eq!(
        serde_json::to_value(redone.inverse).unwrap(),
        serde_json::to_value(stored.inverse).unwrap()
    );
}

async fn public_unlink_noop(conformance: &mut crate::schema_validation::Batch) {
    for several in [false, true] {
        let fixture = Fixture::new().await;
        install_unlink_raw_clip(&fixture, 1);
        let original = fixture.raw(&fixture.clips[1]);
        fixture
            .accept(fixture.move_request(1, 1, "unlink-noop-move"))
            .await;
        fixture
            .accept(fixture.request("history.undo", "unlink-noop-restore", json!({})))
            .await;
        assert_eq!(fixture.raw(&fixture.clips[1]), original);
        let mut members = if several {
            fixture.clips[..3].to_vec()
        } else {
            vec![fixture.clips[1].clone()]
        };
        members.sort();
        let params = json!({"clip_ids":members,"link_policy":"expand"});
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        assert_eq!(read.history().unwrap().summary()["can_redo"], true);
        let resolved = resolve_edit(
            &read,
            ProjectEditIntent::Unlink(commands::parse(params.clone()).unwrap()),
            AllocatedIds(VecDeque::new()),
        )
        .unwrap();
        assert!(resolved.forward.changes.is_empty() && resolved.inverse.changes.is_empty());
        assert!(resolved.changed_ids.is_empty());
        assert_eq!(resolved.created, json!({"clip_ids":members}));
        let revision = read.header().revision.to_string();
        drop(read);
        let before = unlink_unchanged_facts(&fixture, &[]);
        let request = fixture.request("clips.unlink", "unlink-raw-noop", params);
        let response = fixture
            .service
            .dispatch(fixture.context.clone(), request.clone())
            .await;
        conformance.observe(if several { 42 } else { 40 }, "clips.unlink", &response);
        assert!(response.ok && response.receipt_id.is_some(), "{response:?}");
        let result = response.result.as_ref().unwrap();
        assert_eq!(result["no_change"], true);
        assert_eq!(result["base_revision"], revision);
        assert_eq!(result["revision"], revision);
        assert_eq!(result["changed_ids"], json!([]));
        assert_eq!(result["created"], json!({"clip_ids":members}));
        assert_eq!(result["history"]["can_redo"], true);
        assert_eq!(unlink_unchanged_facts(&fixture, &[]), before);
        let replay = fixture
            .service
            .dispatch(fixture.context.clone(), request)
            .await;
        conformance.observe(if several { 43 } else { 41 }, "clips.unlink", &replay);
        assert_eq!(replay.receipt_id, response.receipt_id);
        assert_eq!(replay.result, response.result);
        assert_eq!(unlink_unchanged_facts(&fixture, &[]), before);
        for (case, code) in [
            ("locked", "ENTITY_LOCKED"),
            ("unsupported", "PROJECT_READ_ONLY"),
            ("required", "OBJECT_NOT_FOUND"),
        ] {
            let mut c: EntityEnvelope = serde_json::from_str(&original).unwrap();
            match case {
                "locked" => {
                    let mut clip: Clip = c.payload("clip").unwrap();
                    clip.locked = true;
                    c.update(&clip).unwrap();
                }
                "unsupported" => c.semantic_scope = "future_scope".into(),
                _ => c.references.push(EntityReference {
                    role: "semantic_input".into(),
                    target: EntityId::parse(Uuid::new_v4().to_string()).unwrap(),
                }),
            }
            fixture.install_future_envelope(c);
            let before = unlink_unchanged_facts(&fixture, &[]);
            fixture
                .reject_unchanged(
                    fixture.request(
                        "clips.unlink",
                        &format!("unlink-noop-{case}"),
                        json!({"clip_ids":members,"link_policy":"expand"}),
                    ),
                    code,
                )
                .await;
            assert_eq!(unlink_unchanged_facts(&fixture, &[]), before);
            fixture.install_future_envelope(serde_json::from_str(&original).unwrap());
        }
    }
}

async fn public_unlink_relations() {
    // MODEL setup: explicit directed edges use real envelopes and derived transaction indexes.
    for relation in [
        "incoming",
        "outgoing",
        "incoming-nonclip",
        "outgoing-nonclip",
        "semantic-input",
        "multiple-groups",
    ] {
        let fixture = Fixture::new().await;
        let mut groups = Vec::new();
        if relation == "multiple-groups" {
            let clip: Clip = fixture.entity(&fixture.clips[1]).payload("clip").unwrap();
            let placed = fixture
                .accept(fixture.request(
                    "clips.place",
                    "unlink-chain-extra",
                    json!({
                "sequence_id":clip.sequence_id,"track_id":clip.track_id,
                "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                "sequence_start":{"num":"6","den":"1"},"collision":"reject"}),
                ))
                .await;
            let extra =
                EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
            for (key, seeds) in [
                (
                    "first",
                    vec![fixture.clips[0].clone(), fixture.clips[2].clone()],
                ),
                ("second", vec![fixture.clips[1].clone(), extra]),
            ] {
                let linked = fixture
                    .accept(fixture.request(
                        "clips.link",
                        &format!("unlink-chain-{key}"),
                        json!({"clip_ids":seeds,"link_policy":"expand"}),
                    ))
                    .await;
                groups.push(
                    EntityId::parse(linked["created"]["link_group_id"].as_str().unwrap()).unwrap(),
                );
            }
        }
        let (id, target, role) = match relation {
            "incoming-nonclip" => (&fixture.sources[3], &fixture.clips[0], "link"),
            "outgoing-nonclip" => (&fixture.clips[0], &fixture.sources[3], "link"),
            "semantic-input" => (&fixture.sources[3], &fixture.clips[0], "semantic_input"),
            "outgoing" => (&fixture.clips[0], &fixture.clips[2], "link"),
            "multiple-groups" => (&fixture.clips[1], &fixture.clips[2], "link"),
            _ => (&fixture.clips[2], &fixture.clips[0], "link"),
        };
        let mut entity = fixture.entity(id);
        entity.references.push(EntityReference {
            role: role.into(),
            target: target.clone(),
        });
        entity.extensions.insert(
            "future_optional".into(),
            serde_json::from_str("{\"number\":9007199254740993,\"escape\":\"\\u0061\"}").unwrap(),
        );
        fixture.install_future_envelope(entity.clone());
        let mut selected = fixture.clips.clone();
        if relation == "multiple-groups" {
            let read = fixture
                .service
                .store
                .project_read(fixture.project.as_str())
                .unwrap();
            selected.extend(read.dependents(&groups[1], 128).unwrap());
            selected.sort();
            selected.dedup();
        }
        let before = unlink_images(&fixture.service, &fixture.project, &selected, &groups);
        let request = fixture.request(
            "clips.unlink",
            relation,
            json!({"clip_ids":[fixture.clips[0]],"link_policy":"expand"}),
        );
        if relation.ends_with("nonclip") {
            fixture.reject_unchanged(request, "VALIDATION_ERROR").await;
            assert_eq!(
                unlink_images(&fixture.service, &fixture.project, &selected, &groups),
                before
            );
            continue;
        }
        let result = fixture.accept(request).await;
        let mut expected = match relation {
            "semantic-input" => vec![fixture.clips[0].clone()],
            "multiple-groups" => selected
                .iter()
                .filter(|id| *id != &fixture.clips[3])
                .cloned()
                .collect(),
            _ => vec![fixture.clips[0].clone(), fixture.clips[2].clone()],
        };
        expected.sort();
        assert_eq!(result["created"], json!({"clip_ids":expected}));
        if relation == "semantic-input" {
            assert_eq!(result["no_change"], true);
            assert_eq!(result["changed_ids"], json!([]));
            assert_eq!(fixture.raw(id), entity.bytes().unwrap());
            assert_eq!(
                unlink_images(&fixture.service, &fixture.project, &selected, &groups),
                before
            );
            continue;
        }
        let changed = if relation == "multiple-groups" {
            expected.clone()
        } else {
            vec![id.clone()]
        };
        assert_eq!(result["changed_ids"], json!(changed));
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        for member in &expected {
            let after = read.entity(member).unwrap();
            assert_eq!(after.payload::<Clip>("clip").unwrap().link_group_id, None);
            assert!(
                !after
                    .references
                    .iter()
                    .any(|reference| reference.role == "link")
            );
        }
        for group in &groups {
            assert!(read.raw_entity(group).unwrap().is_none());
            assert!(read.dependents(group, 128).unwrap().is_empty());
        }
        let after_entity = read.entity(id).unwrap();
        assert_eq!(
            after_entity.extensions["future_optional"].get(),
            entity.extensions["future_optional"].get()
        );
        assert_eq!(
            serde_json::to_value(&after_entity.references).unwrap(),
            serde_json::to_value(
                entity
                    .references
                    .iter()
                    .filter(|reference| reference.role != "link")
                    .collect::<Vec<_>>()
            )
            .unwrap()
        );
        drop(read);
        let after = unlink_images(&fixture.service, &fixture.project, &selected, &groups);
        fixture
            .accept(fixture.request("history.undo", "unlink-edge-undo", json!({})))
            .await;
        assert_eq!(
            unlink_images(&fixture.service, &fixture.project, &selected, &groups),
            before
        );
        fixture
            .accept(fixture.request("history.redo", "unlink-edge-redo", json!({})))
            .await;
        assert_eq!(
            unlink_images(&fixture.service, &fixture.project, &selected, &groups),
            after
        );
    }
}

// Pure resolver collision model, reached only after every public Link/Unlink oracle above.
async fn linked_split_right_group_collision() {
    use nw_domain::time::Rational;
    let fixture = Fixture::new().await;
    let linked = fixture
        .accept(fixture.request(
            "clips.link",
            "split-collision-source-group",
            json!({"clip_ids":[fixture.clips[0],fixture.clips[2]],"link_policy":"expand"}),
        ))
        .await;
    let source_group =
        EntityId::parse(linked["created"]["link_group_id"].as_str().unwrap()).unwrap();
    let occupied_clip: Clip = fixture.entity(&fixture.clips[1]).payload("clip").unwrap();
    let placed = fixture
        .accept(fixture.request(
            "clips.place",
            "split-collision-extra",
            json!({
                "sequence_id":occupied_clip.sequence_id,"track_id":occupied_clip.track_id,
                "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                "sequence_start":{"num":"6","den":"1"},"collision":"reject"
            }),
        ))
        .await;
    let extra = EntityId::parse(placed["created"]["clip_ids"][0].as_str().unwrap()).unwrap();
    let extra_source = EntityId::parse(placed["created"]["source_id"].as_str().unwrap()).unwrap();
    let occupied = fixture
        .accept(fixture.request(
            "clips.link",
            "split-collision-occupied-group",
            json!({"clip_ids":[fixture.clips[1],extra],"link_policy":"expand"}),
        ))
        .await;
    let occupied_group =
        EntityId::parse(occupied["created"]["link_group_id"].as_str().unwrap()).unwrap();

    // No setup read survives a public write. This final snapshot is never changed/applied.
    let read = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let mut source_members = vec![fixture.clips[0].clone(), fixture.clips[2].clone()];
    source_members.sort();
    let mut occupied_members = vec![fixture.clips[1].clone(), extra.clone()];
    occupied_members.sort();
    assert_ne!(source_group, occupied_group);
    assert_eq!(linked["changed_ids"], json!(source_members));
    assert_eq!(occupied["changed_ids"], json!(occupied_members));
    for (group, members) in [
        (&source_group, &source_members),
        (&occupied_group, &occupied_members),
    ] {
        assert!(read.raw_entity(group).unwrap().is_none());
        assert_eq!(read.dependents(group, 128).unwrap(), *members);
        assert!(read.has_dependency_target(group).unwrap());
        assert_eq!(
            read.dependents(group, 1).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
    }

    let zero = Rational::ZERO;
    let one = Rational::new(1, 1).unwrap();
    let half = Rational::new(1, 2).unwrap();
    let four = Rational::new(4, 1).unwrap();
    let primary: Clip = read
        .entity(&fixture.clips[0])
        .unwrap()
        .payload("clip")
        .unwrap();
    let partner: Clip = read
        .entity(&fixture.clips[2])
        .unwrap()
        .payload("clip")
        .unwrap();
    assert_eq!(primary.sequence_id, partner.sequence_id);
    assert_ne!(primary.track_id, partner.track_id);
    let mut clips = fixture.clips.clone();
    clips.push(extra.clone());
    let root_bin = read.header().root_bin_id.clone();
    assert!(
        !read
            .entity(&root_bin)
            .unwrap()
            .payload::<Bin>("bin")
            .unwrap()
            .locked
    );
    let mut entity_ids = std::collections::BTreeSet::from([root_bin.clone()]);
    let mut identities =
        std::collections::BTreeSet::from([source_group.clone(), occupied_group.clone()]);
    let mut sequences = std::collections::BTreeSet::new();
    for (id, start) in [
        (&fixture.clips[0], 0),
        (&fixture.clips[1], 4),
        (&fixture.clips[2], 0),
        (&fixture.clips[3], 0),
        (&extra, 6),
    ] {
        let entity = read.entity(id).unwrap();
        entity.semantics().unwrap();
        let clip: Clip = entity.payload("clip").unwrap();
        let track: Track = read
            .entity(&clip.track_id)
            .unwrap()
            .payload("track")
            .unwrap();
        let sequence: Sequence = read
            .entity(&clip.sequence_id)
            .unwrap()
            .payload("sequence")
            .unwrap();
        assert!(!clip.locked && !track.locked && !sequence.locked);
        assert_eq!(track.sequence_id, clip.sequence_id);
        assert_eq!(track.grid, four);
        assert_eq!(clip.rate, one);
        assert_eq!(clip.sequence_start, Rational::new(start, 1).unwrap());
        assert_eq!(clip.end().unwrap(), Rational::new(start + 1, 1).unwrap());
        assert_eq!(clip.duration, one);
        assert_eq!(clip.source_range.start, zero);
        assert_eq!(clip.source_range.end, one);
        let source = read.entity(&clip.source_id).unwrap();
        source.semantics().unwrap();
        match source.payload::<SourceBinding>("source_binding").unwrap() {
            SourceBinding::SolidColor { duration, .. } => assert_eq!(duration, four),
            other => panic!("Split collision setup requires a solid source: {other:?}"),
        }
        if id == &fixture.clips[0] || id == &fixture.clips[2] {
            assert_eq!(clip.link_group_id.as_ref(), Some(&source_group));
            assert!(clip.sequence_start < half && half < clip.end().unwrap());
            assert_eq!(grid_tick(half, track.grid).unwrap(), 2);
        } else if id == &fixture.clips[1] || id == &extra {
            assert_eq!(clip.sequence_id, primary.sequence_id);
            assert_eq!(clip.track_id, primary.track_id);
            assert_eq!(clip.link_group_id.as_ref(), Some(&occupied_group));
            assert!(clip.sequence_start > one);
        }
        assert!(
            !entity
                .references
                .iter()
                .any(|reference| reference.role == "link")
        );
        entity_ids.extend([
            id.clone(),
            clip.source_id,
            clip.track_id,
            clip.sequence_id.clone(),
        ]);
        identities.insert(clip.occurrence_id);
        if let Some(group) = clip.link_group_id {
            identities.insert(group);
        }
        sequences.insert(clip.sequence_id);
    }
    // Include even unused tracks, then prove the finite fixture list covers every entity.
    for sequence in sequences {
        let page = read.track_page(&sequence, None, 128, 128 * 1024).unwrap();
        assert!(page.next_key.is_none());
        assert_eq!(page.items.len(), 2);
        for track in page.items {
            entity_ids.insert(EntityId::parse(track["id"].as_str().unwrap()).unwrap());
        }
    }
    assert_eq!(entity_ids.len(), read.header().entity_count);
    identities.extend(entity_ids.iter().cloned());
    let fixed = [
        "00000000-0000-4000-8000-000000000101",
        "00000000-0000-4000-8000-000000000102",
        "00000000-0000-4000-8000-000000000103",
        "00000000-0000-4000-8000-000000000104",
        "00000000-0000-4000-8000-000000000105",
    ]
    .map(|id| EntityId::parse(id).unwrap());
    assert_eq!(
        fixed
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5
    );
    for id in &fixed {
        assert!(
            !identities.contains(id),
            "Fixed Split allocation identity is already in use: {id}"
        );
        assert!(read.raw_entity(id).unwrap().is_none());
        assert!(!read.has_dependency_target(id).unwrap());
    }
    let [occ_a, right_a, occ_b, right_b, free_group] = fixed;
    let groups = [source_group.clone(), occupied_group.clone()];
    let snapshot = || {
        let raw = entity_ids
            .iter()
            .map(|id| (id.clone(), read.raw_entity(id).unwrap().unwrap()))
            .collect::<BTreeMap<_, _>>();
        json!({
            "header":read.header_raw(),"raw":raw,
            "retained":unlink_unchanged_facts(&fixture, &groups),
            "images":unlink_images(&fixture.service, &fixture.project, &clips, &groups),
            "extra_source_reference":fixture.service.store.project_fact_hash(&format!("project-reference/{}/{extra_source}", fixture.project)).unwrap()
        })
    };
    let before = snapshot();
    let intent = |at: Rational| {
        ProjectEditIntent::Split(
            commands::parse(json!({
                "clip_id":fixture.clips[0],"at_sequence":at,"link_policy":"expand"
            }))
            .unwrap(),
        )
    };
    for boundary in [zero, one] {
        let unchanged = resolve_edit(&read, intent(boundary), AllocatedIds(VecDeque::new()))
            .expect("Primary boundary must finish without allocating or probing a right group");
        assert!(unchanged.forward.changes.is_empty());
        assert!(unchanged.inverse.changes.is_empty());
        assert!(unchanged.changed_ids.is_empty());
        assert_eq!(unchanged.created, json!({"clip_ids":[],"no_change":true}));
        assert_eq!(snapshot(), before);
    }

    // A is the explicit primary. Exact queue: A occurrence, right group, A right,
    // B occurrence, B right. No exhaustion, injected dependency rows, or retries.
    let allocations = |group: EntityId| {
        AllocatedIds(VecDeque::from([
            occ_a.clone(),
            group,
            right_a.clone(),
            occ_b.clone(),
            right_b.clone(),
        ]))
    };
    let error = resolve_edit(&read, intent(half), allocations(occupied_group.clone()))
        .expect_err("Occupied right group must reject");
    assert_eq!(
        error.code, "OBJECT_CONFLICT",
        "Dependency-occupied right-group model: {error:?}"
    );
    assert_eq!(snapshot(), before);

    // Independent entity occupancy and free-candidate controls remain after the intended RED.
    assert!(read.raw_entity(&root_bin).unwrap().is_some());
    let error = resolve_edit(&read, intent(half), allocations(root_bin))
        .expect_err("Entity-occupied right group must reject");
    assert_eq!(
        error.code, "OBJECT_CONFLICT",
        "Entity-occupied right-group model: {error:?}"
    );
    assert_eq!(snapshot(), before);
    let resolved = resolve_edit(&read, intent(half), allocations(free_group.clone()))
        .expect("A free right group must resolve on valid linked geometry");
    let mut changed = vec![
        fixture.clips[0].clone(),
        fixture.clips[2].clone(),
        right_a.clone(),
        right_b.clone(),
        primary.track_id.clone(),
        partner.track_id.clone(),
    ];
    changed.sort();
    assert_eq!(resolved.changed_ids, changed);
    assert_eq!(resolved.forward.changes.len(), 6);
    assert_eq!(
        resolved.created,
        json!({"clip_ids":[right_a,right_b],"no_change":false})
    );
    assert_eq!(
        serde_json::to_value(&resolved.inverse).unwrap(),
        serde_json::to_value(resolved.forward.inverse()).unwrap()
    );
    for (left_id, right_id, occurrence) in [
        (&fixture.clips[0], &right_a, &occ_a),
        (&fixture.clips[2], &right_b, &occ_b),
    ] {
        let original = read.entity(left_id).unwrap();
        let original_clip: Clip = original.payload("clip").unwrap();
        for right in [false, true] {
            let mut expected = original.clone();
            let mut clip = original_clip.clone();
            clip.duration = half;
            if right {
                expected.id = right_id.clone();
                clip.occurrence_id = occurrence.clone();
                clip.sequence_start = half;
                clip.source_range.start = half;
                clip.link_group_id = Some(free_group.clone());
            } else {
                clip.source_range.end = half;
            }
            expected.update(&clip).unwrap();
            let change = resolved
                .forward
                .changes
                .iter()
                .find(|change| change.id == expected.id)
                .unwrap();
            assert_eq!(change.before, read.raw_entity(&expected.id).unwrap());
            assert_eq!(
                change.after.as_deref(),
                Some(expected.bytes().unwrap().as_str())
            );
            assert_eq!(clip.duration, half);
            assert_eq!(clip.source_range.duration().unwrap(), half);
            assert_eq!(
                clip.link_group_id.as_ref(),
                Some(if right { &free_group } else { &source_group })
            );
        }
        let mut expected = read.entity(&original_clip.track_id).unwrap();
        let mut track: Track = expected.payload("track").unwrap();
        track.clip_count += 1;
        expected.update(&track).unwrap();
        let change = resolved
            .forward
            .changes
            .iter()
            .find(|change| change.id == expected.id)
            .unwrap();
        assert_eq!(change.before, read.raw_entity(&expected.id).unwrap());
        assert_eq!(
            change.after.as_deref(),
            Some(expected.bytes().unwrap().as_str())
        );
    }
    assert!(
        !resolved
            .forward
            .changes
            .iter()
            .any(|change| change.id == free_group)
    );
    assert!(read.raw_entity(&free_group).unwrap().is_none());
    assert!(!read.has_dependency_target(&free_group).unwrap());
    assert_eq!(snapshot(), before);
    // Pure resolution only: no patch application or public Split rejection/rollback claim.
}
