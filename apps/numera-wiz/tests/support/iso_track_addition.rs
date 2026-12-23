//! Exercise original-family MP4 track addition with the bundled CPU components.

use crate::{Cli, Peer, accepted, cover_add::mp4::original, fixture, packets, succeeded};
use nw_domain::commands::Request;
use rmcp::{
    ServiceExt,
    model::CallToolRequestParams,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

async fn generate(components: &Path, destination: &Path, args: &[&str]) {
    let args = ["-hide_banner", "-nostdin", "-v", "error"]
        .into_iter()
        .chain(args.iter().copied())
        .chain([destination.to_str().unwrap()])
        .map(str::to_owned)
        .collect::<Vec<_>>();
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
}

pub(super) async fn verify(parent: &Path, subtitle: &Path) {
    let components = std::path::PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS")
            .expect("Hosted MP4 track addition needs the authenticated AAC-capable component"),
    );
    let root = parent.join("iso-track-addition");
    std::fs::create_dir(&root).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let picture = root.join("append-original-picture.mp4");
    let audio = root.join("append-original-sound.m4a");
    generate(
        &cli.components,
        &picture,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=96x64:rate=8:duration=1",
            "-an",
            "-c:v",
            "mpeg4",
            "-q:v",
            "4",
            "-threads:v",
            "1",
            "-metadata",
            "title=Original picture",
            "-metadata:s:v:0",
            "language=und",
            "-disposition:v:0",
            "default",
        ],
    )
    .await;
    generate(
        &cli.components,
        &audio,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=700:sample_rate=48000:duration=1",
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-threads:a",
            "1",
            "-use_editlist",
            "0",
            "-metadata:s:a:0",
            "language=eng",
            "-disposition:a:0",
            "default",
            "-f",
            "mp4",
        ],
    )
    .await;
    let primary = accepted(
        &cli,
        scope,
        "f05-mp4-picture",
        "assets.register",
        json!({"path":picture}),
    )
    .await;
    let external = accepted(
        &cli,
        scope,
        "f05-aac-source",
        "assets.register",
        json!({"path":audio}),
    )
    .await;
    let captions = accepted(
        &cli,
        scope,
        "f05-srt-source",
        "assets.register",
        json!({"path":subtitle}),
    )
    .await;
    let refused_path = root.join("append-refused-srt.mp4");
    let (refused, _) = cli
        .raw_with_exit(&Request::query(
            "streams.add",
            json!({"target":primary["id"],"output":refused_path,"conversion":"forbid",
               "additions":[{"asset_id":captions["id"],"selector":{"kind":"all"}}]}),
        ))
        .await;
    assert_eq!(
        refused["error"]["code"], "INCOMPATIBLE_PRESERVATION",
        "{refused}"
    );
    assert!(!refused_path.exists());

    let output = root.join("append-verified-copy.mp4");
    let request = json!({"target":primary["id"],"output":output,"conversion":"forbid",
    "additions":[{"asset_id":external["id"],"selector":{"kind":"explicit","tracks":[
        {"stream_index":0,"language":"fas","title":"گفتار فارسی","disposition":["default"]}
    ]}}]});
    let review = cli.query("streams.add", request).await;
    assert_eq!(
        review["added_tracks"][0]["first_output_index"], 1,
        "{review}"
    );
    assert!(!output.exists());
    let job = accepted(
        &cli,
        scope,
        "f05-append-aac",
        "jobs.submit",
        json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
    )
    .await;
    succeeded(&cli, &job).await;
    let observed = fixture::probe(&cli.components, &output).await;
    let streams = observed["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0]["codec_name"], "mpeg4");
    assert_eq!(streams[1]["codec_name"], "aac");
    assert_eq!(streams[1]["tags"]["language"], "fas");
    assert_eq!(streams[1]["disposition"]["default"], 1);
    let tags = &streams[1]["tags"];
    assert_eq!(
        tags["title"].as_str().or_else(|| tags["name"].as_str()),
        Some("گفتار فارسی")
    );

    assert_packets(&cli, &output, &picture, &audio).await;
    verify_avc(&cli, scope, &root, &audio, subtitle).await;
}

fn normalize_skip_samples_duration(packets: &mut [Value]) {
    let mut prior_duration: Option<i64> = None;
    for packet in packets {
        let dur = packet["duration"].as_i64();
        let discard = packet["side_data_list"].as_array().and_then(|entries| {
            let mut found = None;
            for item in entries {
                if item["side_data_type"].as_str() == Some("Skip Samples")
                    && item["skip_samples"].as_i64().unwrap_or(0) == 0
                    && let Some(pad) = item["discard_padding"].as_i64()
                    && pad > 0
                {
                    found = Some(pad);
                }
            }
            found
        });
        match (discard, dur, prior_duration) {
            (Some(pad), Some(d), Some(prev)) if d + pad == prev => {
                packet["duration"] = json!(prev);
            }
            (None, Some(d), _) if d > 0 => {
                prior_duration = Some(d);
            }
            _ => {}
        }
    }
}

