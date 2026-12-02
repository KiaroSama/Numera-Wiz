//! Exercise exact copied timeline facts through the normal owner routes.
use super::*;
use nw_domain::{projects::clipboard as contract, time::Rational};

pub(super) async fn cases() {
    super::picture_attributes::append_selected_effects().await;
    let fixture = Fixture::new().await;
    let initial: Clip = fixture.entity(&fixture.clips[0]).payload("clip").unwrap();
    let time = |seconds| Rational::new(seconds, 1).unwrap();
    let target_track = fixture
        .entity(&fixture.clips[2])
        .payload::<Clip>("clip")
        .unwrap()
        .track_id;
    let (asset, media) = super::source_patch::registered_asset(&fixture);
    let source_plan = fixture.request("clips.place","clipboard-source",json!({
        "sequence_id":initial.sequence_id,"track_id":target_track,
        "source":{"kind":"registered","asset_id":asset,"stream_index":2},"source_clock":"asset_relative",
        "source_range":{"start":time(1),"end":time(2)},"sequence_start":time(2),"collision":"reject"
    }));
    let source = fixture.accept(source_plan).await;
    let answer_id = |value: &Value| EntityId::parse(value.as_str().unwrap()).unwrap();
    let registered = answer_id(&source["created"]["clip_ids"][0]);
    let primary = fixture.clips[0].clone();
    fixture
        .accept(fixture.request(
            "clips.link",
            "clipboard-link",
            json!({"clip_ids":[primary,registered],"link_policy":"expand"}),
        ))
        .await;
    let mut original_entity = fixture.entity(&primary);
    original_entity.references.push(EntityReference {
        role: "link".into(),
        target: registered.clone(),
    });
    fixture.install_future_envelope(original_entity);
    fixture.accept(fixture.request("effects.add","clipboard-effect",json!({"clip_id":primary,"effect":{
        "capability_id":"nw.video.color.invert_channels","channels":"red","mix_basis_points":10000,"bypass":false
    }}))).await;

    let mut copy = fixture.request(
        contract::COPY,
        "clipboard-copy",
        json!({
            "sequence_id":initial.sequence_id,"clip_ids":[primary],"link_policy":"expand",
        }),
    );
    let revision = copy
        .project
        .as_mut()
        .unwrap()
        .expected_revision
        .take()
        .unwrap();
    copy.params["revision"] = json!(revision);
    copy.replay_scope = None;
    copy.idempotency_key = None;
    let response = fixture
        .service
        .dispatch(fixture.context.clone(), copy.clone())
        .await;
    assert!(
        response.ok && response.receipt_id.is_none(),
        "{:?}",
        response.error
    );
    let capture: contract::Capture = serde_json::from_value(response.result.unwrap()).unwrap();
    assert_eq!(capture.linked_clip_ids.len(), 2);
    assert!(capture.linked_clip_ids.contains(&registered));
    assert_eq!(capture.timeline_span.start, time(0));
    assert_eq!(capture.timeline_span.end, time(3));

    let root = fixture
        .service
        .store
        .project_read(fixture.project.as_str())
        .unwrap()
        .header()
        .root_bin_id
        .clone();
    fixture
        .accept(fixture.request(
            "bins.add",
            "clipboard-unrelated",
            json!({"parent_id":root,"name":"Before paste"}),
        ))
        .await;
    let stale_copy = fixture
        .service
        .dispatch(fixture.context.clone(), copy)
        .await;
    assert_eq!(stale_copy.error.unwrap().code, "STALE_REVISION");
    let paste = |key, at| {
        fixture.request(
            contract::DUPLICATE,
            key,
            serde_json::to_value(capture.paste(fixture.project.as_str(), time(at)).unwrap())
                .unwrap(),
        )
    };
    fixture
        .reject_unchanged(paste("clipboard-collision", 0), "CLIP_COLLISION")
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "clipboard-lock",
            json!({"track_id":target_track,"locked":true}),
        ))
        .await;
    fixture
        .reject_unchanged(paste("clipboard-locked", 6), "ENTITY_LOCKED")
        .await;
    fixture
        .accept(fixture.request(
            "tracks.set_locked",
            "clipboard-unlock",
            json!({"track_id":target_track,"locked":false}),
        ))
        .await;

    fixture
        .accept(fixture.move_request(0, 4, "clipboard-move-original"))
        .await;
    fixture
        .reject_unchanged(paste("clipboard-stale", 6), "STALE_CLIPBOARD")
        .await;
    fixture
        .accept(fixture.request("history.undo", "clipboard-undo-move", json!({})))
        .await;
    std::fs::remove_file(&media).unwrap();
    assert!(!media.exists());
    let primary_before = fixture.raw(&primary);
    let registered_before = fixture.raw(&registered);
    let request = paste("clipboard-paste", 6);
    let result = fixture.accept(request.clone()).await;
    assert_eq!(fixture.accept(request).await, result);
    let copies: Vec<_> = result["created"]["clip_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(answer_id)
        .collect();
    assert_eq!(copies.len(), 2);
    assert_eq!(
        result["created"]["primary_track_id"],
        json!(initial.track_id)
    );
    let primary_copy = fixture.entity(&copies[0]);
    let clip: Clip = primary_copy.payload("clip").unwrap();
    let second: Clip = fixture.entity(&copies[1]).payload("clip").unwrap();
    let original: Clip = fixture.entity(&primary).payload("clip").unwrap();
    let media_clip: Clip = fixture.entity(&registered).payload("clip").unwrap();
    assert_eq!(clip.sequence_start, time(6));
    assert_eq!(second.sequence_start, time(8));
    assert_eq!(clip.source_range, original.source_range);
    assert_eq!(second.source_range, media_clip.source_range);
    assert_eq!(clip.source_id, original.source_id);
    assert_eq!(second.source_id, media_clip.source_id);
    assert_ne!(clip.occurrence_id, original.occurrence_id);
    assert_ne!(second.occurrence_id, media_clip.occurrence_id);
    assert_eq!(clip.link_group_id, second.link_group_id);
    assert_ne!(clip.link_group_id, original.link_group_id);
    assert!(
        primary_copy
            .references
            .iter()
            .any(|reference| reference.role == "link" && reference.target == copies[1])
    );
    assert_eq!(
        primary_copy.clip_effects().unwrap(),
        fixture.entity(&primary).clip_effects().unwrap()
    );
    assert_eq!(fixture.raw(&primary), primary_before);
    assert_eq!(fixture.raw(&registered), registered_before);

    let raw = fixture.raw(&copies[0]);
    fixture
        .accept(fixture.request("history.undo", "clipboard-undo", json!({})))
        .await;
    assert!(
        fixture
            .service
            .store
            .project_read(fixture.project.as_str())
            .unwrap()
            .raw_entity(&copies[0])
            .unwrap()
            .is_none()
    );
    fixture
        .accept(fixture.request("history.redo", "clipboard-redo", json!({})))
        .await;
    assert_eq!(fixture.raw(&copies[0]), raw);
    let no_capture = fixture.request(contract::DUPLICATE,"clipboard-duplicate",json!({
        "sequence_id":initial.sequence_id,"clip_ids":[primary],"link_policy":"expand","collision":"reject","sequence_start":time(10)
    }));
    let direct = fixture.accept(no_capture).await;
    assert_eq!(direct["created"]["clip_ids"].as_array().unwrap().len(), 2);
}
