//! Real indexed clip rows at a fractional frame rate exercise selected exchange capture.
use super::*;
use nw_domain::{
    interchange::{CutTrack, export_otio},
    media::{InterchangeGrid, capture_interchange_track, capture_mixed},
    time::TimeRange,
};

fn frame(at: i64) -> Rational {
    Rational::new(at * 1001, 30_000).unwrap()
}

fn frames(start: i64, end: i64) -> TimeRange {
    TimeRange {
        start: frame(start),
        end: frame(end),
    }
}

pub(super) fn cases() {
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path()).unwrap();
    let mut fixture = Fixture::new(&store);
    let created = fixture.apply(
        ProjectEditIntent::Sequence(SequenceInput {
            name: "Fractional picture cuts".into(),
            settings: SequenceSettings {
                width: 64,
                height: 48,
                frame_rate: Rational::new(30_000, 1001).unwrap(),
                sample_rate: 48_000,
                audio_layout: "stereo".into(),
                composition: None,
            },
            tracks: ["Selected", "Unrelated A", "Unrelated B"]
                .into_iter()
                .map(|name| TrackInput {
                    kind: TrackKind::Video,
                    name: name.into(),
                })
                .collect(),
        }),
        false,
    );
    let created = &created["created"];
    let sequence: EntityId = serde_json::from_value(created["sequence_id"].clone()).unwrap();
    let tracks: [EntityId; 3] = [0, 1, 2]
        .map(|index| serde_json::from_value(created["tracks"][index]["id"].clone()).unwrap());
    let placement = |track: &EntityId, start| {
        let rgba = [0.25, 0.5, 0.75, 1.0];
        let duration = Rational::new(1, 1).unwrap();
        (
            PlaceInput {
                sequence_id: sequence.clone(),
                track_id: track.clone(),
                source: PlaceSource::SolidColor { rgba, duration },
                source_range: SourceSpan {
                    start: Rational::ZERO,
                    end: frame(1),
                },
                source_clock: None,
                sequence_start: frame(start),
                collision: "reject".into(),
            },
            SourceBinding::SolidColor { rgba, duration },
        )
    };
    let (placed, source) = placement(&tracks[0], 0);
    let first = fixture.apply(ProjectEditIntent::Place(Box::new(placed), source), false);
    let first: EntityId = serde_json::from_value(first["created"]["clip_ids"][0].clone()).unwrap();
    let mut unrelated = Vec::new();
    // Keep each setup receipt within the reversible patch byte budget.
    const IMPORT_BATCH: usize = 8;
    for track in &tracks[1..] {
        for start in (0..64).step_by(IMPORT_BATCH) {
            let end = start + IMPORT_BATCH as i64;
            let imported = fixture.apply(
                ProjectEditIntent::ImportCuts {
                    target: CutTrack::Exact {
                        kind: TrackKind::Video,
                        range: frames(start, end),
                        mismatch: "OTIO_INVALID",
                    },
                    document_sha256: format!("{start:064x}"),
                    placements: (start..end).map(|index| placement(track, index)).collect(),
                },
                false,
            );
            let ids: Vec<EntityId> =
                serde_json::from_value(imported["created"]["clip_ids"].clone()).unwrap();
            assert_eq!(ids.len(), IMPORT_BATCH);
            unrelated.extend(ids);
        }
    }
    assert_eq!(unrelated.len(), 128);
    fixture.apply(
        ProjectEditIntent::Link(LinkInput {
            clip_ids: vec![first.clone(), unrelated[0].clone()],
            link_policy: LinkPolicy::Expand,
        }),
        false,
    );

    let read = store.project_read(fixture.project.as_str()).unwrap();
    let revision = read.header().revision;
    assert_eq!(
        capture_interchange_track(
            &read,
            &sequence,
            Revision(revision.0 - 1),
            frames(0, 1),
            &tracks[0],
            InterchangeGrid::SelectedPicture,
        )
        .unwrap_err()
        .code,
        "STALE_REVISION"
    );
    assert_eq!(
        capture_mixed(&read, &sequence, revision, frames(0, 1))
            .unwrap_err()
            .code,
        "OFF_GRID"
    );
    assert_eq!(
        capture_mixed(&read, &sequence, revision, frames(0, 70))
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    for range in [frames(0, 1), frames(0, 70)] {
        let capture = capture_interchange_track(
            &read,
            &sequence,
            revision,
            range,
            &tracks[0],
            InterchangeGrid::SelectedPicture,
        )
        .unwrap();
        assert_eq!(capture.tracks.len(), 1);
        assert_eq!(capture.tracks[0].id, tracks[0]);
        assert_eq!(capture.tracks[0].clips.len(), 1);
        assert_eq!(capture.tracks[0].clips[0].id, first);
        assert!(
            capture.facts.iter().any(|fact| fact.id == unrelated[0]),
            "Selected clip still captures its linked dependency"
        );
        assert!(
            capture
                .facts
                .iter()
                .all(|fact| !unrelated[1..].contains(&fact.id)),
            "Unrelated indexed occurrences are not part of the exchange capture"
        );
        let exported = export_otio(&capture, &tracks[0]).unwrap();
        assert_eq!(exported.range, range);
        assert_eq!(exported.revision, revision);
        let document: Value = serde_json::from_str(&exported.document).unwrap();
        let items = document["tracks"]["children"][0]["children"]
            .as_array()
            .unwrap();
        assert_eq!(
            items[0]["source_range"]["duration"]["value"].as_i64(),
            Some(1)
        );
        assert_eq!(
            items
                .iter()
                .filter(|item| item["OTIO_SCHEMA"] == "Clip.2")
                .count(),
            1
        );
    }
    assert_eq!(
        capture_interchange_track(
            &read,
            &sequence,
            revision,
            frames(0, 1),
            &tracks[0],
            InterchangeGrid::Mixed,
        )
        .unwrap_err()
        .code,
        "OFF_GRID"
    );
}
