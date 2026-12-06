//! Exercise finite timeline and linked-audio interchange round trips.
use super::{Cli, ProjectRef, Request, Value, edit, json};
#[path = "interchange/selected_picture.rs"]
mod selected_picture;

pub(super) async fn otio_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    film: &str,
    picture: &str,
    directory: &std::path::Path,
    wave_asset: &str,
) {
    let target = edit(cli, scope, project, "10", "otio-target", "sequences.create", json!({
        "name":"Imported OTIO", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"},{"kind":"audio","name":"A1"}]
    })).await;
    let sequence = target["created"]["sequence_id"].as_str().unwrap();
    let video = target["created"]["tracks"][0]["id"].as_str().unwrap();
    let audio = target["created"]["tracks"][1]["id"].as_str().unwrap();
    let file = directory.join("timeline.otio");
    let bindings = directory.join("otio-sources.json");
    let (exported, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "11",
            "--sequence",
            film,
            "--track",
            picture,
            "--end",
            "3/2",
            "--out",
            file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{exported}");
    let exported = &exported["result"];
    let text = exported["document"].as_str().unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), text.as_bytes());
    assert_eq!(
        exported["document_sha256"],
        nw_domain::projects::hash(text.as_bytes())
    );
    let document: Value = serde_json::from_str(text).unwrap();
    let items = &document["tracks"]["children"][0]["children"];
    assert_eq!(items[0]["OTIO_SCHEMA"], "Gap.1");
    assert_eq!(items[1]["OTIO_SCHEMA"], "Clip.2");
    assert_eq!(items[2]["OTIO_SCHEMA"], "Gap.1");
    assert_eq!(items[1]["source_range"]["start_time"]["value"], 24);
    let import = |revision: &'static str, key: &'static str| {
        [
            "timeline",
            "import-otio",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "2",
            "--file",
            file.to_str().unwrap(),
            "--sources",
            bindings.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let mut invalid = exported["sources"].clone();
    invalid[0]["content_sha256"] = json!("0".repeat(64));
    std::fs::write(&bindings, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let (refused, status) = cli.human(&import("11", "otio-wrong-media")).await;
    assert_ne!(status, 0);
    assert_eq!(refused["error"]["code"], "SOURCE_CHANGED");
    std::fs::write(&bindings, serde_json::to_vec(&exported["sources"]).unwrap()).unwrap();
    let (imported, status) = cli.human(&import("11", "otio-import")).await;
    assert_eq!(status, 0, "{imported}");
    assert_eq!(
        imported["result"]["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        imported["result"]["created"]["document_sha256"],
        exported["document_sha256"]
    );
    let (refused, status) = cli.human(&import("12", "otio-overlap")).await;
    assert_ne!(status, 0);
    assert_eq!(refused["error"]["code"], "CLIP_COLLISION");
    edit(
        cli,
        scope,
        project,
        "12",
        "otio-undo",
        "history.undo",
        json!({}),
    )
    .await;
    for revision in ["13", "14"] {
        if revision == "14" {
            edit(
                cli,
                scope,
                project,
                "13",
                "otio-redo",
                "history.redo",
                json!({}),
            )
            .await;
        }
        let (view, status) = cli
            .human(&[
                "timeline",
                "export-otio",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence,
                "--track",
                video,
                "--start",
                "2",
                "--end",
                "7/2",
            ])
            .await;
        assert_eq!(status, 0, "{view}");
        let view: Value =
            serde_json::from_str(view["result"]["document"].as_str().unwrap()).unwrap();
        let children = &view["tracks"]["children"][0]["children"];
        if revision == "13" {
            assert_eq!(children.as_array().unwrap().len(), 1);
            assert_eq!(children[0]["OTIO_SCHEMA"], "Gap.1");
        } else {
            assert_eq!(children, items);
        }
    }

    edit(
        cli,
        scope,
        project,
        "14",
        "otio-audio-source",
        "clips.place",
        json!({
            "sequence_id":sequence,"track_id":audio,
            "source":{"kind":"registered","asset_id":wave_asset,"stream_index":0},
            "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"48000"}},
            "sequence_start":{"num":"1","den":"48000"},"collision":"reject"
        }),
    )
    .await;
    let (exported_audio, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "15",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--end",
            "1/24",
        ])
        .await;
    assert_eq!(status, 0, "{exported_audio}");
    let exported_audio = &exported_audio["result"];
    let audio_text = exported_audio["document"].as_str().unwrap();
    let audio_document: Value = serde_json::from_str(audio_text).unwrap();
    let audio_track = &audio_document["tracks"]["children"][0];
    assert_eq!(audio_track["kind"], "Audio");
    assert_eq!(
        audio_track["children"][1]["source_range"]["duration"]["rate"],
        48000.0
    );
    assert_eq!(
        audio_track["children"][1]["source_range"]["duration"]["value"],
        1
    );
    let imported_audio = edit(
        cli,
        scope,
        project,
        "15",
        "otio-audio-import",
        "interchange.otio.import",
        json!({
            "sequence_id":sequence,"track_id":audio,"start":{"num":"1","den":"24"},
            "document":audio_text,"sources":exported_audio["sources"]
        }),
    )
    .await;
    assert_eq!(
        imported_audio["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (audio_round_trip, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "16",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "1/24",
            "--end",
            "1/12",
        ])
        .await;
    assert_eq!(status, 0, "{audio_round_trip}");
    let audio_round_trip: Value =
        serde_json::from_str(audio_round_trip["result"]["document"].as_str().unwrap()).unwrap();
    assert_eq!(&audio_round_trip["tracks"]["children"][0], audio_track);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        let evidence_dir = std::path::PathBuf::from(evidence_dir);
        std::fs::write(
            evidence_dir.join("picture-round-trip.otio"),
            text.as_bytes(),
        )
        .unwrap();
        std::fs::write(
            evidence_dir.join("audio-round-trip.otio"),
            audio_text.as_bytes(),
        )
        .unwrap();
    }
    let fcp7 = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n",
        "<xmeml version=\"5\"><sequence><name>Selected cuts</name><duration>36</duration>",
        "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>",
        "<media><video><track><clipitem id=\"cut1\">",
        "<name>Picture &#38; sound</name><start>12</start><end>24</end><in>24</in><out>36</out>",
        "<file id=\"file1\"><pathurl>file://localhost/example.mov</pathurl></file>",
        "</clipitem></track></video></media></sequence></xmeml>"
    );
    let mut sources = exported["sources"].clone();
    sources[0]["target_url"] = json!("file://localhost/example.mov");
    let import_request = |key: &str, document: String| {
        let mut request = Request::query(
            "interchange.fcp7.import",
            json!({
                "sequence_id":sequence,"track_id":video,"start":{"num":"4","den":"1"},
                "document":document,"sources":sources
            }),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: Some("16".into()),
        });
        request.replay_scope = Some(scope.into());
        request.idempotency_key = Some(key.into());
        request
    };
    let external = import_request(
        "fcp7-external-doctype",
        fcp7.replace(
            "<!DOCTYPE xmeml>",
            "<!DOCTYPE xmeml SYSTEM \"https://invalid.example/xmeml.dtd\">",
        ),
    );
    let rejected = cli.raw(&external).await;
    assert_eq!(rejected["error"]["code"], "FCP7_INVALID");
    let out_of_bounds = import_request(
        "fcp7-out-of-bounds",
        fcp7.replace("<in>24</in><out>36</out>", "<in>48</in><out>60</out>"),
    );
    let rejected = cli.raw(&out_of_bounds).await;
    assert_eq!(rejected["error"]["code"], "VALIDATION_ERROR");
    assert_eq!(
        rejected["error"]["message"],
        "Requested asset-relative source span exceeds established probe-declared bounds"
    );
    let imported = edit(
        cli,
        scope,
        project,
        "16",
        "fcp7-picture-import",
        "interchange.fcp7.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"4","den":"1"},
            "document":fcp7,"sources":sources}),
    )
    .await;
    assert_eq!(
        imported["created"]["document_sha256"],
        nw_domain::projects::hash(fcp7.as_bytes())
    );
    let (read_back, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "17",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "4",
            "--end",
            "11/2",
        ])
        .await;
    assert_eq!(status, 0, "{read_back}");
    let read_back: Value =
        serde_json::from_str(read_back["result"]["document"].as_str().unwrap()).unwrap();
    assert_eq!(&read_back["tracks"]["children"][0]["children"], items);
    let (xml, status) = cli
        .human(&[
            "timeline",
            "export-fcp7",
            "--project",
            project,
            "--revision",
            "17",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "4",
            "--end",
            "11/2",
        ])
        .await;
    assert_eq!(status, 0, "{xml}");
    let xml = &xml["result"];
    let body = xml["document"].as_str().unwrap();
    assert!(body.contains("<start>12</start><end>24</end><in>24</in><out>36</out>"));
    assert_eq!(
        xml["document_sha256"],
        nw_domain::projects::hash(body.as_bytes())
    );
    let replay = edit(
        cli,
        scope,
        project,
        "17",
        "fcp7-reimport",
        "interchange.fcp7.import",
        json!({
            "sequence_id":sequence,"track_id":video,"start":{"num":"6","den":"1"},
            "document":body,"sources":xml["sources"]
        }),
    )
    .await;
    assert_eq!(replay["created"]["document_sha256"], xml["document_sha256"]);
    let (round_trip, status) = cli
        .human(&[
            "timeline",
            "export-fcp7",
            "--project",
            project,
            "--revision",
            "18",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "6",
            "--end",
            "15/2",
        ])
        .await;
    assert_eq!(status, 0, "{round_trip}");
    assert_eq!(round_trip["result"]["document"], xml["document"]);
    assert_eq!(round_trip["result"]["sources"], xml["sources"]);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(evidence_dir).join("fcp7-round-trip.xml"),
            body,
        )
        .unwrap();
    }
    fcpxml_round_trip(cli, scope, project, sequence, video, exported, directory).await;
    linked_audio_round_trip(cli, scope, project, sequence, audio, audio_track, directory).await;
    selected_picture::verify(cli, scope, &exported["sources"][0], wave_asset).await;
}

