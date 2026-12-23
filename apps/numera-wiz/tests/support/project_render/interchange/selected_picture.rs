//! Verify both XML exports at one frame of 30000/1001 fps without an audio tick.
use super::*;

pub(super) async fn verify(cli: &Cli, scope: &str, picture: &Value, wave_asset: &str) {
    let created = cli
        .mutation(
            scope,
            "ntsc-exchange-create",
            "projects.create",
            json!({"name":"One NTSC picture frame"}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(
        cli,
        scope,
        project,
        "0",
        "ntsc-exchange-sequence",
        "sequences.create",
        json!({"name":"Picture only exchange","settings":{"width":64,"height":48,
            "frame_rate":{"num":"30000","den":"1001"},"sample_rate":48000,"audio_layout":"mono"},
            "tracks":[{"kind":"video","name":"Picture"},{"kind":"audio","name":"Audio"}]}),
    )
    .await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let tracks = sequence["created"]["tracks"].as_array().unwrap();
    for (ordinal, asset, stream, denominator) in [
        (
            0,
            picture["asset_id"].clone(),
            picture["stream_index"].clone(),
            "30000",
        ),
        (1, json!(wave_asset), json!(0), "6000"),
    ] {
        edit(
            cli,
            scope,
            project,
            &(ordinal + 1).to_string(),
            &format!("ntsc-exchange-place-{ordinal}"),
            "clips.place",
            json!({
                "sequence_id":sequence_id,"track_id":tracks[ordinal]["id"],
                "source":{"kind":"registered","asset_id":asset,"stream_index":stream},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1001","den":denominator}},
                "source_clock":"asset_relative","sequence_start":{"num":"0","den":"1"},
                "collision":"reject"
            }),
        )
        .await;
    }

    for (format, witnesses) in [
        (
            "export-fcp7",
            [
                "<timebase>30</timebase><ntsc>TRUE</ntsc>",
                "<start>0</start><end>1</end><in>0</in><out>1</out>",
            ],
        ),
        (
            "export-fcpxml",
            [
                "frameDuration=\"1001/30000s\"",
                "offset=\"0s\" start=\"0s\" duration=\"1001/30000s\" srcEnable=\"video\"",
            ],
        ),
    ] {
        let export = |track, end| {
            [
                "timeline",
                format,
                "--project",
                project,
                "--revision",
                "3",
                "--sequence",
                sequence_id,
                "--track",
                track,
                "--end",
                end,
            ]
        };
        let video = tracks[0]["id"].as_str().unwrap();
        let (reply, exit) = cli.human(&export(video, "1001/30000")).await;
        assert_eq!(exit, 0, "{format}: {reply}");
        let output = &reply["result"];
        assert_eq!(output["track_id"], video);
        assert_eq!(output["range"]["end"], json!({"num":"1001","den":"30000"}));
        let xml = output["document"].as_str().unwrap();
        for witness in witnesses {
            assert!(xml.contains(witness), "{format} missing {witness}: {xml}");
        }
        assert_eq!(
            output["document_sha256"],
            nw_domain::projects::hash(xml.as_bytes())
        );
        assert_eq!(output["sources"][0]["asset_id"], picture["asset_id"]);
        assert_eq!(
            output["sources"][0]["stream_index"],
            picture["stream_index"]
        );
        assert_eq!(
            output["sources"][0]["content_sha256"],
            picture["content_sha256"]
        );

        let audio = tracks[1]["id"].as_str().unwrap();
        let (reply, exit) = cli.human(&export(audio, "1001/30000")).await;
        assert_ne!(exit, 0, "{format}: {reply}");
        assert_eq!(reply["error"]["code"], "OFF_GRID");
        let (reply, exit) = cli.human(&export(audio, "1001/6000")).await;
        assert_eq!(exit, 0, "{format}: {reply}");
        assert_eq!(reply["result"]["track_id"], audio);
        assert_eq!(reply["result"]["sources"][0]["asset_id"], wave_asset);
    }
}
