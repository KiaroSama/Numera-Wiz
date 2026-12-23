//! Real indexed clip rows at a fractional frame rate exercise selected exchange capture.
use super::*;
use nw_domain::{
    interchange::{CutTrack, OtioImportInput, OtioSource, export_otio, fcp7, fcpxml},
    media::{InterchangeGrid, capture_interchange_track, capture_mixed},
    projects::source_clock::{Axis, RegisteredClock},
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

fn reduced_ntsc_round_trip(
    fixture: &mut Fixture<'_>,
    source_in_frame: i64,
    source_clock: Option<RegisteredClock>,
) {
    let rate = Rational::new(35_000, 1001).unwrap();
    assert_eq!(rate, Rational::new(5000, 143).unwrap());
    let duration = Rational::new(2002, 35_000).unwrap();
    let relative_start = Rational::new(source_in_frame * 1001, 35_000).unwrap();
    let relative_end = relative_start.checked_add(duration).unwrap();
    let origin = source_clock
        .as_ref()
        .map_or(Rational::ZERO, |clock| clock.asset_origin);
    let created = fixture.apply(
        ProjectEditIntent::Sequence(SequenceInput {
            name: "Reduced NTSC exchange".into(),
            settings: SequenceSettings {
                width: 64,
                height: 48,
                frame_rate: rate,
                sample_rate: 48_000,
                audio_layout: "stereo".into(),
                composition: None,
            },
            tracks: vec![TrackInput {
                kind: TrackKind::Video,
                name: "Picture".into(),
            }],
        }),
        false,
    );
    let sequence: EntityId =
        serde_json::from_value(created["created"]["sequence_id"].clone()).unwrap();
    let track: EntityId =
        serde_json::from_value(created["created"]["tracks"][0]["id"].clone()).unwrap();
    let asset_id = Uuid::new_v4().to_string();
    fixture.apply(
        ProjectEditIntent::Place(
            Box::new(PlaceInput {
                sequence_id: sequence.clone(),
                track_id: track.clone(),
                source: PlaceSource::Registered {
                    asset_id: asset_id.clone(),
                    stream_index: 0,
                },
                source_range: SourceSpan {
                    start: origin.checked_add(relative_start).unwrap(),
                    end: origin.checked_add(relative_end).unwrap(),
                },
                sequence_start: Rational::ZERO,
                source_clock: None,
                collision: "reject".into(),
            }),
            SourceBinding::Registered {
                asset_id,
                content_sha256: "ab".repeat(32),
                probe_sha256: "cd".repeat(32),
                stream_index: 0,
                media_kind: TrackKind::Video,
                extent_verification: "pending".into(),
                scene_range: None,
                source_clock,
            },
        ),
        false,
    );
    let read = fixture
        .store
        .project_read(fixture.project.as_str())
        .unwrap();
    let range = TimeRange {
        start: Rational::ZERO,
        end: duration,
    };
    let capture = capture_interchange_track(
        &read,
        &sequence,
        read.header().revision,
        range,
        &track,
        InterchangeGrid::SelectedPicture,
    )
    .unwrap();
    let exported = fcp7::export(&capture, &track).unwrap();
    assert!(
        exported
            .document
            .contains("<rate><timebase>35</timebase><ntsc>TRUE</ntsc></rate>")
    );
    assert!(exported.document.contains(&format!(
        "<in>{source_in_frame}</in><out>{}</out>",
        source_in_frame + 2
    )));
    let imported = fcp7::import(OtioImportInput {
        sequence_id: sequence,
        track_id: track,
        start: None,
        document: exported.document,
        sources: exported.sources,
    })
    .unwrap();
    assert_eq!(imported.range, range);
    assert_eq!(imported.cuts.len(), 1);
    let cut = &imported.cuts[0].0;
    assert_eq!(cut.source_range.start, relative_start);
    assert_eq!(cut.source_range.end, relative_end);
    assert!(matches!(
        cut.source_clock,
        Some(PlaceSourceClock::AssetRelative)
    ));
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
    let fcpxml_document = |version: &str,
                           asset_attrs: &str,
                           media: &str,
                           duration: &str,
                           sequence_attrs: &str,
                           story: &str| {
        fcpxml::import(input(format!(
            r#"<fcpxml version="{version}"><resources>
                <asset id="media"{asset_attrs}>{media}</asset>
                </resources><project><sequence duration="{duration}"{sequence_attrs}>
                    <spine>{story}</spine>
                </sequence></project></fcpxml>"#,
        )))
    };
    let explicit = format!(r#"<media-rep kind="original-media" src="{target_url}"/>"#);
    let fcpxml_story = |asset_attrs: &str, duration: &str, sequence_attrs: &str, story: &str| {
        fcpxml_document(
            "1.10",
            asset_attrs,
            &explicit,
            duration,
            sequence_attrs,
            story,
        )
    };
    let fcpxml_cut = |flags: &str, component: &str| {
        fcpxml_story(
            &format!(r#" duration="2s"{flags}"#),
            "1s",
            "",
            &format!(r#"<asset-clip ref="media" duration="1s"{component}/>"#),
        )
    };
    for (flags, component, kind) in [
        ("", r#" srcEnable="video""#, TrackKind::Video),
        ("", r#" srcEnable="audio""#, TrackKind::Audio),
        (r#" hasVideo="1""#, "", TrackKind::Video),
        (r#" hasAudio="1""#, r#" srcEnable="all""#, TrackKind::Audio),
        (
            r#" hasAudio="1" hasVideo="1" audioSources="1" audioChannels="2" videoSources="3""#,
            r#" srcEnable="audio""#,
            TrackKind::Audio,
        ),
        (
            r#" hasVideo="1" hasAudio="1" videoSources="1" audioSources="2""#,
            r#" srcEnable="video""#,
            TrackKind::Video,
        ),
    ] {
        let cut = fcpxml_cut(flags, component).unwrap();
        assert_eq!(cut.kind, kind);
        assert_eq!(cut.cuts.len(), 1);
        assert_eq!(cut.cuts[0].0.source_range.end, Rational::new(1, 1).unwrap());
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
        (
            r#" hasAudio="1" audioSources="2" audioChannels="2""#,
            r#" srcEnable="audio""#,
            "FCPXML_UNREPRESENTABLE",
        ),
        (
            r#" hasVideo="1" videoSources="2""#,
            r#" srcEnable="video""#,
            "FCPXML_UNREPRESENTABLE",
        ),
        (
            r#" hasVideo="1" videoSources="0""#,
            r#" srcEnable="video""#,
            "FCPXML_UNREPRESENTABLE",
        ),
        (
            r#" hasAudio="1" audioSources="two""#,
            r#" srcEnable="audio""#,
            "FCPXML_INVALID",
        ),
    ] {
        assert_eq!(fcpxml_cut(flags, component).err().unwrap().code, code);
    }
    let asset = r#" start="3s" duration="2s" hasVideo="1""#;
    let implied = r#"<asset-clip ref="media"/>"#;
    let default_original = format!(r#"<media-rep src="{target_url}"/>"#);
    let proxy = r#"<media-rep kind="proxy-media" src="file://localhost/proxy.mov"/>"#;
    for media in [
        default_original.clone(),
        format!("{proxy}{default_original}"),
    ] {
        assert!(fcpxml_document("1.10", asset, &media, "2s", "", implied).is_ok());
    }
    for (version, media) in [
        ("1.10", format!("{explicit}{default_original}")),
        ("1.10", proxy.to_owned()),
        ("1.11", default_original),
    ] {
        assert_eq!(
            fcpxml_document(version, asset, &media, "2s", "", implied)
                .err()
                .unwrap()
                .code,
            "FCPXML_INVALID",
        );
    }
    let legacy_asset = format!(r#"{asset} src="{target_url}""#);
    assert!(fcpxml_document("1.8", &legacy_asset, "", "2s", "", implied).is_ok());
    let cut = fcpxml_story(asset, "2s", "", implied).unwrap();
    assert_eq!(cut.cuts.len(), 1);
    assert_eq!(cut.cuts[0].0.sequence_start, Rational::ZERO);
    assert_eq!(cut.cuts[0].0.source_range.start, Rational::ZERO);
    assert_eq!(cut.cuts[0].0.source_range.end, Rational::new(2, 1).unwrap());
    for (attrs, duration, story, code) in [
        (r#" hasVideo="1""#, "2s", implied, "FCPXML_INVALID"),
        (asset, "1s", implied, "FCPXML_UNREPRESENTABLE"),
        (
            asset,
            "2s",
            r#"<asset-clip ref="media" start="4s"/>"#,
            "FCPXML_INVALID",
        ),
        (
            asset,
            "2s",
            r#"<asset-clip ref="media" duration=""/>"#,
            "FCPXML_INVALID",
        ),
        (
            asset,
            "2s",
            r#"<gap/><asset-clip ref="media" duration="1s"/>"#,
            "FCPXML_INVALID",
        ),
    ] {
        assert_eq!(
            fcpxml_story(attrs, duration, "", story).err().unwrap().code,
            code
        );
    }

    for (sequence_attrs, first, second) in [("", "0s", "1s"), (r#" tcStart="10s""#, "10s", "11s")] {
        let story = format!(
            r#"<asset-clip ref="media" offset="{first}" duration="1s"/>
            <asset-clip ref="media" offset="{second}" duration="1s"/>"#,
        );
        let cuts = fcpxml_story(asset, "2s", sequence_attrs, &story)
            .unwrap()
            .cuts;
        assert_eq!(cuts.len(), 2);
        assert_eq!(cuts[0].0.sequence_start, Rational::ZERO);
        assert_eq!(cuts[1].0.sequence_start, Rational::new(1, 1).unwrap());
    }
    let no_offset = r#"<asset-clip ref="media" duration="1s"/>"#;
    for (sequence_attrs, story) in [
        ("", format!("{no_offset}{no_offset}")),
        (r#" tcStart="10s""#, no_offset.to_owned()),
    ] {
        assert_eq!(
            fcpxml_story(asset, "2s", sequence_attrs, &story)
                .err()
                .unwrap()
                .code,
            "FCPXML_UNREPRESENTABLE",
        );
    }

    let versioned_xmeml_cut = |version: &str,
                               file: &str,
                               metadata: &str,
                               clip_rate: &str,
                               source_in,
                               source_out| {
        fcp7::import(input(format!(
            r#"<xmeml version="{version}"><sequence><duration>48</duration>
            <rate><timebase>24</timebase></rate><media><video><track>
                <clipitem><start>0</start><end>24</end><in>0</in><out>48</out>
                    <sourcetrack><mediatype>video</mediatype><trackindex>2</trackindex></sourcetrack>
                    <file id="source"><pathurl>{target_url}</pathurl>
                        <rate><timebase>48</timebase></rate>
                    </file>
                </clipitem>
                <clipitem><duration>144</duration><start>24</start><end>48</end>
                    <in>{source_in}</in><out>{source_out}</out>{clip_rate}{metadata}{file}
                </clipitem>
            </track></video></media></sequence></xmeml>"#,
        )))
    };
    let xmeml_cut = |file: &str, metadata: &str, clip_rate: &str, source_in, source_out| {
        versioned_xmeml_cut("5", file, metadata, clip_rate, source_in, source_out)
    };
    let reference = r#"<file id="source"/>"#;
    let assert_second_cut = |cuts: nw_domain::interchange::ImportedOtio| {
        assert_eq!(cuts.cuts.len(), 2);
        let second = &cuts.cuts[1].0;
        assert_eq!(second.sequence_start, Rational::new(1, 1).unwrap());
        assert_eq!(second.source_range.start, Rational::new(1, 1).unwrap());
        assert_eq!(second.source_range.end, Rational::new(2, 1).unwrap());
        assert!(matches!(
            second.source_clock,
            Some(nw_domain::projects::PlaceSourceClock::AssetRelative)
        ));
        assert!(matches!(
            &second.source,
            PlaceSource::Registered {
                stream_index: 0,
                ..
            }
        ));
    };
    for metadata in [
        "",
        "<subframeoffset>0</subframeoffset>",
        "<stillframe>FALSE</stillframe><stillframeoffset>0</stillframeoffset>",
    ] {
        assert_second_cut(xmeml_cut(reference, metadata, "", 48, 96).unwrap());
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
    for (metadata, code) in [
        ("<stillframe>TRUE</stillframe>", "FCP7_UNREPRESENTABLE"),
        (
            "<stillframeoffset>1</stillframeoffset>",
            "FCP7_UNREPRESENTABLE",
        ),
        ("<stillframe>invalid</stillframe>", "FCP7_INVALID"),
        ("<stillframeoffset>0.5</stillframeoffset>", "FCP7_INVALID"),
    ] {
        assert_eq!(
            xmeml_cut(reference, metadata, "", 48, 96)
                .err()
                .unwrap()
                .code,
            code
        );
    }
    for version in ["4", "5"] {
        for metadata in [
            "<compositemode>normal</compositemode>",
            "<mixedratesoffset>0</mixedratesoffset>",
            "<sourcetrack><mediatype>video</mediatype><trackindex>2</trackindex></sourcetrack>",
        ] {
            assert_second_cut(
                versioned_xmeml_cut(version, reference, metadata, "", 48, 96).unwrap(),
            );
        }
        for (metadata, code) in [
            (
                "<compositemode>mask</compositemode>",
                "FCP7_UNREPRESENTABLE",
            ),
            (
                "<mixedratesoffset>1</mixedratesoffset>",
                "FCP7_UNREPRESENTABLE",
            ),
            (
                "<mixedratesoffset>-1</mixedratesoffset>",
                "FCP7_UNREPRESENTABLE",
            ),
            ("<mixedratesoffset>0.5</mixedratesoffset>", "FCP7_INVALID"),
            (
                "<sourcetrack><mediatype>video</mediatype><trackindex>3</trackindex></sourcetrack>",
                "FCP7_UNREPRESENTABLE",
            ),
            (
                "<sourcetrack><mediatype>audio</mediatype><trackindex>2</trackindex></sourcetrack>",
                "FCP7_UNREPRESENTABLE",
            ),
            (
                "<sourcetrack><mediatype>video</mediatype><trackindex>two</trackindex></sourcetrack>",
                "FCP7_INVALID",
            ),
        ] {
            assert_eq!(
                versioned_xmeml_cut(version, reference, metadata, "", 48, 96)
                    .err()
                    .unwrap()
                    .code,
                code
            );
        }
    }
    let cut = xmeml_cut(reference, "", "", 48, 96).unwrap();
    let shifted = cut.cuts[1].0.source_range;
    let clock = nw_domain::projects::source_clock::RegisteredClock {
        version: 1,
        axis: nw_domain::projects::source_clock::Axis::AssetRelative,
        time_base: Rational::new(1, 48).unwrap(),
        asset_origin: Rational::new(5, 1).unwrap(),
        stream_start: Rational::new(5, 1).unwrap(),
        stream_end: Some(Rational::new(8, 1).unwrap()),
    };
    let actual = clock.relative_window(shifted).unwrap();
    assert_eq!((actual.start, actual.end), (shifted.start, shifted.end));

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
    reduced_ntsc_round_trip(&mut fixture, 0, None);
    let origin = Rational::new(5, 1).unwrap();
    reduced_ntsc_round_trip(
        &mut fixture,
        1,
        Some(RegisteredClock {
            version: 1,
            axis: Axis::OriginalPts,
            time_base: Rational::new(1, 35_000).unwrap(),
            asset_origin: origin,
            stream_start: origin,
            stream_end: Some(Rational::new(6, 1).unwrap()),
        }),
    );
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
        let duration = &items[0]["source_range"]["duration"];
        assert_eq!(duration["value"].as_i64(), Some(1));
        let emitted_rate = duration["rate"].as_f64().unwrap();
        let expected_rate = 30_000.0 / 1_001.0;
        assert!((emitted_rate - expected_rate).abs() <= expected_rate * f64::EPSILON);
        if range == frames(0, 70) {
            assert_eq!(items.len(), 2);
            assert_eq!(items[1]["OTIO_SCHEMA"], "Gap.1");
            let gap = &items[1]["source_range"];
            assert_eq!(gap["start_time"]["value"].as_i64(), Some(0));
            assert_eq!(gap["duration"]["value"].as_i64(), Some(69));
            let gap_rate = gap["duration"]["rate"].as_f64().unwrap();
            assert!((gap_rate - expected_rate).abs() <= expected_rate * f64::EPSILON);
        } else {
            assert_eq!(items.len(), 1);
        }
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