async fn fcpxml_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    video: &str,
    otio: &Value,
    directory: &std::path::Path,
) {
    let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.10">
  <resources>
    <format id="r1" frameDuration="1/24s" width="64" height="48"/>
    <asset id="r2" name="Scene" start="1000s" duration="2s" hasVideo="1" format="r1">
      <media-rep kind="original-media" src="file:///Source%20media/Scene.mov?a=1&amp;b=2"/>
    </asset>
  </resources>
  <library><event><project name="External cut">
    <sequence format="r1" tcStart="3600s" duration="3/2s"><spine>
      <gap offset="3600s" start="0s" duration="1/2s"/>
      <asset-clip ref="r2" offset="7201/2s" start="1001s" duration="1/2s"/>
      <gap offset="3601s" start="0s" duration="1/2s"/>
    </spine></sequence>
  </project></event></library>
</fcpxml>"#;
    let mut sources = otio["sources"].clone();
    sources[0]["target_url"] = json!("file:///Source%20media/Scene.mov?a=1&b=2");
    let mut unbound = Request::query(
        "interchange.fcpxml.import",
        json!({
            "sequence_id":sequence,"track_id":video,"start":{"num":"8","den":"1"},
            "document":document,"sources":[]
        }),
    );
    unbound.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("18".into()),
    });
    unbound.replay_scope = Some(scope.into());
    unbound.idempotency_key = Some("fcpxml-unbound".into());
    assert_eq!(cli.raw(&unbound).await["error"]["code"], "FCPXML_INVALID");
    let imported = edit(
        cli,
        scope,
        project,
        "18",
        "fcpxml-picture-import",
        "interchange.fcpxml.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"8","den":"1"},
            "document":document,"sources":sources}),
    )
    .await;
    assert_eq!(
        imported["created"]["document_sha256"],
        nw_domain::projects::hash(document.as_bytes())
    );
    let path = directory.join("numera-round-trip.fcpxml");
    let (result, status) = cli
        .human(&[
            "timeline",
            "export-fcpxml",
            "--project",
            project,
            "--revision",
            "19",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "8",
            "--end",
            "19/2",
            "--out",
            path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{result}");
    let result = &result["result"];
    let exported = result["document"].as_str().unwrap();
    assert!(exported.contains(r#"offset="0s" start="0s" duration="1/2s""#));
    assert!(exported.contains(r#"offset="1/2s" start="1s" duration="1/2s" srcEnable="video""#));
    assert!(exported.contains(r#"offset="1s" start="0s" duration="1/2s""#));
    assert_eq!(std::fs::read(&path).unwrap(), exported.as_bytes());
    assert_eq!(
        result["document_sha256"],
        nw_domain::projects::hash(exported.as_bytes())
    );
    let rebound = edit(
        cli,
        scope,
        project,
        "19",
        "fcpxml-reimport",
        "interchange.fcpxml.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"10","den":"1"},
            "document":exported,"sources":result["sources"]}),
    )
    .await;
    assert_eq!(
        rebound["created"]["document_sha256"],
        result["document_sha256"]
    );
    let (round_trip, status) = cli
        .human(&[
            "timeline",
            "export-fcpxml",
            "--project",
            project,
            "--revision",
            "20",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "10",
            "--end",
            "23/2",
        ])
        .await;
    assert_eq!(status, 0, "{round_trip}");
    assert_eq!(round_trip["result"]["document"], result["document"]);
    assert_eq!(round_trip["result"]["sources"], result["sources"]);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(evidence_dir).join("fcpxml-round-trip.fcpxml"),
            exported,
        )
        .unwrap();
    }
}

async fn linked_audio_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    audio: &str,
    original: &Value,
    directory: &std::path::Path,
) {
    for (format, base, revision, destination, end) in [
        ("aaf", "20", "21", "1", "25/24"),
        ("omf", "21", "22", "2", "49/24"),
    ] {
        let path = directory.join(format!("numera-round-trip.{format}"));
        let bindings = directory.join(format!("numera-round-trip-{format}.json"));
        let (out, status) = cli
            .human(&[
                "timeline",
                &format!("export-{format}"),
                "--project",
                project,
                "--revision",
                base,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--end",
                "1/24",
                "--out",
                path.to_str().unwrap(),
            ])
            .await;
        assert_eq!(status, 0, "{out}");
        let out = &out["result"];
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(out["document_sha256"], nw_domain::projects::hash(&raw));
        // Join the CLI's physical file and reimport with the Projects save adapter's bytes.
        let captured = nw_domain::commands::Request::query(
            &format!("interchange.{format}.export"),
            json!({"sequence_id":sequence,"track_id":audio,"revision":base,
            "range":nw_domain::time::TimeRange {
                start:nw_domain::time::Rational::ZERO,
                end:nw_domain::time::Rational::new(1,24).unwrap(),
            }}),
        );
        let document = nw_domain::download::inline_document_for_request(&captured, out)
            .unwrap()
            .unwrap();
        assert_eq!(document.filename, format!("timeline.{format}"));
        assert_eq!(document.bytes, raw);
        assert_eq!(out["document_sha256"], document.sha256);
        assert!(if format == "aaf" {
            raw.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1])
        } else {
            let label = &raw[raw.len() - 24..];
            label.starts_with(&[0xa4, b'C', b'M', 0xa5, b'H', b'd', b'r', 0xd7])
                && label[12..16] == [0, 2, 0, 0]
        });
        std::fs::write(&bindings, serde_json::to_vec(&out["sources"]).unwrap()).unwrap();
        let (imported, status) = cli
            .human(&[
                "timeline",
                &format!("import-{format}"),
                "--project",
                project,
                "--expected-revision",
                base,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--start",
                destination,
                "--file",
                path.to_str().unwrap(),
                "--sources",
                bindings.to_str().unwrap(),
                "--replay-scope",
                scope,
                "--idempotency-key",
                &format!("linked-{format}-import"),
            ])
            .await;
        assert_eq!(status, 0, "{imported}");
        assert_eq!(
            imported["result"]["created"]["document_sha256"],
            out["document_sha256"]
        );
        let (read_back, status) = cli
            .human(&[
                "timeline",
                "export-otio",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--start",
                destination,
                "--end",
                end,
            ])
            .await;
        assert_eq!(status, 0, "{read_back}");
        let document: Value =
            serde_json::from_str(read_back["result"]["document"].as_str().unwrap()).unwrap();
        assert_eq!(&document["tracks"]["children"][0], original);
        if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
            std::fs::write(
                std::path::PathBuf::from(evidence_dir)
                    .join(format!("{format}-round-trip.{format}")),
                &raw,
            )
            .unwrap();
        }
    }
    independent_omf_import(cli, scope, project, sequence, audio, directory).await;
}

