use super::*;
use nw_domain::batches::{BatchPlan, FailurePolicy, PlannedItem, UnresolvedPolicy};

pub(super) async fn exercise() {
    let (_root, service, reader, request, _) = preflight_fixture().await;
    let child = service
        .store
        .get_plan(request.params["plan_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let mut registered = child.source;
    let asset_key = named("asset", &registered.id).unwrap();
    let mut profile: AccessProfile = service.store.get("profile/preflight").unwrap().unwrap();
    profile
        .allowed_command_ids
        .insert("batches.plan_inspect".into());
    service.store.put("profile/preflight", &profile).unwrap();
    service.store.put(&asset_key, &registered).unwrap();

    let mut plan = BatchPlan {
        schema_version: 1,
        id: "batch-privacy-fixture".into(),
        creator: reader.principal.clone(),
        data_root: service.store.root_id().into(),
        hash: String::new(),
        created_at: "100".into(),
        expires_at: "200".into(),
        failure_policy: FailurePolicy::ContinueWithRejected,
        unresolved_policy: UnresolvedPolicy::Reject,
        unresolved: Vec::new(),
        items: vec![PlannedItem {
            index: 0,
            asset_id: registered.id.clone(),
            source_sha256: registered.identity.sha256.clone(),
            source_bytes: registered.identity.bytes.clone(),
            output_name: "output.mkv".into(),
            requested_output: child.output,
            plan: None,
            action: None,
            error: Some(DomainError::new(
                "OUTPUT_EXISTS",
                "Fixture target unavailable",
            )),
            companion: None,
            extraction: None,
            packet_cut: None,
        }],
        folder_intake: None,
    };
    plan.hash = plan.digest().unwrap();
    service
        .store
        .put("batch-plan/batch-privacy-fixture", &plan)
        .unwrap();
    let inspect = || Request::query("batches.plan_inspect", json!({"id":plan.id}));
    let asset_creator = registered.creator.clone();
    let expected = &plan.items[0];
    for visible in [true, false, false] {
        let response = service.dispatch(reader.clone(), inspect()).await;
        assert!(response.ok, "{response:?}");
        let result = response.result.unwrap();
        assert_eq!(result["hash"], plan.hash);
        let item = &result["items"][0];
        assert_eq!(item["asset_id"], expected.asset_id);
        assert_eq!(item["error"]["code"], "OUTPUT_EXISTS");
        assert_eq!(
            item["source_sha256"],
            if visible {
                &expected.source_sha256[..]
            } else {
                ""
            }
        );
        assert_eq!(
            item["source_bytes"],
            if visible {
                &expected.source_bytes[..]
            } else {
                ""
            }
        );
        if registered.creator == asset_creator {
            registered.creator = "independent-asset-owner".into();
        } else {
            registered.creator.clone_from(&asset_creator);
            profile.read_roots.clear();
            profile.revision += 1;
            service.store.put("profile/preflight", &profile).unwrap();
        }
        service.store.put(&asset_key, &registered).unwrap();
    }
    let response = service.dispatch(service.owner(), inspect()).await;
    assert!(response.ok, "{response:?}");
    let item = &response.result.as_ref().unwrap()["items"][0];
    assert_eq!(item["source_sha256"], expected.source_sha256);
    assert_eq!(item["source_bytes"], expected.source_bytes);
}
