//! Shared deterministic inputs and mutations for runtime owner tests.
use super::super::*;

pub(in super::super) async fn preflight_fixture()
-> (tempfile::TempDir, Arc<Service>, Context, Request, PathBuf) {
    use nw_domain::{mux::*, records::MediaProbe};
    let root = tempfile::tempdir().unwrap();
    let programs = root.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let ffmpeg = programs.join("ffmpeg");
    let ffprobe = programs.join("ffprobe");
    // Synthetic components are hashed for plan identity; no media executable is launched.
    std::fs::write(&ffmpeg, b"preflight identity fixture").unwrap();
    std::fs::write(&ffprobe, b"preflight identity fixture").unwrap();
    let service = Service::open(root.path().join("data"), Some((ffmpeg, ffprobe)))
        .await
        .unwrap();
    let canonical_root = files::path_text(&std::fs::canonicalize(root.path()).unwrap()).unwrap();
    let profile = AccessProfile {
        schema_version: 2,
        id: "preflight".into(),
        name: "preflight".into(),
        principal: "preflight-principal".into(),
        revision: 1,
        enabled: true,
        client_sessions: false,
        mode: ProfileMode::Operate,
        owned_object_access: true,
        allowed_command_ids: ["jobs.submit".into(), "access.replay_scope.create".into()].into(),
        object_grants: Vec::new(),
        read_roots: vec![canonical_root.clone()],
        write_roots: vec![canonical_root],
    };
    service.store.put("profile/preflight", &profile).unwrap();
    let context = service.profile_context("preflight").unwrap();
    let source = root.path().join("source.mkv");
    std::fs::write(&source, b"synthetic preflight bytes, not a media container").unwrap();
    let asset = Asset {
        source_object: Some(files::source_object(&source).unwrap()),
        id: "preflight-asset".into(),
        creator: context.principal.clone(),
        display_name: "source.mkv".into(),
        identity: files::identity(&source, &CancellationToken::new()).unwrap(),
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: Default::default(),
            streams: vec![
                Stream {
                    index: 0,
                    kind: StreamKind::Video,
                    codec: "ffv1".into(),
                    tags: Default::default(),
                    dispositions: Default::default(),
                },
                Stream {
                    index: 1,
                    kind: StreamKind::Audio,
                    codec: "pcm_s16le".into(),
                    tags: Default::default(),
                    dispositions: Default::default(),
                },
            ],
            format: "synthetic-preflight".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "Synthetic preflight race, not actual media evidence".into(),
        },
    };
    let intent = CleanIntent {
        audio_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::SkipFile,
        },
        subtitle_selection: Selection {
            selector: Selector::All,
            no_match: NoMatch::AllowEmpty,
        },
        audio_order: Vec::new(),
        subtitle_order: Vec::new(),
        stream_tag_patches: Vec::new(),
        disposition_patches: Vec::new(),
        metadata_patch: None,
        chapter_import: None,
        preservation: Preservation::default(),
    };
    let output = root.path().join("output.mkv");
    let mut plan = service
        .engine()
        .unwrap()
        .clean_plan_at(
            asset,
            &output,
            &intent,
            &context.principal,
            service.clock.now().unwrap(),
        )
        .unwrap();
    plan.required_rights.as_mut().unwrap().data_root = service.store.root_id().into();
    plan.hash = nw_engine::plan_digest(&plan).unwrap();
    service
        .store
        .put(&named("plan", &plan.id).unwrap(), &plan)
        .unwrap();
    let mut request = Request::query(
        "jobs.submit",
        json!({"plan_id":plan.id,"plan_hash":plan.hash}),
    );
    request.replay_scope = Some(
        service
            .store
            .issue_scope(&context.principal, service.clock.now().unwrap())
            .unwrap(),
    );
    request.idempotency_key = Some("preflight-race".into());
    (root, service, context, request, output)
}

pub(super) async fn mutate(
    service: &Arc<Service>,
    context: &Context,
    scope: &str,
    id: &str,
    params: Value,
) -> Response {
    let mut request = Request::query(id, params);
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some(Uuid::new_v4().to_string());
    service.dispatch(context.clone(), request).await
}