async fn independent_omf_import(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    audio: &str,
    directory: &std::path::Path,
) {
    // This fixture uses Bento 2.0 property contexts and nonidentity reference keys.
    let fixture = include_bytes!("../../fixtures/linked-audio.omf");
    let fixture_path = directory.join("independent-linked-audio.omf");
    let bindings_path = directory.join("independent-omf-sources.json");
    let bindings = std::fs::read(directory.join("numera-round-trip-omf.json")).unwrap();
    let mut bindings: Value = serde_json::from_slice(&bindings).unwrap();
    bindings[0]["target_url"] = json!("linked-audio.wav");
    std::fs::write(&fixture_path, fixture).unwrap();
    std::fs::write(&bindings_path, serde_json::to_vec(&bindings).unwrap()).unwrap();
    let (imported, status) = cli
        .human(&[
            "timeline",
            "import-omf",
            "--project",
            project,
            "--expected-revision",
            "22",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "3",
            "--file",
            fixture_path.to_str().unwrap(),
            "--sources",
            bindings_path.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "external-linked-omf",
        ])
        .await;
    assert_eq!(status, 0, "{imported}");
    assert_eq!(
        imported["result"]["created"]["document_sha256"],
        nw_domain::projects::hash(fixture)
    );
    let (reviewed, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "23",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "3",
            "--end",
            "4",
        ])
        .await;
    assert_eq!(status, 0, "{reviewed}");
    let document: Value =
        serde_json::from_str(reviewed["result"]["document"].as_str().unwrap()).unwrap();
    let children = document["tracks"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let expected = [
        ("Gap.1", 0, 3),
        ("Clip.2", 6, 1),
        ("Gap.1", 0, 2),
        ("Clip.2", 12, 4),
        ("Gap.1", 0, 47_990),
    ];
    assert_eq!(children.len(), expected.len());
    for (child, (schema, start, duration)) in children.iter().zip(expected) {
        assert_eq!(child["OTIO_SCHEMA"], schema);
        let range = &child["source_range"];
        assert_eq!(range["start_time"]["value"], start);
        assert_eq!(range["duration"]["value"], duration);
        assert_eq!(range["duration"]["rate"], 48000.0);
    }
}
