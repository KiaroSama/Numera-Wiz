//! Compare standalone cue bytes and packet clocks through the real owner surfaces.
use super::{http_case::HttpEvidence, intake_case::PreparedIntake, *};

pub(super) const PERSIAN_CUES: &str = concat!(
    "1\n00:00:00,125 --> 00:00:00,375\nنمای نخست\nخط دوم\n\n",
    "2\n00:00:00,625 --> 00:00:00,950\nنمای بعدی\n\n",
);

pub(super) async fn verify(
    media: &fixture::Media,
    intake: &PreparedIntake,
    http_case: &HttpEvidence,
    source: &Path,
) -> Value {
    let PreparedIntake {
        cli,
        stdio,
        sdk_scope,
        ..
    } = intake;
    let HttpEvidence {
        http, http_scope, ..
    } = http_case;
    let asset = call!(
        stdio,
        "assets.register",
        json!({"path":source}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"register-subrip-extraction"})
    );
    let registered = asset["probe"]["streams"].as_array().unwrap();
    assert_eq!(registered[5]["index"], 5);
    assert_eq!(registered[5]["codec"], "subrip");
    assert_eq!(registered[5]["tags"]["language"], "fas");
    assert_eq!(registered[6]["tags"]["language"], "eng");
    let id = asset["id"].as_str().unwrap();
    let output = media.directory.path().join("زیرنویس-فارسی.srt");
    let params = json!({"asset_id":id,"stream_index":5,"output":output});
    let review = call!(stdio, "streams.extract", params.clone(), json!({}));
    let http_review = call!(http, "streams.extract", params.clone(), json!({}));
    let (typed, status) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "streams",
            "extract",
            "--asset",
            id,
            "--stream",
            "5",
            "--out",
            output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{typed}");
    assert!(typed["receipt_id"].is_null());
    assert_eq!(typed["result"]["hash"], review["hash"]);
    assert_eq!(http_review["hash"], review["hash"]);
    assert_eq!(typed["result"]["resolution"], review["resolution"]);
    assert_eq!(http_review["resolution"], review["resolution"]);
    assert_eq!(review["resolution"]["outcomes"][5]["source_index"], 5);
    assert_eq!(review["resolution"]["outcomes"][5]["output_index"], 0);
    assert_eq!(review["resolution"]["streams"].as_array().unwrap().len(), 1);
    assert_eq!(review["resolution"]["streams"][0]["tags"], json!({}));
    assert_eq!(
        review["resolution"]["streams"][0]["dispositions"],
        json!([])
    );
    assert!(
        review["resolution"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| {
                warning
                    .as_str()
                    .is_some_and(|text| text.contains("omits container tags"))
            })
    );
    assert!(!output.exists());

    for wrong_index in [0, 1] {
        let mut wrong = params.clone();
        wrong["stream_index"] = json!(wrong_index);
        let refused = sdk!(http, "streams.extract", wrong, json!({}));
        assert_eq!(
            refused["error"]["code"], "INCOMPATIBLE_PRESERVATION",
            "{refused}"
        );
        assert!(!output.exists());
    }

    let job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":http_review["id"],"plan_hash":http_review["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"extract-standalone-subrip"})
    );
    succeeded(cli, &job).await;

    let saved = std::fs::read(&output).unwrap();
    assert_eq!(saved, PERSIAN_CUES.as_bytes());
    let observed = fixture::probe(&media.bin, &output).await;
    let streams = observed["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["codec_name"], "subrip");
    assert_eq!(streams[0]["time_base"], "1/1000");
    let mut selected = packets(&media.bin, source).await.remove(&5).unwrap();
    for packet in &mut selected {
        packet["stream_index"] = json!(0);
    }
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0]["pts"], 125);
    assert_eq!(selected[0]["duration"], 250);
    assert_eq!(selected[1]["pts"], 625);
    assert_eq!(selected[1]["duration"], 325);
    assert_eq!(packets(&media.bin, &output).await[&0], selected);
    assert_eq!(
        nw_domain::projects::hash(&std::fs::read(source).unwrap()),
        asset["identity"]["sha256"].as_str().unwrap()
    );
    let collision = sdk!(http, "streams.extract", params, json!({}));
    assert_eq!(
        collision["error"]["code"], "OUTPUT_COLLISION",
        "{collision}"
    );
    assert_eq!(std::fs::read(&output).unwrap(), saved);

    json!({
        "job_id":job["job_id"], "original_stream_index":5, "output_stream_index":0,
        "cue_intervals_ms":[[125,375],[625,950]],
        "sha256":nw_domain::projects::hash(&saved),
        "independent_packet_equality":true,
        "exact_utf8_cue_bytes":true,
        "matching_cli_stdio_http_review":true,
        "incompatible_streams_refused":true,
        "no_replace":true
    })
}