async fn assert_packets(cli: &Cli, output: &Path, picture: &Path, audio: &Path) {
    let mut verified = packets(&cli.components, output).await;
    for (index, input) in [(0, picture), (1, audio)] {
        let mut original = packets(&cli.components, input).await.remove(&0).unwrap();
        assert!(!original.is_empty());
        for packet in &mut original {
            packet["stream_index"] = json!(index);
        }
        let mut actual = verified.remove(&index).unwrap();
        normalize_skip_samples_duration(&mut original);
        normalize_skip_samples_duration(&mut actual);
        assert_eq!(actual, original);
    }
}

const PROFILE: &str = "iso-aac-operator";

async fn serve_http(cli: &Cli, root: &Path) -> (Peer, tokio::process::Child) {
    let bind = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = bind.local_addr().unwrap().port();
    drop(bind);
    let token_file = root.join("auth/append-http-token");
    let mut server = cli
        .command()
        .args([
            "serve",
            "--port",
            &port.to_string(),
            "--access-profile",
            PROFILE,
            "--token-file",
        ])
        .arg(&token_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(root.join("append-http.stderr.log")).unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !token_file.exists() {
        assert!(
            server.try_wait().unwrap().is_none(),
            "ISO append HTTP owner exited"
        );
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "ISO append HTTP owner did not start"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let token =
        String::from_utf8(nw_platform::security::read_private(&token_file, 256).unwrap()).unwrap();
    let transport = StreamableHttpClientTransport::with_client(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(&token),
    );
    (().serve(transport).await.unwrap(), server)
}

async fn verify_avc(cli: &Cli, scope: &str, root: &Path, audio: &Path, subtitle: &Path) {
    accepted(
        cli,
        scope,
        "f05-avc-profile",
        "access.profiles.put",
        json!({
            "name":PROFILE,"expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":true,"allowed_command_ids":[
                "access.replay_scope.create","assets.register","streams.add","streams.replace",
                "jobs.submit","jobs.inspect"
            ],
            "object_grants":[],"read_roots":[root,subtitle.parent().unwrap()],"write_roots":[root]
        }),
    )
    .await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", PROFILE]);
    let stdio = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let (http, mut server) = serve_http(cli, root).await;
    let stdio_scope = call!(stdio, "access.replay_scope.create", json!({}), json!({}));
    let http_scope = call!(http, "access.replay_scope.create", json!({}), json!({}));
    let picture = root.join("آغاز-H264.mp4");
    let with_audio = root.join("h264-existing-audio.mp4");
    let m4v = root.join("h264-outside-profile.m4v");
    original(&cli.components, &picture, false, "30000").await;
    original(&cli.components, &with_audio, true, "1000").await;
    std::fs::copy(&picture, &m4v).unwrap();

    let mut registered = Vec::new();
    for (key, input) in [
        ("avc", picture.as_path()),
        ("donor", audio),
        ("existing", with_audio.as_path()),
        ("m4v", m4v.as_path()),
        ("srt", subtitle),
    ] {
        registered.push(call!(
            stdio,
            "assets.register",
            json!({"path":input}),
            json!({"replay_scope":stdio_scope["replay_scope"], "idempotency_key":key})
        ));
    }
    let [primary, donor, existing, m4v_source, captions] = registered.as_slice() else {
        panic!("The registered ISO fixtures are incomplete");
    };
    let output = root.join("verified-h264-aac.mp4");
    let params = json!({"target":primary["id"],"output":output,"conversion":"forbid",
    "additions":[{"asset_id":donor["id"],"selector":{"kind":"explicit","tracks":[{
        "stream_index":0,"language":"fas","title":"گفتار فارسی","disposition":["default"]
    }]}}]});
    let document = root.join("append-avc.json");
    std::fs::write(&document, serde_json::to_vec(&params).unwrap()).unwrap();
    let (typed, status) = cli
        .human(&[
            "--access-profile",
            PROFILE,
            "streams",
            "add",
            "--file",
            document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{typed}");
    assert!(typed["receipt_id"].is_null());
    let opened = call!(stdio, "streams.add", params.clone(), json!({}));
    let reviewed = call!(http, "streams.add", params.clone(), json!({}));
    assert_eq!(typed["result"]["hash"], reviewed["hash"]);
    assert_eq!(opened["hash"], reviewed["hash"]);
    assert_eq!(typed["result"]["added_tracks"], reviewed["added_tracks"]);
    assert_eq!(opened["added_tracks"], reviewed["added_tracks"]);
    assert_eq!(reviewed["added_tracks"][0]["first_output_index"], 1);
    assert!(!output.exists());
    let replacement = review_avc_replacement(cli, root, &stdio, &http, &params, &reviewed).await;

    let m4v_dest = root.join("refused-avc.m4v");
    for (key, value) in [
        ("target", existing["id"].clone()),
        ("target", m4v_source["id"].clone()),
        ("output", json!(m4v_dest)),
        ("output", json!(picture)),
        (
            "additions",
            json!([{"asset_id":captions["id"],"selector":{"kind":"all"}}]),
        ),
    ] {
        let mut rejected = params.clone();
        let alias = key == "output" && value == json!(picture);
        rejected[key] = value;
        let verdict = sdk!(http, "streams.add", rejected, json!({}));
        assert!(
            if alias {
                matches!(
                    verdict["error"]["code"].as_str(),
                    Some("SOURCE_OUTPUT_ALIAS" | "OUTPUT_COLLISION")
                )
            } else {
                verdict["error"]["code"] == "INCOMPATIBLE_PRESERVATION"
            },
            "{verdict}"
        );
        assert!(verdict["result"].is_null());
        assert!(!output.exists());
        assert!(!m4v_dest.exists());
    }

    let digest_before = nw_domain::projects::hash(&std::fs::read(&picture).unwrap());
    let job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":replacement["id"],"plan_hash":replacement["hash"]}),
        json!({"replay_scope":http_scope["replay_scope"],"idempotency_key":"f05-h264-aac-copy"})
    );
    succeeded(cli, &job).await;
    let original_probe = fixture::probe(&cli.components, &picture).await;
    let donor_probe = fixture::probe(&cli.components, audio).await;
    let observed = fixture::probe(&cli.components, &output).await;
    let streams = observed["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0], original_probe["streams"][0]);
    assert_eq!(streams[0]["time_base"], "1/30000");
    assert_eq!(streams[1]["codec_name"], "aac");
    assert_eq!(streams[1]["tags"]["language"], "fas");
    assert_eq!(streams[1]["disposition"]["default"], 1);
    let tags = &streams[1]["tags"];
    assert!(donor_probe["streams"][0]["tags"]["creation_time"].is_null());
    assert_eq!(
        tags["creation_time"],
        original_probe["format"]["tags"]["creation_time"]
    );
    assert_eq!(
        tags["title"].as_str().or_else(|| tags["name"].as_str()),
        Some("گفتار فارسی")
    );
    assert_eq!(observed["format"]["tags"], original_probe["format"]["tags"]);
    assert_eq!(
        nw_domain::projects::hash(&std::fs::read(&picture).unwrap()),
        digest_before
    );
    assert_packets(cli, &output, &picture, audio).await;
    let verdict = sdk!(http, "streams.add", params, json!({}));
    assert_eq!(verdict["error"]["code"], "OUTPUT_COLLISION", "{verdict}");

    http.cancel().await.unwrap();
    server.kill().await.unwrap();
    stdio.cancel().await.unwrap();
}

async fn review_avc_replacement(
    cli: &Cli,
    root: &Path,
    stdio: &Peer,
    http: &Peer,
    params: &Value,
    appended: &Value,
) -> Value {
    let mut preserving = params.clone();
    preserving["metadata"] = json!("preserve");
    let request = root.join("replace-avc.json");
    std::fs::write(&request, serde_json::to_vec(&preserving).unwrap()).unwrap();
    let (typed, status) = cli
        .human(&[
            "--access-profile",
            PROFILE,
            "streams",
            "replace",
            "--file",
            request.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{typed}");
    assert!(typed["receipt_id"].is_null());
    let opened = call!(stdio, "streams.replace", preserving.clone(), json!({}));
    let reviewed = call!(http, "streams.replace", preserving.clone(), json!({}));
    for replacement in [&typed["result"], &opened, &reviewed] {
        assert_eq!(replacement["hash"], appended["hash"]);
        assert_eq!(replacement["added_tracks"], appended["added_tracks"]);
    }

    let stripped = root.join("refused-strip-global-avc.mp4");
    preserving["metadata"] = json!("strip_global");
    preserving["output"] = json!(stripped);
    let rejected = sdk!(http, "streams.replace", preserving, json!({}));
    assert_eq!(rejected["error"]["code"], "INCOMPATIBLE_PRESERVATION");
    assert!(rejected["result"].is_null());
    assert!(!stripped.exists());
    reviewed
}
