//! Compare two real source-frame requests on the identified portable owner.

use super::{Native, NativeOwner, painted, ui_event};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{preview, records::FileIdentity};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

use painted::Surface as _;

const COMMAND: &str = preview::OBSERVE_COMMAND;
const QUICKSTART_SHA256: &str = "9aff62348c868712df08ca9fc2c17cef2d7704b7c680922aafd1ae7c8d5892eb";

async fn cli(executable: &Path, root: &Path, args: &[&str]) -> Value {
    let output = tokio::time::timeout(
        Duration::from_secs(24),
        tokio::process::Command::new(executable)
            .arg("--data-dir")
            .arg(root)
            .args(args)
            .current_dir(root)
            .env_clear()
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Exact portable command deadline")
    .expect("Exact portable command started");
    assert!(output.status.success(), "Exact portable command refused");
    assert!(output.stdout.len() <= nw_domain::commands::MAX_RESULT_BYTES);
    let response = nw_domain::commands::decode_json(&output.stdout).expect("Typed CLI envelope");
    assert_eq!(response["ok"], true);
    response
}

fn observation_id(result: &mut Value) -> String {
    let id = result["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("observation_id")
        .expect("Actual generated frame observation ID");
    let id = id.as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());
    id.to_owned()
}

async fn observed_pixels(path: &Path, bytes: &[u8]) -> Value {
    let width = preview::WIDTH;
    let height = preview::HEIGHT;
    assert!(bytes.len() >= 24);
    assert_eq!(&bytes[..16], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    assert_eq!(&bytes[16..20], &(width as u32).to_be_bytes());
    assert_eq!(&bytes[20..24], &(height as u32).to_be_bytes());

    let args = [
        "-limit", "thread", "1", "-limit", "memory", "16MiB", "-limit", "map", "0", "-limit",
        "disk", "0", "png:-", "-depth", "8", "rgba:-",
    ]
    .map(str::to_owned);
    let output = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &args,
        Duration::from_secs(7),
        width * height * 4 + 1,
        File::open(path).unwrap(),
        CancellationToken::new(),
    )
    .await
    .expect("Independent PNG decoder");
    assert_eq!(output.exit_code, Some(0));
    assert_eq!(output.stdout.len(), width * height * 4);
    let sample = |x, y| -> [u8; 4] {
        let at = (y * width + x) * 4;
        output.stdout[at..at + 4].try_into().unwrap()
    };
    let left = sample(4, 40);
    let right = sample(155, 40);
    let red = sample(30, 12);
    let blue = sample(83, 65);
    assert_eq!(left, [0, 0, 0, 255]);
    assert_eq!(right, [0, 0, 0, 255]);
    assert_eq!([red[3], blue[3]], [255, 255]);
    assert!(red[0] > red[1].max(red[2]).saturating_add(20));
    assert!(blue[2] > blue[0].max(blue[1]).saturating_add(20));
    json!({"left_padding":left,"right_padding":right,"red_source":red,"blue_source":blue})
}

pub(super) async fn run(
    native: &mut Native<'_>,
    executable: &Path,
    executable_id: &FileIdentity,
    capability_receipt: &[u8],
) -> Vec<u8> {
    assert_eq!(std::env::consts::ARCH, "x86_64");
    let fixture = PathBuf::from(std::env::var_os("NW_PACKAGED_QUICKSTART_FIXTURE").unwrap());
    let source = fixture.canonicalize().unwrap();
    let source_identity = nw_platform::files::identity(&source, &CancellationToken::new()).unwrap();
    assert_eq!(source_identity.sha256, QUICKSTART_SHA256);

    let scope = cli(
        executable,
        native.root,
        &["access", "replay-scope", "create", "--json"],
    )
    .await;
    let replay = scope["result"]["replay_scope"].as_str().unwrap();
    let registered = cli(
        executable,
        native.root,
        &[
            "assets",
            "register",
            source.to_str().unwrap(),
            "--replay-scope",
            replay,
            "--idempotency-key",
            "native-cli-observation-source",
        ],
    )
    .await;
    assert!(registered["receipt_id"].as_str().is_some());
    let asset = &registered["result"];
    assert_eq!(asset["identity"]["sha256"], QUICKSTART_SHA256);
    let asset_id = asset["id"].as_str().unwrap();
    let selected = serde_json::to_value(preview::ObserveInput::source(asset_id.into(), 0, 0))
        .expect("Registered source frame arguments");
    let (gui_request, mut gui_result) = painted::reviewed_query(
        native,
        "source-observation",
        COMMAND,
        "Observe a lossless inline frame or original PCM audio interval",
        Some(&selected),
        Duration::from_secs(35),
    )
    .await;

    let owned_output =
        nw_platform::security::private_directory(&native.root.join("observation-proof")).unwrap();
    let saved = owned_output.join("observed-frame.png");
    assert!(!saved.exists());
    native.before_send().await;
    let mut response = cli(
        executable,
        native.root,
        &[
            "previews",
            "observe",
            "--asset",
            asset_id,
            "--stream",
            "0",
            "--frame",
            "0",
            "--out",
            saved.to_str().unwrap(),
        ],
    )
    .await;
    let cli_event = ui_event(
        native.root,
        "command.completed",
        Some(COMMAND),
        native.after,
    )
    .await;
    native.assert_query_event(COMMAND, &cli_event);
    let cli_request = response["request_id"].as_str().unwrap().to_owned();
    assert_eq!(cli_event["fields"]["request_id"], cli_request);
    assert_ne!(gui_request, cli_request);
    assert!(response["receipt_id"].is_null());

    let gui_observation = observation_id(&mut gui_result);
    let cli_observation = observation_id(&mut response["result"]);
    assert_ne!(gui_observation, cli_observation);
    assert!(
        gui_result == response["result"],
        "Native and CLI frame facts differ"
    );

    let metadata = &gui_result["metadata"];
    let before: Value = serde_json::from_slice(capability_receipt).unwrap();
    assert_eq!(metadata["component_sha256"], before["ffmpeg"]["sha256"]);
    assert_eq!(metadata["source_sha256"], QUICKSTART_SHA256);
    assert_eq!(metadata["target"], selected["target"]);
    assert_eq!(metadata["actual_frame_index"], 0);
    assert_eq!(
        metadata["timing"]["time_base"],
        json!({"num":"1","den":"1000"})
    );
    assert_eq!(metadata["timing"]["pts"], json!({"num":"0","den":"1"}));
    assert_eq!(metadata["timing"]["duration"], json!({"num":"1","den":"4"}));
    assert_eq!(metadata["width"], preview::WIDTH);
    assert_eq!(metadata["height"], preview::HEIGHT);
    assert_eq!(metadata["mime_type"], "image/png");
    let png = STANDARD
        .decode(gui_result["png_base64"].as_str().unwrap())
        .unwrap();
    assert!((24..=96 * 1024).contains(&png.len()));
    assert_eq!(metadata["encoded_byte_count"], png.len());
    assert_eq!(metadata["encoded_sha256"], nw_domain::projects::hash(&png));
    assert_eq!(fs::metadata(&saved).unwrap().len(), png.len() as u64);
    assert!(
        fs::read(&saved).unwrap() == png,
        "Actual CLI save differs from native result"
    );
    let pixels = observed_pixels(&saved, &png).await;

    assert_eq!(
        nw_platform::files::identity(&source, &CancellationToken::new()).unwrap(),
        source_identity
    );
    assert_eq!(
        &nw_platform::files::identity(executable, &CancellationToken::new()).unwrap(),
        executable_id
    );
    let owner = NativeOwner::read(native.root);
    assert!(native.capability_owner.as_ref() == Some(&owner));
    let receipt = json!({
        "schema_version":1,"source":std::env::var("NW_SOURCE_SHA").unwrap(),
        "run_id":std::env::var("GITHUB_RUN_ID").ok(),"attempt":std::env::var("GITHUB_RUN_ATTEMPT").ok(),
        "scope":"packaged_linux_x64_native_cli_source_frame","surfaces":["native-gui","cli"],
        "executable":{"sha256":executable_id.sha256,"bytes":executable_id.bytes},
        "owner":{"root_id":owner.root_id,"epoch":owner.epoch,"registry":owner.registry,"principal":owner.principal()},
        "request_ids":{"gui":gui_request,"cli":cli_request},"observation_ids":{"gui":gui_observation,"cli":cli_observation},
        "operation":COMMAND,"metadata":metadata,"decoded_rgba_samples":pixels,"actual_cli_saved_original_png":true,
        "release_qualified":false
    });
    let encoded = serde_json::to_vec_pretty(&receipt).unwrap();
    assert!(encoded.len() <= 4096);
    encoded
}
