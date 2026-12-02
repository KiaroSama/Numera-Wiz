//! Verify the original selected cover is the only affected stream.
use super::{
    Cli, accepted,
    cover_add::{probe, run},
    packets, succeeded,
};
use nw_domain::{
    commands::Request,
    cover_edit::{REMOVE, REPLACE},
    projects::hash,
};
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let source_fixtures = parent.join("cover-add");
    let root = parent.join("cover-edit");
    std::fs::create_dir(&root).unwrap();
    let original = source_fixtures.join("with-cover-png.mkv");
    let jpeg = source_fixtures.join("جلد.jpg");
    let original_bytes = std::fs::read(&original).unwrap();
    let replacement = std::fs::read(&jpeg).unwrap();
    let original_probe = probe(&components, &original).await;
    let mut original_packets = packets(&components, &original).await;
    assert_eq!(original_packets.remove(&3).unwrap().len(), 1);
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let scope = scope["replay_scope"].as_str().unwrap();
    let profile = "matroska-cover-editor";
    accepted(
        &cli,
        scope,
        "matroska-cover-edit-profile",
        "access.profiles.put",
        json!({
            "name":profile,"expected_revision":null,"enabled":true,"mode":"operate",
            "owned_object_access":true,"object_grants":[],
            "allowed_command_ids":["access.replay_scope.create","assets.register",REMOVE,REPLACE],
            "read_roots":[source_fixtures],"write_roots":[root]
        }),
    )
    .await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", profile]);
    let sdk = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let sdk_scope = call!(sdk, "access.replay_scope.create", json!({}), json!({}));
    let asset = call!(
        sdk,
        "assets.register",
        json!({"path":original}),
        json!({"replay_scope":sdk_scope["replay_scope"],"idempotency_key":"cover-edit-primary"})
    );
    let asset = asset["id"].as_str().unwrap();
    let image = call!(
        sdk,
        "assets.register",
        json!({"path":jpeg}),
        json!({"replay_scope":sdk_scope["replay_scope"],"idempotency_key":"cover-edit-jpeg"})
    );
    let image = image["id"].as_str().unwrap();
    let mut cases = Vec::new();
    for (command, verb, operation) in [
        (REMOVE, "remove-cover", "remove"),
        (REPLACE, "replace-cover", "replace"),
    ] {
        let output = root.join(format!("{operation}.mkv"));
        let mut params = json!({"asset_id":asset,"stream_index":3,"output":output});
        let mut args = vec![
            "media",
            verb,
            "--asset",
            asset,
            "--stream-index",
            "3",
            "--out",
            output.to_str().unwrap(),
        ];
        if command == REPLACE {
            params["image_asset_id"] = json!(image);
            args.extend(["--image", image]);
        }
        let sdk_review = call!(sdk, command, params, json!({}));
        let (typed, code) = cli.human(&args).await;
        assert_eq!(code, 0, "{typed}");
        let review = &typed["result"];
        assert_eq!(review["hash"], sdk_review["hash"]);
        assert_eq!(review["cover_edit"], sdk_review["cover_edit"]);
        assert_eq!(review["cover_edit"]["operation"], operation);
        assert_eq!(review["cover_edit"]["stream_index"], 3);
        assert_eq!(review["resolution"]["outcomes"][3]["source_index"], 3);
        assert!(review["resolution"]["outcomes"][3]["output_index"].is_null());
        assert!(!output.exists());
        let job = accepted(
            &cli,
            scope,
            operation,
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let result = probe(&cli.components, &output).await;
        assert_eq!(result["streams"][2], original_probe["streams"][2]);
        assert_eq!(result["chapters"], original_probe["chapters"]);
        assert_eq!(result["format"]["tags"], original_probe["format"]["tags"]);
        let mut written = packets(&cli.components, &output).await;
        if command == REPLACE {
            let digest = hash(&replacement);
            assert_eq!(review["cover_edit"]["replacement"]["image_sha256"], digest);
            assert_eq!(result["streams"].as_array().unwrap().len(), 4);
            assert_eq!(result["streams"][3]["disposition"]["attached_pic"], 1);
            assert_eq!(
                result["streams"][3]["tags"],
                json!({"filename":"cover.jpg","mimetype":"image/jpeg"})
            );
            let attachment = written.remove(&3).unwrap();
            assert_eq!(attachment.len(), 1);
            assert_eq!(attachment[0]["data_hash"], format!("SHA256:{digest}"));
            let extracted = run(
                &cli.components,
                "ffmpeg",
                &[
                    "-v",
                    "error",
                    "-nostdin",
                    "-i",
                    output.to_str().unwrap(),
                    "-map",
                    "0:3",
                    "-c",
                    "copy",
                    "-f",
                    "image2pipe",
                    "pipe:1",
                ],
                64 * 1024,
            )
            .await;
            assert_eq!(extracted, replacement);
        } else {
            assert_eq!(result["streams"].as_array().unwrap().len(), 3);
        }
        assert_eq!(written, original_packets);
        assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
        cases.push(json!({"operation":operation,"job":job["job_id"],"timed_packets_font_chapters_preserved":true}));
    }
    sdk.cancel().await.unwrap();

    let rejected_path = root.join("invalid-selection.mkv");
    expect_rejected(&cli, asset, 0, &rejected_path).await;
    let font = cli
        .components
        .parent()
        .unwrap()
        .join("fonts/DejaVuSans.ttf");
    let no_cover = source_fixtures.join("source-with-font.mkv");
    for (name, attach, mime) in [
        (
            "earlier-cover",
            &font,
            "mimetype=application/x-truetype-font",
        ),
        ("multiple-covers", &jpeg, "mimetype=image/jpeg"),
    ] {
        let path = root.join(format!("{name}.mkv"));
        run(
            &cli.components,
            "ffmpeg",
            &[
                "-v",
                "error",
                "-nostdin",
                "-i",
                no_cover.to_str().unwrap(),
                "-map",
                "0:0",
                "-map",
                "0:1",
                "-c",
                "copy",
                "-attach",
                jpeg.to_str().unwrap(),
                "-metadata:s:2",
                "mimetype=image/jpeg",
                "-attach",
                attach.to_str().unwrap(),
                "-metadata:s:3",
                mime,
                "-f",
                "matroska",
                path.to_str().unwrap(),
            ],
            4096,
        )
        .await;
        let registered = accepted(&cli, scope, name, "assets.register", json!({"path":path})).await;
        let index = if name == "earlier-cover" { 2 } else { 3 };
        expect_rejected(
            &cli,
            registered["id"].as_str().unwrap(),
            index,
            &rejected_path,
        )
        .await;
    }

    let stale_source = root.join("stale-original.mkv");
    std::fs::write(&stale_source, &original_bytes).unwrap();
    let stale = accepted(
        &cli,
        scope,
        "edit-stale-original",
        "assets.register",
        json!({"path":stale_source}),
    )
    .await;
    let review = cli
        .query(
            REMOVE,
            json!({"asset_id":stale["id"],"stream_index":3,"output":rejected_path}),
        )
        .await;
    let mut changed = original_bytes;
    changed.push(0);
    std::fs::write(&stale_source, changed).unwrap();
    let rejected = cli
        .mutation(
            scope,
            "reject-stale-original",
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
    assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED", "{rejected}");
    assert!(!rejected_path.exists());
    json!({"cases":cases,"wrong_earlier_multiple_and_stale_targets_refused":true})
}

async fn expect_rejected(cli: &Cli, asset: &str, index: u32, output: &Path) {
    let rejected = cli
        .raw(&Request::query(
            REMOVE,
            json!({"asset_id":asset,"stream_index":index,"output":output}),
        ))
        .await;
    assert_eq!(rejected["error"]["code"], "COVER_UNSUPPORTED", "{rejected}");
    assert!(!output.exists());
}
