//! Exact registered still cadence through inert generated solids on held rows.
use super::*;

fn seconds(value: i64) -> Rational {
    Rational::new(value, 1).unwrap()
}

pub(super) fn cases() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    let mut fixture = Fixture::new(&store);
    let created = fixture.apply(
        ProjectEditIntent::Sequence(SequenceInput {
            name: "Registered still cadence".into(),
            settings: SequenceSettings {
                width: 64,
                height: 48,
                frame_rate: seconds(4),
                sample_rate: 48_000,
                audio_layout: "stereo".into(),
                composition: Some(CompositionPolicy::EncodedRgb8StraightSourceOverV1),
            },
            tracks: ["Original", "Foreground"]
                .into_iter()
                .map(|name| TrackInput {
                    kind: TrackKind::Video,
                    name: name.into(),
                })
                .collect(),
        }),
        false,
    );
    let sequence =
        serde_json::from_value::<EntityId>(created["created"]["sequence_id"].clone()).unwrap();
    let tracks = &created["created"]["tracks"];
    let original = serde_json::from_value::<EntityId>(tracks[0]["id"].clone()).unwrap();
    let foreground = serde_json::from_value::<EntityId>(tracks[1]["id"].clone()).unwrap();
    let asset_id = Uuid::new_v4().to_string();
    let binding = SourceBinding::Registered {
        asset_id: asset_id.clone(),
        content_sha256: "ab".repeat(32),
        probe_sha256: "cd".repeat(32),
        stream_index: 0,
        media_kind: TrackKind::Video,
        extent_verification: "pending".into(),
        scene_range: None,
        source_clock: None,
    };
    let mut place = |track_id, start, end, source, binding| {
        let result = fixture.apply(
            ProjectEditIntent::Place(
                Box::new(PlaceInput {
                    sequence_id: sequence.clone(),
                    track_id,
                    source,
                    source_range: SourceSpan {
                        start: Rational::ZERO,
                        end: seconds(end - start),
                    },
                    sequence_start: seconds(start),
                    source_clock: None,
                    collision: "reject".into(),
                }),
                binding,
            ),
            false,
        );
        serde_json::from_value::<EntityId>(result["created"]["clip_ids"][0].clone()).unwrap()
    };
    let original_clip = place(
        original,
        0,
        8,
        PlaceSource::Registered {
            asset_id,
            stream_index: 0,
        },
        binding,
    );
    let mut solids = Vec::new();
    for (start, alpha) in [(1, 0.0), (3, 0.0), (5, 0.0), (7, 1.0)] {
        let rgba = [1.0, 0.0, 0.0, alpha];
        let duration = seconds(1);
        solids.push(place(
            foreground.clone(),
            start,
            start + 1,
            PlaceSource::SolidColor { rgba, duration },
            SourceBinding::SolidColor { rgba, duration },
        ));
    }

    let read = store.project_read(fixture.project.as_str()).unwrap();
    let revision = read.header().revision;
    let at = seconds(3);
    let authored = media::capture_mixed_frame(&read, &sequence, revision, at).unwrap();
    assert_eq!(
        media::visible_occurrence(&authored, at).unwrap().id,
        solids[1]
    );
    let still = media::capture_still_with_cadence(&read, &sequence, revision, at).unwrap();
    assert_eq!(
        media::video_layers(&still.frame, at)
            .unwrap()
            .base
            .unwrap()
            .id,
        original_clip
    );
    assert_eq!(still.frame.facts.len(), authored.facts.len());
    assert_eq!(still.picture.range.start, Rational::ZERO);
    assert_eq!(still.picture.range.end, seconds(7));
    assert_eq!(still.output_frame, 12);
    let inside = Rational::new(13, 4).unwrap();
    let later = media::capture_still_with_cadence(&read, &sequence, revision, inside).unwrap();
    assert_eq!(later.picture.range, still.picture.range);
    assert_eq!(later.output_frame, 13);
    let graph = media::compile_mixed_picture(&still.picture).unwrap();
    let [span] = graph.as_slice() else {
        panic!("Expected one visible registered run")
    };
    assert_eq!(span.frame_count, "28");
    assert_eq!(span.window.as_ref().unwrap().range, still.picture.range);
    assert!(span.foreground.is_none());
    let fact_set = serde_json::to_value(&still).unwrap();
    let boundary_facts = fact_set["boundary_facts"].as_array().unwrap();
    let upper_source = |index: usize| {
        read.entity(&solids[index])
            .unwrap()
            .payload::<Clip>("clip")
            .unwrap()
            .source_id
    };
    for index in [0, 1, 2] {
        let source_id = upper_source(index);
        let exact = read.raw_entity(&source_id).unwrap().unwrap();
        assert!(boundary_facts.iter().any(|fact| {
            fact["id"] == source_id.as_str() && fact["sha256"] == domain::hash(exact.as_bytes())
        }));
    }
    let previous_source = upper_source(0);
    let active_source = upper_source(1);
    drop(read);

    // Rounded zero differs from exact authored zero, both at a cut and at the frame.
    let replace_alpha = |source: &EntityId| {
        let read = store.project_read(fixture.project.as_str()).unwrap();
        let mut entity = read.entity(source).unwrap();
        let mut payload: Value = serde_json::from_str(&entity.payload_json).unwrap();
        payload["rgba"][3] = json!(0.001);
        entity.payload_json = serde_json::to_string(&payload).unwrap();
        entity.payload_sha256 = domain::hash(entity.payload_json.as_bytes());
        drop(read);
        replace_raw(&store, &fixture.project, source, &entity.bytes().unwrap());
    };
    replace_alpha(&previous_source);
    let read = store.project_read(fixture.project.as_str()).unwrap();
    let changed = media::capture_still_with_cadence(&read, &sequence, revision, at).unwrap();
    assert_eq!(changed.picture.range.start, seconds(2));
    assert_eq!(changed.output_frame, 4);
    assert_ne!(serde_json::to_value(changed).unwrap(), fact_set);
    drop(read);

    replace_alpha(&active_source);
    let read = store.project_read(fixture.project.as_str()).unwrap();
    let partial = media::capture_still_with_cadence(&read, &sequence, revision, at).unwrap();
    assert_eq!(partial.frame.tracks[1].clips[0].straight_alpha, Some(0));
    assert_eq!(
        media::compile_mixed_picture(&partial.picture)
            .unwrap_err()
            .code,
        "UNSUPPORTED_COMPOSITION"
    );
}
