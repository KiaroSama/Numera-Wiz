//! Review regressions use isolated projects and retain the original test entrypoints.
#[path = "regression_tests/add_edit.rs"]
mod add_edit_test;
#[path = "regression_tests/asset_presets.rs"]
mod asset_presets;
#[path = "regression_tests/clip_gain.rs"]
mod clip_gain_test;
#[path = "regression_tests/clip_history.rs"]
mod clip_history;
#[path = "regression_tests/clip_participation.rs"]
mod clip_participation;
#[path = "regression_tests/clip_rename.rs"]
mod clip_rename;
#[path = "regression_tests/clipboard.rs"]
mod clipboard;
#[path = "regression_tests/compatibility.rs"]
mod compatibility;
#[path = "regression_tests/extract_subsequence.rs"]
mod extract_subsequence;
#[path = "regression_tests/gap_navigation.rs"]
mod gap_navigation;
#[path = "regression_tests/link_boundaries.rs"]
mod link_boundaries;
#[path = "regression_tests/link_producer.rs"]
mod link_producer;
#[path = "regression_tests/linked_geometry.rs"]
mod linked_geometry;
#[path = "regression_tests/linked_operations.rs"]
mod linked_operations;
#[path = "regression_tests/marker_navigation.rs"]
mod marker_navigation;
#[path = "regression_tests/package_plan.rs"]
mod package_plan;
#[path = "regression_tests/picture_attributes.rs"]
mod picture_attributes;
#[path = "regression_tests/picture_effect_contracts.rs"]
mod picture_effect_contracts;
#[path = "regression_tests/plural_through_edits.rs"]
mod plural_through_edits;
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
#[path = "regression_tests/track_remove.rs"]
mod track_remove;
#[path = "regression_tests/unlink.rs"]
mod unlink;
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
        Self::with_profile(None).await
    }

    async fn with_profile(profile: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let service = Service::open(root.path().join("data"), None).await.unwrap();
        let context = profile.map_or_else(
            || service.owner(),
            |name| service.profile_context(name).unwrap(),
        );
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
        let command = request.command.id.clone();
        let fixture_key = request.idempotency_key.clone();
        let response = self.service.dispatch(self.context.clone(), request).await;
        assert!(
            response.ok,
            "{command} {fixture_key:?}: {:?}",
            response.error
        );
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
        let command = &request.command.id;
        let operation = commands::descriptor(command).expect("Registered fixture command");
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
        assert_eq!(response.error.unwrap().code, code, "{command}");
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
        match operation.state_class {
            StateClass::Query => {
                assert!(request.replay_scope.is_none() && request.idempotency_key.is_none());
            }
            StateClass::DurableMutation => assert!(
                self.service
                    .store
                    .replay_with_clock(&self.context.principal, &request, || self
                        .service
                        .clock
                        .now())
                    .unwrap()
                    .is_none(),
                "{command} retained a receipt for a rejected mutation"
            ),
            state => panic!("{command} has unsupported fixture state {state:?}"),
        }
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
    compatibility::compatibility_and_zero_delta().await;
}

pub(in crate::runtime) async fn linked_edits() {
    linked_operations::linked_edits().await;
    add_edit_test::cases().await;
    track_remove::cases().await;
    extract_subsequence::cases().await;
    plural_through_edits::cases().await;
    clip_gain_test::cases().await;
    clip_participation::cases().await;
    marker_navigation::cases().await;
    gap_navigation::cases().await;
}

pub(in crate::runtime) async fn public_link_producer() {
    link_producer::public_link_producer().await;
}
