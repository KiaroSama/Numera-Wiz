//! Exercise the owner fence at the join probe and mixed qualification launch boundaries.
use super::*;
use nw_domain::{media::MixedCapture, time::Rational};

pub(super) async fn exercise() {
    join_review().await;
    mixed_review().await;
}

async fn join_review() {
    let (root, service, _, original, _) = preflight_fixture().await;
    let mut asset = service
        .store
        .get_plan(original.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap()
        .source;
    asset.creator = service.owner().principal;
    asset.probe.format = "matroska".into();
    asset.probe.container_duration = Some(Rational::new(1, 1).unwrap());
    asset.probe.streams.truncate(1);
    asset
        .probe
        .stream_details
        .insert(0, json!({"time_base":"1/1000"}));
    asset.probe.verification_scope = "Tracked FFV1 join fixture".into();
    let clip = include_bytes!("../../../../../../examples/quickstart/clip.mkv");
    let mut inputs = Vec::new();
    for name in ["join-first.mkv", "join-second.mkv"] {
        let path = root.path().join(name);
        std::fs::write(&path, clip).unwrap();
        let mut input = asset.clone();
        input.id = Uuid::new_v4().to_string();
        input.display_name = name.into();
        input.identity = files::identity(&path, &CancellationToken::new()).unwrap();
        input.source_object = Some(files::source_object(&path).unwrap());
        service
            .store
            .put(&named("asset", &input.id).unwrap(), &input)
            .unwrap();
        inputs.push(input.id);
    }
    let output = root.path().join("joined.mkv");
    let request = Request::query(
        "media.join",
        json!({
            "inputs_in_order": inputs, "output": files::path_text(&output).unwrap(),
            "audio":"drop", "strategy":"copy", "metadata":"strip",
        }),
    );
    let launch = || {
        let worker = service.clone();
        let request = request.clone();
        tokio::task::spawn_blocking(move || {
            // Run the actual route after ingress so an early guard cannot hide a missing launch scope.
            let guard = worker.mutation.lock().unwrap();
            worker.registered_media(DispatchInput {
                params: request.params.clone(),
                request,
                context: worker.owner(),
                cancellation: CancellationToken::new(),
                guard: Some(guard),
                policy: None,
                now: worker.clock.now().unwrap(),
                runtime: tokio::runtime::Handle::current(),
            })
        })
    };
    let retained = service.store.list::<Plan>("plan/", 16).unwrap().len();
    let error = launch()
        .await
        .unwrap()
        .err()
        .expect("join reached the native launcher");
    assert_eq!(error.code, "PROCESS_LAUNCH_FAILED", "{error:?}");
    service.quarantine_execution_async().await;
    let refused = launch().await.unwrap().err().expect("join launch refused");
    assert_quarantined(refused);
    assert_eq!(
        service.store.list::<Plan>("plan/", 16).unwrap().len(),
        retained
    );
    assert!(!output.exists());
}

async fn mixed_review() {
    let (_root, service, _, _, _) = preflight_fixture().await;
    let sequence = Uuid::new_v4().to_string();
    let capture: MixedCapture = serde_json::from_value(json!({
        "project_id":Uuid::new_v4().to_string(), "project_revision":"0",
        "sequence_id":sequence, "header_sha256":"a".repeat(64), "header_bytes":36,
        "range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
        "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},
            "sample_rate":48000,"audio_layout":"mono"},
        "facts":[{"id":sequence,"sha256":"b".repeat(64),"bytes":36}], "tracks":[],
    }))
    .unwrap();
    let launch = || {
        let worker = service.clone();
        let capture = capture.clone();
        tokio::task::spawn_blocking(move || {
            worker.qualify_mixed_review_tools(&capture, true, &CancellationToken::new())
        })
    };
    let error = launch().await.unwrap().unwrap_err();
    assert_eq!(error.code, "PROCESS_LAUNCH_FAILED", "{error:?}");
    service.quarantine_execution_async().await;
    assert_quarantined(launch().await.unwrap().unwrap_err());
}

fn assert_quarantined(error: DomainError) {
    let expected = scheduler::execution_quarantined_error();
    assert_eq!(error.code, expected.code);
    assert_eq!(error.message, expected.message);
}
