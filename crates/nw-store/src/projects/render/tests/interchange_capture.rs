//! Real indexed clip rows at a fractional frame rate exercise selected exchange capture.
use super::*;
use nw_domain::{
    interchange::{CutTrack, OtioImportInput, OtioSource, export_otio, fcp7, fcpxml},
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

fn final_cut_imports(sequence: &EntityId, track: &EntityId) {
    let target_url = "file://localhost/fixture.mov";
    let input = |document| OtioImportInput {
        sequence_id: sequence.clone(),
        track_id: track.clone(),
        start: None,
        document,
        sources: vec![OtioSource {
            target_url: target_url.into(),
            asset_id: "00000000-0000-4000-8000-000000000001".into(),
            stream_index: 0,
            content_sha256: "0".repeat(64),
        }],
    };
    let fcpxml_cut = |flags: &str, component: &str| {
        fcpxml::import(input(format!(
            r#"<fcpxml version="1.10"><resources>
            <asset id="media" duration="2s"{flags}>
                <media-rep kind="original-media" src="{target_url}"/>
            </asset></resources><project><sequence duration="1s"><spine>
                <asset-clip ref="media" duration="1s"{component}/>
            </spine></sequence></project></fcpxml>"#,
        )))
    };
    for (flags, component, kind) in [
        ("", r#" srcEnable="video""#, TrackKind::Video),
        ("", r#" srcEnable="audio""#, TrackKind::Audio),
        (r#" hasVideo="1""#, "", TrackKind::Video),
        (r#" hasAudio="1""#, r#" srcEnable="all""#, TrackKind::Audio),
    ] {
        let cut = fcpxml_cut(flags, component).unwrap();
        assert_eq!(cut.kind, kind);
        assert_eq!(cut.cuts.len(), 1);
    }
    for (flags, component, code) in [
        (
            r#" hasVideo="0""#,
            r#" srcEnable="video""#,
            "FCPXML_UNREPRESENTABLE",
        ),
        (
            r#" hasAudio="0""#,
            r#" srcEnable="audio""#,
            "FCPXML_UNREPRESENTABLE",
        ),
        ("", r#" srcEnable="all""#, "FCPXML_UNREPRESENTABLE"),
        (
            r#" hasVideo="1" hasAudio="1""#,
            "",
            "FCPXML_UNREPRESENTABLE",
        ),
        (
            r#" hasVideo="true""#,
            r#" srcEnable="video""#,
            "FCPXML_INVALID",
        ),
    ] {
        assert_eq!(fcpxml_cut(flags, component).err().unwrap().code, code);
    }

    let xmeml_cut = |file: &str, offset: &str, clip_rate: &str, source_in, source_out| {
        fcp7::import(input(format!(
            r#"<xmeml version="5"><sequence><duration>48</duration>
            <rate><timebase>24</timebase></rate><media><video><track>
                <clipitem><start>0</start><end>24</end><in>0</in><out>48</out>
                    <file id="source"><pathurl>{target_url}</pathurl>
                        <rate><timebase>48</timebase></rate>
                    </file>
                </clipitem>
                <clipitem><start>24</start><end>48</end><in>{source_in}</in><out>{source_out}</out>
                    {clip_rate}{offset}{file}
                </clipitem>
            </track></video></media></sequence></xmeml>"#,
        )))
    };
    let reference = r#"<file id="source"/>"#;
    let assert_second_cut = |cuts: nw_domain::interchange::ImportedOtio| {
        assert_eq!(cuts.cuts.len(), 2);
        let second = &cuts.cuts[1].0;
        assert_eq!(second.sequence_start, Rational::new(1, 1).unwrap());
        assert_eq!(second.source_range.start, Rational::new(1, 1).unwrap());
        assert_eq!(second.source_range.end, Rational::new(2, 1).unwrap());
    };
    for offset in ["", "<subframeoffset>0</subframeoffset>"] {
        assert_second_cut(xmeml_cut(reference, offset, "", 48, 96).unwrap());
    }
    assert_second_cut(
        xmeml_cut(
            reference,
            "",
            "<rate><timebase>24</timebase></rate>",
            24,
            48,
        )
        .unwrap(),
    );
    assert_second_cut(
        xmeml_cut(
            r#"<file id="source"><rate><timebase>48</timebase><ntsc>FALSE</ntsc></rate></file>"#,
            "",
            "",
            48,
            96,
        )
        .unwrap(),
    );
    for (offset, code) in [
        ("1", "FCP7_UNREPRESENTABLE"),
        ("-1", "FCP7_UNREPRESENTABLE"),
        ("invalid", "FCP7_INVALID"),
        ("0.5", "FCP7_INVALID"),
    ] {
        let offset = format!("<subframeoffset>{offset}</subframeoffset>");
        assert_eq!(
            xmeml_cut(reference, &offset, "", 48, 96)
                .err()
                .unwrap()
                .code,
            code
        );
    }
    for file in [
        r#"<file id="source"><rate><timebase>24</timebase></rate></file>"#,
        r#"<file id="source"><pathurl>file://localhost/conflict.mov</pathurl></file>"#,
    ] {
        let error = xmeml_cut(file, "", "", 48, 96).err().unwrap();
        assert_eq!(error.code, "FCP7_INVALID");
        assert_eq!(error.message, "Conflicting xmeml file references");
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
    final_cut_imports(&sequence, &tracks[0]);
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
