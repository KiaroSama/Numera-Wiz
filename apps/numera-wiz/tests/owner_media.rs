//! Actual media, durable owner and official MCP transport integration, hosted CI only.
#[path = "../../../test-support/cleanup_parity.rs"]
mod cleanup_parity;
#[path = "../../../test-support/media.rs"]
mod fixture;
use nw_domain::{
    commands::Request,
    mux::{StreamKind, StreamTagPatch, TagPatch},
};
use rmcp::{
    ClientLifecycleMode, ClientServiceExt, ServiceExt,
    model::{CallToolRequestParams, ProtocolVersion},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[path = "support/owner.rs"]
mod owner;
use owner::Cli;
#[path = "owner_media/cleanup_evidence.rs"]
mod cleanup_evidence;
use cleanup_evidence::{CleanupEvidence, CleanupRoute};
#[path = "support/guarded_nvdec_transport.rs"]
mod guarded_nvdec_transport;
#[path = "support/registered_inventory.rs"]
mod registered_inventory;

const FFM_WIZ_CONFIG: &str = "input_path=source.mkv\noutput_path=converted.mkv\noutput_format=n\nvideo_codec=H265\nuse_gpu=y\ncrop=n\ncrop_top=0\ncrop_left=0\ncrop_right=0\ncrop_bottom=0\nvideo_bitrate_kbps=n\nvideo_bitrate_mode=quality_vbr\nresolution=n\nfps=n\nvideo_look=90cw,bright=-0.25,fadein=1.5\nvideo_quick=n\naudio_volume=n\nraw_ffmpeg_args=n\nraw_ffmpeg_valued_args=n\naudio_tracks=de\naudio_codec=aac\naudio_bitrate_kbps=n\naudio_sample_rate=n\nkeep_source_metadata=y\nsubtitle_tracks=none\nkeep_embedded_attachments=n\ndetect_duplicate_audio=y\nloudnorm=off\nloudnorm_target_i=-16\nnvenc_multipass=disabled\ncpu_two_pass=n\ncolor_range=source\nvideo_speed=n\nreverse_video=n\naudio_speed=n\nreverse_audio=n\nlogging_enabled=y\nlog_retention_days=0\nlog_level=debug\ngui_engine=classic\n";

fn contains_manifest_path(value: &Value, path: &str) -> bool {
    match value {
        Value::String(text) => text.contains(path),
        Value::Array(items) => items.iter().any(|item| contains_manifest_path(item, path)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains(path) || contains_manifest_path(value, path)),
        _ => false,
    }
}

fn assert_artifact_resource(resource: impl serde::Serialize, manifest: &Value) {
    let resource = serde_json::to_value(resource).unwrap();
    let contents = resource["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["mimeType"], "application/json");
    assert_eq!(contents[0]["uri"], manifest["manifest_uri"]);
    let body: Value = serde_json::from_str(contents[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&body, manifest);
}

fn legacy_catalog_fields(row: &Value) -> Value {
    let decoded: nw_domain::projects::views::ProjectSummary =
        serde_json::from_value(row.clone()).unwrap();
    assert!(
        decoded.known_authorization().is_some(),
        "R2_TRANSPORT_AUTHORIZATION_UNKNOWN"
    );
    let mut legacy = row.clone();
    assert!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("authorization")
            .is_some()
    );
    legacy
}

fn assert_audio_extraction(review: &Value) {
    let resolution = &review["resolution"];
    assert_eq!(resolution["action"], "remux");
    let streams = resolution["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["kind"], "audio");
    assert_eq!(streams[0]["index"], 1);
    let outcomes = resolution["outcomes"].as_array().unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(outcomes[0]["output_index"].is_null());
    assert_eq!(outcomes[1]["output_index"], 0);
    assert!(outcomes[2]["output_index"].is_null());
}

async fn retire_project_snapshot(cli: &Cli, id: &str) {
    let (catalog, status) = cli
        .human(&[
            "projects",
            "list",
            "--limit",
            "64",
            "--replace-snapshot",
            id,
        ])
        .await;
    assert_eq!(status, 0, "{catalog}");
    assert!(catalog["receipt_id"].is_null());
    assert_eq!(catalog["result"]["projection"], "projects.summary.v1");
    assert!(catalog["result"]["next_cursor"].is_null());
}

macro_rules! call {
    ($client:expr, $id:expr, $params:expr, $context:expr) => {{
        let args = json!({"params":$params,"context":$context});
        let result = $client.call_tool(CallToolRequestParams::new($id).with_arguments(args.as_object().unwrap().clone())).await.unwrap();
        let value = serde_json::to_value(result).unwrap();
        assert_eq!(value["structuredContent"]["ok"], true, "{value}");
        value["structuredContent"]["result"].clone()
    }};
}
// These SDK mutations use distinct scope/key identities and real registered source facts.
macro_rules! project_sdk {
    ($client:expr, $scope:expr, $asset:expr, $tag:expr) => {{
        let tag: &str = $tag;
        let project = call!($client,"projects.create",json!({"name":format!("SDK project {tag}")}),json!({"replay_scope":$scope,"idempotency_key":format!("project-create-{tag}")}));
        let id = project["project_id"].as_str().unwrap();
        let tools = $client.list_all_tools().await.unwrap();
        let tool = tools.iter().find(|tool| tool.name == "projects.list").expect("Catalog must be exposed by the official MCP registry");
        let schema = serde_json::to_value(tool).unwrap();
        assert_eq!(schema["inputSchema"]["properties"]["context"]["type"], "object");
        assert!(schema["inputSchema"]["properties"]["context"]["properties"].get("project").is_none());
        assert!(schema["inputSchema"]["properties"]["params"]["properties"].get("replace_snapshot").is_some());
        let response = $client.call_tool(CallToolRequestParams::new("projects.list").with_arguments(rmcp::object!({"params":{"limit":64},"context":{}}))).await.unwrap();
        let response = serde_json::to_value(response).unwrap();
        assert_eq!(response["structuredContent"]["ok"], true, "{response}");
        assert!(response["structuredContent"]["receipt_id"].is_null());
        let catalog = &response["structuredContent"]["result"];
        assert_eq!(catalog["projection"], "projects.summary.v1");
        assert!(catalog["next_cursor"].is_null());
        let row = catalog["items"].as_array().unwrap().iter().find(|row| row["id"] == id).expect("SDK-created project must be discoverable by its creator");
        assert_eq!(legacy_catalog_fields(row), json!({"id":id,"name":format!("SDK project {tag}"),"revision":"0","schema_major":1,"envelope_version":1,"compatibility":"supported"}));
        let sequence = call!($client,"sequences.create",json!({"name":"Sequence","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"Video"},{"kind":"audio","name":"Audio"}]}),json!({"project":{"id":id,"expected_revision":"0"},"replay_scope":$scope,"idempotency_key":format!("project-sequence-{tag}")}));
        let placed = call!($client,"clips.place",json!({"sequence_id":sequence["created"]["sequence_id"],"track_id":sequence["created"]["tracks"][0]["id"],"source":{"kind":"registered","asset_id":$asset["id"],"stream_index":0},"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"}),json!({"project":{"id":id,"expected_revision":"1"},"replay_scope":$scope,"idempotency_key":format!("project-place-{tag}")}));
        let inspected = call!($client,"projects.inspect",json!({"projection":"entity","entity_id":placed["created"]["clip_ids"][0],"revision":"2"}),json!({"project":{"id":id}}));
        let source = call!($client,"projects.inspect",json!({"projection":"entity","entity_id":placed["created"]["source_id"],"revision":"2"}),json!({"project":{"id":id}}));
        assert_eq!(inspected["snapshot_id"],source["snapshot_id"]);
        assert_eq!(source["entity"]["asset_id"],$asset["id"]);
        assert_eq!(source["entity"]["content_sha256"],$asset["identity"]["sha256"]);
        assert_eq!(source["entity"]["extent_verification"],"pending");
        let match_result = call!($client,nw_domain::projects::frame_match::COMMAND,json!({
            "sequence_id":sequence["created"]["sequence_id"],"clip_id":placed["created"]["clip_ids"][0],
            "revision":"2","at":{"num":"1","den":"2"}
        }),json!({"project":{"id":id}}));
        assert_eq!(match_result["project_id"],id);
        assert_eq!(match_result["asset_id"],$asset["id"]);
        assert_eq!(match_result["source_sha256"],$asset["identity"]["sha256"]);
        assert_eq!(match_result["stream_index"],0);
        assert_eq!(match_result["frame"]["frame_index"],2);
        assert_eq!(match_result["frame"]["source_pts"],json!({"num":"1","den":"2"}));
        assert!(source["entity"].get("identity").is_none() && source["entity"].get("probe").is_none());
        let sequence_id = &sequence["created"]["sequence_id"];
        let track = &sequence["created"]["tracks"][0]["id"];
        let tail = call!($client, "clips.place", json!({
            "sequence_id":sequence_id, "track_id":track,
            "source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"1","den":"1"}},
            "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
            "sequence_start":{"num":"2","den":"1"},"collision":"reject"
        }), json!({
            "project":{"id":id,"expected_revision":"2"},"replay_scope":$scope,
            "idempotency_key":format!("gap-tail-{tag}")
        }));
        assert_eq!(tail["revision"], "3");
        let tail_id = &tail["created"]["clip_ids"][0];
        assert!(tail_id.is_string());
        assert_ne!(tail_id, &placed["created"]["clip_ids"][0]);
        let gap_input = json!({
            "sequence_id":sequence_id,"track_id":track,"revision":"3",
            "direction":"next","at":{"num":"0","den":"1"}
        });
        let gap = call!($client, "timeline.navigate_gap", gap_input, json!({"project":{"id":id}}));
        assert_eq!(gap, json!({
            "project_id":id,"selection":gap_input,
            "gap":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}}
        }));
        let audio_track = sequence["created"]["tracks"][1]["id"].as_str().unwrap();
        let audio_gain = clip_gain_case::sdk(&$client, &$scope, id, sequence_id.as_str().unwrap(), audio_track, $asset["id"].as_str().unwrap(), tag).await;
        let subsequence = subsequence_case::sdk(&$client, &$scope, id, sequence_id.as_str().unwrap(), audio_track, tag).await;
        json!({"start":inspected["entity"]["sequence_start"],"duration":inspected["entity"]["duration"],"source_range":inspected["entity"]["source_range"],"content_sha256":source["entity"]["content_sha256"],"stream_index":source["entity"]["stream_index"],"media_kind":source["entity"]["media_kind"],"audio_gain":audio_gain,"subsequence":subsequence})
    }};
}
#[path = "support/capability_cache.rs"]
mod capability_cache;
#[path = "support/chapter_roundtrip.rs"]
mod chapter_roundtrip;
#[path = "support/configured_audio.rs"]
mod configured_audio;
#[path = "support/configured_sparse_audio.rs"]
mod configured_sparse_audio;
#[path = "support/lost_ack.rs"]
mod lost_ack;
#[path = "support/project_captions.rs"]
mod project_captions;
#[path = "support/project_import_place.rs"]
mod project_import_place;
#[path = "support/project_render.rs"]
mod project_render;
#[path = "support/project_topology.rs"]
mod project_topology;
#[path = "support/reverse_match.rs"]
mod reverse_match;
#[path = "support/source_availability.rs"]
mod source_availability;
#[path = "support/source_timecode.rs"]
mod source_timecode;

#[path = "owner_media/clip_gain_case.rs"]
mod clip_gain_case;
#[path = "owner_media/clock_case.rs"]
mod clock_case;
#[path = "owner_media/export_case.rs"]
mod export_case;
#[path = "owner_media/http_case.rs"]
mod http_case;
#[path = "owner_media/initial_case.rs"]
mod initial_case;
#[path = "owner_media/mix_peak_case.rs"]
mod mix_peak_case;
#[path = "owner_media/observation_case.rs"]
mod observation_case;
#[path = "owner_media/project_case.rs"]
mod project_case;
#[path = "owner_media/source_case.rs"]
mod source_case;
#[path = "owner_media/stdio_case.rs"]
mod stdio_case;
#[path = "owner_media/subsequence_case.rs"]
mod subsequence_case;

use initial_case::{Configuration, InitialEvidence};
use observation_case::MediaObservation;
use source_case::{ConfiguredPlan, RegisteredSource};

struct TransportEvidence<'a> {
    configuration: &'a Configuration,
    initial: &'a InitialEvidence,
    configured: &'a ConfiguredPlan,
    observation: &'a MediaObservation,
    cli_project_semantics: &'a Value,
}

#[tokio::test]
#[ignore = "Uses the CI-built CPU profile, actual owner processes and SDK clients"]
async fn cli_and_both_official_mcp_transports_share_real_verified_jobs() {
    nw_platform::init_logging();
    let media = cleanup_parity::generate().await;
    let cli = Cli {
        data: media.directory.path().join("data"),
        components: media.bin.clone(),
        request_timeout: Duration::from_secs(40),
    };
    let configuration = initial_case::import_configuration(&cli, &media).await;
    let (scope, exit) = cli
        .human(&["access", "replay-scope", "create", "--json"])
        .await;
    assert_eq!(exit, 0, "{scope}");
    let scope = scope["result"]["replay_scope"].as_str().unwrap().to_owned();
    let initial =
        initial_case::inspect_capabilities(&cli, &media, &scope, &configuration.directory).await;
    let source = source_case::register(&cli, &media, &scope).await;
    let configured =
        source_case::plan_configured_copy(&cli, &configuration.directory, &source.asset).await;
    let observation = observation_case::run(&cli, &media, &scope, &source.asset).await;
    let cli_project_semantics = project_case::run(&cli, &media, &scope, &source.asset).await;
    let mut cleanup_evidence = CleanupEvidence::from_environment();
    let local_job = export_case::run(
        &cli,
        &media,
        &scope,
        &source,
        &initial,
        &mut cleanup_evidence,
    )
    .await;
    let evidence = TransportEvidence {
        configuration: &configuration,
        initial: &initial,
        configured: &configured,
        observation: &observation,
        cli_project_semantics: &cli_project_semantics,
    };
    stdio_case::run(
        &cli,
        &media,
        &scope,
        &source,
        &local_job,
        &evidence,
        &mut cleanup_evidence,
    )
    .await;
    http_case::run(&cli, &media, &scope, &evidence, &mut cleanup_evidence).await;
    lost_ack::verify(&media, None).await;
    let finite = tokio::time::timeout(
        Duration::from_secs(40),
        project_render::review(&cli, &scope),
    )
    .await
    .expect("Whole finite compiler review exceeded 40 seconds");
    project_render::registered_timeline_frame(&cli, &scope, &media, &finite, &initial.wave_asset)
        .await;
    project_import_place::verify(&media, cli.request_timeout).await;
    project_captions::verify(&cli, &media, &scope).await;
    registered_inventory::verify(&cli, &media, &scope).await;
    guarded_nvdec_transport::verify(media.directory.path()).await;
    project_render::straight_alpha::verify(&cli, &media, &scope).await;
    cleanup_evidence.finish();
}
