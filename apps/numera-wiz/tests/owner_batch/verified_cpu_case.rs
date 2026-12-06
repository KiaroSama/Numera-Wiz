//! Exercise the reviewed CPU mirror through the existing CLI export journey.
use super::*;

async fn create_source(components: &Path, output: &Path, clock: &str) {
    let args = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=192x128:rate=25:duration=0.24",
        "-vf",
        clock,
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-crf",
        "13",
        "-bf",
        "0",
        "-threads:v",
        "2",
        "-filter_threads",
        "1",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        output.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &args,
        Duration::from_secs(15),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
}

async fn assert_owned_plan_projection(components: &Path, source: &Path, input: &Value) {
    use nw_domain::{avc_export::EncodeInput, time::Rational};

    let creator = "verified-cpu-review-fixture";
    let engine = nw_engine::Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let asset = engine
        .register(source.to_owned(), creator.into(), CancellationToken::new())
        .await
        .unwrap();
    let duration = Some(Rational::new(6, 25).unwrap());
    assert_eq!(asset.probe.container_duration, duration);
    let input: EncodeInput = serde_json::from_value(input.clone()).unwrap();
    let output = Path::new(&input.output);
    let now = nw_platform::epoch_seconds();
    let verified = engine
        .avc_plan_at(asset.clone(), output, input.settings.clone(), creator, now)
        .unwrap();
    assert_eq!(verified.source.probe.container_duration, duration);
    assert_eq!(nw_engine::plan_digest(&verified).unwrap(), verified.hash);

    let mut altered = verified;
    altered.source.probe.container_duration = None;
    assert_eq!(
        engine.validate_plan(&altered).unwrap_err().code,
        "INVALID_PLAN"
    );

    let mut legacy = input.settings;
    legacy.compute = None;
    legacy.crf = Some(18);
    let legacy = engine
        .avc_plan_at(asset, output, legacy, creator, now)
        .unwrap();
    assert_eq!(legacy.source.probe.container_duration, None);
    assert_eq!(nw_engine::plan_digest(&legacy).unwrap(), legacy.hash);
}

pub(super) async fn verify(cli: &Cli, scope: &str, components: &Path, directory: &Path) {
    let clock =
        "setsar=1/1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709";
    let source = directory.join("verified-cpu-source.mkv");
    create_source(components, &source, clock).await;
    let registered = accepted(
        cli,
        scope,
        "register-verified-cpu-source",
        "assets.register",
        json!({"path":source}),
    )
    .await;
    let output = directory.join("verified-cpu-output.mkv");
    let input = json!({"asset_id":registered["id"],"output":output,"settings":{
        "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
        "picture":{"flip_horizontal":true},
        "compute":{"mode":"cpu_verified","objective":"h264_sdr_mirror_v1"}
    }});
    let response = cli.query("media.encode", input.clone()).await;
    assert!(
        response["verification_scope"]
            .as_str()
            .unwrap()
            .contains("per plane")
    );
    assert_eq!(
        response["avc_export"]["compute"],
        input["settings"]["compute"]
    );
    assert_eq!(response["source"]["id"], registered["id"]);
    assert!(response["source"].get("probe").is_none());
    assert_owned_plan_projection(components, &source, &input).await;
    let document = directory.join("verified-cpu-request.json");
    std::fs::write(&document, serde_json::to_vec(&input).unwrap()).unwrap();
    let (typed, code) = cli
        .human(&["media", "encode", "--file", document.to_str().unwrap()])
        .await;
    assert_eq!(code, 0, "{typed}");
    assert_eq!(typed["result"]["hash"], response["hash"]);
    assert_eq!(typed["result"]["source"]["id"], response["source"]["id"]);
    assert_eq!(
        typed["result"]["verification_scope"],
        response["verification_scope"]
    );

    assert!(!output.exists());

    let mut manual_crf = input.clone();
    manual_crf["settings"]["crf"] = json!(18);
    let denied = cli
        .raw(&nw_domain::commands::Request::query(
            "media.encode",
            manual_crf,
        ))
        .await;
    assert_eq!(denied["error"]["code"], "VALIDATION_ERROR", "{denied}");
    let job = accepted(
        cli,
        scope,
        "submit-verified-cpu",
        "jobs.submit",
        json!({"plan_id":response["id"],"plan_hash":response["hash"]}),
    )
    .await;
    let completed = cli.completed(job["job_id"].as_str().unwrap()).await;
    assert_eq!(completed["state"], "succeeded", "{completed}");
    assert_eq!(completed["plan"]["hash"], response["hash"]);
    assert!(
        completed["verification"]
            .as_str()
            .unwrap()
            .contains("Verified six horizontally mirrored")
    );
    let rendered = fixture::probe(components, &output).await;
    assert_eq!(rendered["streams"].as_array().unwrap().len(), 1);
    assert_eq!(rendered["streams"][0]["width"], 192);
    assert_eq!(rendered["streams"][0]["height"], 128);
    for property in ["color_space", "color_transfer", "color_primaries"] {
        assert_eq!(rendered["streams"][0][property], "bt709");
    }
    let pts = super::avc_case::video_milliseconds(
        &rendered["streams"][0],
        &packets(components, &output).await[&0],
    );
    assert_eq!(pts, [0, 40, 80, 120, 160, 200]);

    let short = directory.join("verified-cpu-clock-gap.mkv");
    create_source(
        components,
        &short,
        &format!("{clock},select=not(eq(n\\,2))"),
    )
    .await;
    let registered = accepted(
        cli,
        scope,
        "register-verified-cpu-clock-gap",
        "assets.register",
        json!({"path":short}),
    )
    .await;
    let mut gap = input;
    let missing = directory.join("verified-cpu-must-not-publish.mkv");
    gap["asset_id"] = registered["id"].clone();
    gap["output"] = json!(missing);
    let response = cli.query("media.encode", gap).await;
    let job = accepted(
        cli,
        scope,
        "submit-verified-cpu-clock-gap",
        "jobs.submit",
        json!({"plan_id":response["id"],"plan_hash":response["hash"]}),
    )
    .await;
    let stopped = cli.completed(job["job_id"].as_str().unwrap()).await;
    assert_eq!(stopped["state"], "failed", "{stopped}");
    assert_eq!(stopped["error"]["code"], "VERIFICATION_FAILED", "{stopped}");
    assert!(stopped["artifact"].is_null());
    assert!(!missing.exists());
}
