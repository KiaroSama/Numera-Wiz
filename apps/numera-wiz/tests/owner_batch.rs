//! Real two-source cleanup batches through the typed CLI and official SDK transports.
//! Hosted CI only: no subprocess, media or application execution belongs in local authoring.
#[path = "../../../test-support/media.rs"]
mod fixture;
#[path = "support/font_track_addition.rs"]
mod font_track_addition;
#[path = "support/nvenc_plan.rs"]
mod nvenc_plan;
#[path = "support/owner.rs"]
mod owner;
#[path = "support/subtitle_burn_styles.rs"]
mod subtitle_burn_styles;
#[path = "support/video_signaling.rs"]
mod video_signaling;
use nw_domain::{execution::CleanupLimits, mux::Selector};
use owner::Cli;
use rmcp::{
    RoleClient, ServiceExt,
    model::CallToolRequestParams,
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

macro_rules! sdk {
    ($client:expr, $id:expr, $params:expr, $context:expr) => {{
        let arguments = json!({"params": $params, "context": $context});
        let reply = $client.call_tool(CallToolRequestParams::new($id)
            .with_arguments(arguments.as_object().unwrap().clone())).await.unwrap();
        serde_json::to_value(reply).unwrap()["structuredContent"].clone()
    }};
}
macro_rules! call {
    ($client:expr, $id:expr, $params:expr, $context:expr) => {{
        let reply = sdk!($client, $id, $params, $context);
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    }};
}
macro_rules! finished {
    ($client:expr, $id:expr) => {{
        let started = std::time::Instant::now();
        loop {
            let result = call!($client, "batches.inspect", json!({"id":$id}), json!({}));
            if result["complete"] == true { break result; }
            assert!(started.elapsed() < Duration::from_secs(30), "{result}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }};
}
#[path = "support/box_blur.rs"]
mod box_blur;
#[path = "support/contact_sheet.rs"]
mod contact_sheet;
#[path = "support/cover_add.rs"]
mod cover_add;
#[path = "support/cover_edit.rs"]
mod cover_edit;
#[path = "support/cover_extract.rs"]
mod cover_extract;
#[path = "support/iso_track_addition.rs"]
mod iso_track_addition;
#[path = "support/lost_ack.rs"]
mod lost_ack;
fn input(
    assets: &[Value],
    outputs: &[std::path::PathBuf],
    intent: &nw_domain::mux::CleanIntent,
    failure: &str,
) -> Value {
    json!({
        "items": assets.iter().zip(outputs).map(|(asset,output)| json!({"asset_id":asset["id"],"output":output})).collect::<Vec<_>>(),
        "intent":intent, "file_times":"new", "execution_limits":CleanupLimits::default(),
        "failure_policy":failure, "unresolved_policy":"reject"
    })
}
fn folder_batch_input(snapshot: &Value, output_root: &Path) -> Value {
    json!({
        "snapshot_id":snapshot["id"], "snapshot_hash":snapshot["hash"], "output_root":output_root,
        "intent":fixture::rules(), "file_times":"new", "execution_limits":CleanupLimits::default(),
        "failure_policy":"reject_all", "unresolved_policy":"reject"
    })
}
async fn packets(bin: &Path, path: &Path) -> BTreeMap<u64, Vec<Value>> {
    let mut args = [
        "-v",
        "error",
        "-show_packets",
        "-show_data_hash",
        "sha256",
        "-show_entries",
        "packet=stream_index,pts,dts,duration,size,flags,data_hash:packet_side_data",
        "-of",
        "json",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(path.to_str().unwrap().into());
    let result = nw_platform::process::run(
        &bin.join("ffprobe"),
        &args,
        Duration::from_secs(30),
        4 * 1024 * 1024,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    let mut grouped = BTreeMap::new();
    for packet in value["packets"].as_array().unwrap() {
        grouped
            .entry(packet["stream_index"].as_u64().unwrap())
            .or_insert_with(Vec::new)
            .push(packet.clone());
    }
    grouped
}
async fn accepted(cli: &Cli, scope: &str, key: &str, command: &str, params: Value) -> Value {
    let response = cli.mutation(scope, key, command, params).await;
    assert_eq!(response["ok"], true, "{command}/{key}: {response}");
    assert!(
        response["receipt_id"].is_string(),
        "{command}/{key}: {response}"
    );
    response["result"].clone()
}

async fn succeeded(cli: &Cli, job: &Value) {
    let result = cli.completed(job["job_id"].as_str().unwrap()).await;
    assert_eq!(result["state"], "succeeded", "{result}");
}

async fn caption_frame(components: &Path, path: &Path, time: &str) -> Vec<u8> {
    let arguments = [
        "-v",
        "error",
        "-i",
        path.to_str().unwrap(),
        "-ss",
        time,
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-pix_fmt",
        "rgb24",
        "-c:v",
        "rawvideo",
        "-threads",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &arguments,
        Duration::from_secs(30),
        320 * 160 * 3,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

#[path = "owner_batch/avc_case.rs"]
mod avc_case;
#[path = "owner_batch/caption_case.rs"]
mod caption_case;
#[path = "owner_batch/edit_cases.rs"]
mod edit_cases;
#[path = "owner_batch/explicit_case.rs"]
mod explicit_case;
#[path = "owner_batch/http_case.rs"]
mod http_case;
#[path = "owner_batch/intake_case.rs"]
mod intake_case;
#[path = "owner_batch/media_cases.rs"]
mod media_cases;
#[path = "owner_batch/media_mutation_case.rs"]
mod media_mutation_case;
#[path = "owner_batch/output_replacement.rs"]
mod output_replacement;
#[path = "owner_batch/subrip_case.rs"]
mod subrip_case;
#[path = "owner_batch/verified_cpu_case.rs"]
mod verified_cpu_case;

type Peer = RunningService<RoleClient, ()>;

#[tokio::test]
#[ignore = "Actual hosted FFmpeg, durable owner, typed CLI and official SDK batch journeys"]
async fn real_batches_preserve_members_retries_partial_results_and_confirmed_cancellation() {
    let source_commit = std::env::var("NW_SOURCE_SHA")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .expect("Owner batch evidence requires NW_SOURCE_SHA or GITHUB_SHA");
    let media = fixture::generate().await;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/owner-evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    let media_evidence = media_cases::run(&media, &evidence).await;
    let intake = intake_case::run(&media).await;
    let explicit = explicit_case::run(&media, &intake).await;
    let reviewed_output_replacement = output_replacement::run(&media, &intake).await;
    let http_case = http_case::run(&media, &evidence, &intake, &explicit).await;
    let edits = media_mutation_case::run(&media, &intake, &explicit, &http_case).await;
    let intake_case::PreparedIntake {
        second,
        cli,
        stdio,
        owner_folder,
        sdk_folder,
        folder_accepted,
        ..
    } = intake;
    let http_case::HttpEvidence {
        http,
        mut server,
        http_result,
        folder_group,
        tree_group,
        folder_extract_batch,
        ..
    } = http_case;
    http.cancel().await.unwrap();
    server.start_kill().unwrap();
    server.wait().await.unwrap();

    let mut command = cli.command();
    command.arg("bridge");
    let agent = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let denied = sdk!(agent, "batches.list", json!({}), json!({}));
    assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");
    agent.cancel().await.unwrap();
    stdio.cancel().await.unwrap();
    let media_cases::MediaEvidence {
        caption_facts,
        sample_edit_facts,
        join_facts,
        retime_facts,
        avc_facts,
        signaling_facts,
        blur_facts,
        cover_facts,
        sheet_facts,
        cover_add_facts,
        mp4_cover_add_facts,
        cover_edit_facts,
        media_fixture_results,
    } = media_evidence;
    let explicit_case::ExplicitEvidence {
        batch_id,
        completed_sdk,
        cancelled,
        skipped,
        extract_submit,
        ..
    } = explicit;
    let media_mutation_case::EditEvidence {
        append_job,
        font_append,
        standalone_subrip,
        cut_job,
        accurate_job,
        split_batch,
        replace_job,
        strip_job,
        normalized_job,
        independently_measured,
    } = edits;
    let report = json!({"source_commit":source_commit,"case":"two_source_cleanup_batch",
        "transports":["typed_cli","official_sdk_stdio","official_sdk_streamable_http"],
        "cli_batch":batch_id,"sdk_batch":completed_sdk["id"],"http_batch":http_result["id"],
        "independent_retained_packet_equality":true,"copy_full_byte_equality":true,
        "partial_exit":9,"confirmed_cancelled":cancelled["cancelled"],"skipped":skipped["skipped"],
        "stream_extraction":{"batch":extract_submit["result"]["batch_id"],"published":2,"missing_selector":1,
            "folder_snapshot_batch":folder_extract_batch["batch_id"],"folder_published":1,
            "folder_missing_selector":1,"folder_retained_intake_failure":true,
            "independent_packet_equality":true,"matching_stdio_and_http_review":true,
            "standalone_subrip":standalone_subrip},
        "folder_intake":{"native_cli":owner_folder["id"],"official_sdk_stdio":sdk_folder["id"],
            "same_normalized_outcomes":true,"retained_probe_failures":1,"registered_media":2,
            "companion_inventory_only":true,"jobs_wait_cli":true,"verified_copy_job":folder_accepted["job_id"]},
        "folder_batch":{"batch":folder_group["batch_id"],"published":2,"match_cli_stdio_http":true,
            "intentional_exclusions":3,"no_replace":true,"copy_full_byte_equality":true,
            "preserved_tree":{"batch":tree_group["batch_id"],"published_media":2,"published_companions":1,
                "numbered_collision":true,"retained_unicode_paths":true,"match_cli_stdio_http":true,
                "missing_parent_refused":true,"changed_companion_refused":true,"companion_sha256_verified":true}},
        "track_append":{"job":append_job["job_id"],"kept_original_streams":3,"added_audio":2,"added_subtitles":2,
            "original_packet_timing_and_digest_match":true,"matching_plan_across_cli_stdio_http":true,
            "matroska_font_and_chapters":font_append},
        "packet_cut":{"job":cut_job["job_id"],"original_clock_packets":8,"non_keyframe_start_refused":true},
        "accurate_picture_cut":{"job":accurate_job["job_id"],"clock_ms":[0,125,250,375],"decoded_picture_equality":true,"existing_hard_link_refused":true},
        "packet_split":{"batch":split_batch["batch_id"],"verified_parts":2,"original_clock_packets":16,"rejected_member_blocks_batch":true},
        "caption_burn":caption_facts,
        "avc_range_signal_only":signaling_facts,
        "ordered_clip_box_blur":blur_facts,
        "matroska_cover_extract":cover_facts,
        "matroska_cover_add":cover_add_facts,
        "mp4_cover_add":mp4_cover_add_facts,
        "matroska_cover_edit":cover_edit_facts,
        "source_contact_sheet":sheet_facts,
        "sample_edit":sample_edit_facts,
        "packet_join":join_facts,
        "picture_retime":retime_facts,
        "cpu_avc_export":avc_facts,
        "reviewed_output_replacement":reviewed_output_replacement,
        "track_replacement":{"job":replace_job["job_id"],"metadata_only_job":strip_job["job_id"],"relative_track_replacement_verified":true},
        "normalization":{"job":normalized_job["job_id"],"output":independently_measured,
            "unchanged_picture_and_unselected_audio_packets":true,"original_pcm_sample_counts":true},
        "scope":"Retained video-folder cleanup to a disjoint destination; companion copying, output trees, mixed audio/encode workflows, replacement and GUI batching remain separate qualification"});
    std::fs::write(
        evidence.join("batch-media-report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!("NW_BATCH_MEDIA_REPORT={report}");
    lost_ack::verify(&media, Some(&second)).await;
    assert!(
        media_fixture_results.values().all(|passed| *passed),
        "{media_fixture_results:?}"
    );
}
