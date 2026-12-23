//! Check the same acquired track used by lane lists and the editor detail panel.
use super::*;

pub(super) async fn verify(fixture: &Fixture, id: &EntityId, gain: i16) {
    let (payload, revision) = {
        let entity = fixture.entity(id);
        let payload: Track = entity.payload("track").unwrap();
        assert_eq!(entity.kind_version, if gain == 0 { 1 } else { 2 });
        assert_eq!(entity.track_gain_centidb().unwrap(), gain);
        let read = fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap();
        let rows = read
            .track_page(&payload.sequence_id, None, 16, 65536)
            .unwrap();
        let projected = rows
            .items
            .iter()
            .find(|row| row["id"] == id.as_str())
            .unwrap();
        if gain == 0 {
            assert!(projected.get("gain_centidb").is_none());
        } else {
            assert_eq!(projected["gain_centidb"], gain);
        }
        (payload, read.header().revision)
    };

    let mut request = Request::query(
        "projects.inspect",
        json!({"projection":"entity","entity_id":id,"revision":revision}),
    );
    request.project = Some(ProjectRef {
        id: fixture.project.to_string(),
        expected_revision: None,
    });
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), request)
        .await;
    assert!(response.ok, "{:?}", response.error);
    assert!(response.receipt_id.is_none());
    let detail = &response.result.unwrap()["entity"];
    assert_eq!(detail["kind"], "audio");
    assert_eq!(detail["kind_version"], if gain == 0 { 1 } else { 2 });
    assert!(detail.get("payload_json").is_none());
    if gain == 0 {
        assert!(detail.get("gain_centidb").is_none());
    } else {
        assert_eq!(detail["gain_centidb"], gain);
    }
    let decoded: Track = serde_json::from_value(detail.clone()).unwrap();
    assert_eq!(decoded.sequence_id, payload.sequence_id);
    assert_eq!(decoded.grid, payload.grid);
    assert_eq!(decoded.order, payload.order);
    assert_eq!(decoded.clip_count, payload.clip_count);
    assert_eq!(decoded.locked, payload.locked);
}
