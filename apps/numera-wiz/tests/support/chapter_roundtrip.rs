use crate::{Cli, fixture};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

fn wave_with_cue(rf64: bool, label: &str) -> Vec<u8> {
    fn chunk(output: &mut Vec<u8>, name: &[u8; 4], bytes: &[u8], size: u32) {
        output.extend_from_slice(name);
        output.extend_from_slice(&size.to_le_bytes());
        output.extend_from_slice(bytes);
        if !bytes.len().is_multiple_of(2) {
            output.push(0);
        }
    }
    let fields = |words: &[u32]| {
        words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let mut children = Vec::new();
    let mut pcm = [1_u16, 1]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    pcm.extend(fields(&[48000, 96000]));
    pcm.extend([2_u16, 16].into_iter().flat_map(u16::to_le_bytes));
    chunk(&mut children, b"fmt ", &pcm, pcm.len() as u32);
    chunk(
        &mut children,
        b"data",
        &vec![0; 96000],
        if rf64 { u32::MAX } else { 96000 },
    );
    let mut cue = fields(&[1, 7, 24000]);
    cue.extend_from_slice(b"data");
    cue.extend(fields(&[0, 0, 24000]));
    chunk(&mut children, b"cue ", &cue, cue.len() as u32);
    let mut annotations = b"adtl".to_vec();
    let mut name = 7_u32.to_le_bytes().to_vec();
    name.extend_from_slice(label.as_bytes());
    name.push(0);
    chunk(&mut annotations, b"labl", &name, name.len() as u32);
    let mut length = fields(&[7, 12000]);
    length.extend_from_slice(b"rgn ");
    length.extend_from_slice(&[0; 8]);
    chunk(&mut annotations, b"ltxt", &length, length.len() as u32);
    chunk(
        &mut children,
        b"LIST",
        &annotations,
        annotations.len() as u32,
    );

    let mut result = if rf64 {
        b"RF64".to_vec()
    } else {
        b"RIFF".to_vec()
    };
    let riff_size = children.len() as u32 + 4;
    result.extend_from_slice(&(if rf64 { u32::MAX } else { riff_size }).to_le_bytes());
    result.extend_from_slice(b"WAVE");
    if rf64 {
        let mut sizes: Vec<_> = [u64::from(riff_size) + 36, 96000, 48000]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect();
        sizes.extend_from_slice(&0_u32.to_le_bytes());
        chunk(&mut result, b"ds64", &sizes, sizes.len() as u32);
    }
    result.extend(children);
    result
}

pub(super) async fn verify_wave_cues(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
) -> (String, Value) {
    let label = "نشانهٔ موسیقی";
    let mut rf64_result = None;
    for (format, rf64) in [("riff", false), ("rf64", true)] {
        let path = media.directory.path().join(format!("{format}-cue.wav"));
        std::fs::write(&path, wave_with_cue(rf64, label)).unwrap();
        let accepted = cli
            .mutation(
                scope,
                &format!("register-{format}-cue"),
                "assets.register",
                json!({"path":path}),
            )
            .await;
        assert_eq!(accepted["ok"], true, "{accepted}");
        let id = accepted["result"]["id"].as_str().unwrap();
        let (response, exit) = cli.human(&["chapters", "wave-cues", "--asset", id]).await;
        assert_eq!(exit, 0, "{response}");
        let cues = response["result"].clone();
        assert_eq!(cues["sample_rate_hz"], 48000);
        assert_eq!(
            cues["cues"],
            json!([{"id":7,"sample_offset":24000,"sample_count":12000,"label":label}])
        );
        let chapters = cli.query("chapters.inspect", json!({"id":id})).await;
        assert_eq!(chapters["chapters"][0]["end_ticks"], "48000");
        if rf64 {
            rf64_result = Some((id.to_owned(), cues));
        }
    }
    rf64_result.unwrap()
}

pub(super) async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) -> (String, Value) {
    async fn remux(media: &fixture::Media, source: &Path, sidecar: &Path, output: &Path) {
        let args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            source.to_str().unwrap(),
            "-f",
            "ffmetadata",
            "-i",
            sidecar.to_str().unwrap(),
            "-map",
            "0",
            "-map_metadata",
            "0",
            "-map_chapters",
            "1",
            "-c",
            "copy",
            "-disposition:a:0",
            "default+comment",
            "-disposition:a:1",
            "original",
            output.to_str().unwrap(),
        ]
        .map(str::to_owned);
        nw_platform::process::run(
            &media.bin.join("ffmpeg"),
            &args,
            Duration::from_secs(30),
            4096,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    }

    let directory = media.directory.path();
    let text = directory.join("chapter.txt");
    let prepared = directory.join("chapter.mkv");
    let remuxed = directory.join("chapter-roundtrip.mkv");
    let title = "آغاز شماره #۲; =\\\nپایان";
    std::fs::write(
        &text,
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=125\nEND=875\ntitle=آغاز شماره \\#۲\\; \\=\\\\\\\nپایان\n",
    )
    .unwrap();
    remux(media, &media.source, &text, &prepared).await;
    let first = cli
        .mutation(
            scope,
            "chapter-source",
            "assets.register",
            json!({"path":prepared}),
        )
        .await;
    assert_eq!(first["ok"], true, "{first}");
    let asset = first["result"]["id"].as_str().unwrap();
    let (inspected, status) = cli.human(&["chapters", "inspect", "--asset", asset]).await;
    assert_eq!(status, 0, "{inspected}");
    let chapter = &inspected["result"]["chapters"][0];
    assert_eq!(chapter["time_base"], json!({"num":"1","den":"1000000000"}));
    assert_eq!(chapter["start_ticks"], "125000000");
    assert_eq!(chapter["end_ticks"], "875000000");
    assert_eq!(chapter["tags"]["title"], title);
    let (export, status) = cli.human(&["chapters", "export", "--asset", asset]).await;
    assert_eq!(status, 0, "{export}");
    let ffmetadata = export["result"]["ffmetadata"].as_str().unwrap();
    assert!(ffmetadata.starts_with(";FFMETADATA1\n[CHAPTER]\n"));
    assert!(!ffmetadata.contains("Fixture artist"));
    assert_eq!(
        export["result"]["sha256"],
        nw_domain::projects::hash(ffmetadata.as_bytes())
    );
    let (all_tags, status) = cli
        .human(&[
            "chapters",
            "export",
            "--asset",
            asset,
            "--include-global-metadata",
        ])
        .await;
    assert_eq!(status, 0, "{all_tags}");
    assert!(
        all_tags["result"]["ffmetadata"]
            .as_str()
            .unwrap()
            .contains("artist=Fixture artist\n")
    );
    std::fs::write(&text, ffmetadata).unwrap();
    remux(media, &prepared, &text, &remuxed).await;
    let observed = observe(media, &remuxed).await;
    assert_eq!(observed["chapters"].as_array().unwrap().len(), 1);
    assert_eq!(observed["chapters"][0]["start"], 125_000_000);
    assert_eq!(observed["chapters"][0]["end"], 875_000_000);
    assert_eq!(observed["chapters"][0]["tags"]["title"], title);
    assert_eq!(artist(&observed), "Fixture artist");
    (asset.into(), export["result"].clone())
}

pub(super) async fn remove(cli: &Cli, media: &fixture::Media, scope: &str, asset: &str) {
    let output = media.directory.path().join("no-chapters.mkv");
    let (review, status) = cli
        .human(&[
            "chapters",
            "remove",
            "--asset",
            asset,
            "--out",
            output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{review}");
    let plan = &review["result"];
    assert_eq!(plan["resolution"]["action"], "remux");
    assert_eq!(plan["resolution"]["preservation"]["chapters"], false);
    assert_eq!(plan["resolution"]["streams"].as_array().unwrap().len(), 3);
    submit(cli, scope, "remove-chapters", plan).await;
    let observed = observe(media, &output).await;
    assert_eq!(observed["chapters"], json!([]));
    assert_eq!(artist(&observed), "Fixture artist");
    assert_eq!(
        observe(media, &media.directory.path().join("chapter.mkv")).await["chapters"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

pub(super) async fn import(cli: &Cli, media: &fixture::Media, scope: &str, export: &Value) {
    let directory = media.directory.path();
    let registered = cli
        .mutation(
            scope,
            "chapter-import-source",
            "assets.register",
            json!({"path":directory.join("no-chapters.mkv")}),
        )
        .await;
    assert_eq!(registered["ok"], true, "{registered}");
    let asset = registered["result"]["id"].as_str().unwrap();
    let ffmetadata = export["ffmetadata"].as_str().unwrap();
    let doc = format!(
        ";FFMETADATA1\nartist=Sidecar artist\n{}",
        ffmetadata.strip_prefix(";FFMETADATA1\n").unwrap()
    );
    let sidecar = directory.join("chapter-input.ffmetadata");
    std::fs::write(&sidecar, &doc).unwrap();
    let output = directory.join("chapters-imported.mkv");
    let (review, status) = cli
        .human(&[
            "chapters",
            "import",
            "--asset",
            asset,
            "--out",
            output.to_str().unwrap(),
            "--ffmetadata",
            sidecar.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{review}");
    let revised_doc = doc.replace("title=", "title=Revised ");
    assert_ne!(revised_doc, doc);
    std::fs::write(&sidecar, &revised_doc).unwrap();
    let joined_input = format!("--ffmetadata={}", sidecar.display());
    let (revised, status) = cli
        .human(&[
            "chapters",
            "import",
            "--asset",
            asset,
            "--out",
            output.to_str().unwrap(),
            &joined_input,
        ])
        .await;
    assert_eq!(status, 0, "{revised}");
    assert_ne!(
        revised["result"]["resolution"]["chapter_import"],
        review["result"]["resolution"]["chapter_import"]
    );
    submit(cli, scope, "import-registered-chapters", &review["result"]).await;
    assert_eq!(std::fs::read_to_string(&sidecar).unwrap(), revised_doc);
    let original = observe(media, &directory.join("chapter.mkv")).await;
    let observed = observe(media, &output).await;
    assert_eq!(observed["chapters"], original["chapters"]);
    assert_eq!(artist(&observed), "Fixture artist");

    let output = directory.join("chapters-with-global-tags.mkv");
    let plan = cli
        .query(
            "chapters.import",
            json!({
                "asset_id":asset,"output":output,"ffmetadata":doc,"include_global_metadata":true
            }),
        )
        .await;
    submit(cli, scope, "import-chapter-tags", &plan).await;
    let observed = observe(media, &output).await;
    assert_eq!(observed["chapters"], original["chapters"]);
    assert_eq!(artist(&observed), "Sidecar artist");
    assert_eq!(
        tag(&observed["format"], "title"),
        tag(&original["format"], "title")
    );

    let kept = json!([
        {"start":{"num":"0","den":"1"}, "end":{"num":"3","den":"10"}},
        {"start":{"num":"3","den":"5"}, "end":{"num":"7","den":"8"}}
    ]);
    let retimed = cli
        .query(
            "chapters.export",
            json!({
                "asset_id":export["asset_id"],"keep_ranges":kept
            }),
        )
        .await;
    assert_eq!(retimed["source_sha256"], export["source_sha256"]);
    let ranges_file = directory.join("retimed-chapter-ranges.json");
    std::fs::write(&ranges_file, serde_json::to_vec(&kept).unwrap()).unwrap();
    let retimed_sidecar = directory.join("retimed-chapters.ffmetadata");
    let (typed, status) = cli
        .human(&[
            "chapters",
            "export",
            "--asset",
            export["asset_id"].as_str().unwrap(),
            "--keep-ranges",
            ranges_file.to_str().unwrap(),
            "--out",
            retimed_sidecar.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{typed}");
    assert_eq!(typed["result"]["sha256"], retimed["sha256"]);
    assert_eq!(
        std::fs::read_to_string(&retimed_sidecar).unwrap(),
        retimed["ffmetadata"].as_str().unwrap()
    );

    let retimed_output = directory.join("chapters-retimed.mkv");
    let plan = cli
        .query(
            "chapters.import",
            json!({
                "asset_id":asset,"output":retimed_output,"ffmetadata":retimed["ffmetadata"]
            }),
        )
        .await;
    submit(cli, scope, "import-retimed-chapters", &plan).await;
    let retimed_container = observe(media, &retimed_output).await;
    assert_eq!(retimed_container["chapters"].as_array().unwrap().len(), 1);
    assert_eq!(retimed_container["chapters"][0]["start"], 125_000_000);
    assert_eq!(retimed_container["chapters"][0]["end"], 575_000_000);
    assert_eq!(
        retimed_container["chapters"][0]["tags"],
        original["chapters"][0]["tags"]
    );
    assert_eq!(artist(&retimed_container), "Fixture artist");
    let source_packets = packet_ledger(media, &directory.join("no-chapters.mkv")).await;
    assert_eq!(packet_ledger(media, &retimed_output).await, source_packets);

    let registered_retimed = cli
        .mutation(
            scope,
            "retimed-chapter-restore-source",
            "assets.register",
            json!({
                "path":retimed_output
            }),
        )
        .await;
    assert_eq!(registered_retimed["ok"], true, "{registered_retimed}");
    let restored_path = directory.join("chapters-restored-after-retime.mkv");
    let restore = cli.query("chapters.import", json!({
        "asset_id":registered_retimed["result"]["id"],"output":restored_path,"ffmetadata":export["ffmetadata"]
    })).await;
    submit(cli, scope, "restore-chapters-after-retime", &restore).await;
    assert_eq!(
        observe(media, &restored_path).await["chapters"],
        original["chapters"]
    );
    assert_eq!(packet_ledger(media, &restored_path).await, source_packets);

    let outside = cli.raw(&nw_domain::commands::Request::query("chapters.export", json!({
        "asset_id":export["asset_id"],"keep_ranges":[{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"10"}}]
    }))).await;
    assert_eq!(outside["error"]["code"], "NO_RETAINED_CHAPTERS");

    for document in [
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=99999\n",
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/3\nSTART=1\nEND=2\n",
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=499\nEND=600\n",
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\nEND=600\n",
    ] {
        let invalid = cli.raw(&nw_domain::commands::Request::query("chapters.import", json!({
            "asset_id":asset,"output":directory.join("rejected-chapters.mkv"),"ffmetadata":document
        }))).await;
        assert_eq!(invalid["error"]["code"], "INVALID_CHAPTERS", "{invalid}");
    }
}

pub(super) async fn verify_dispositions(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    asset: &str,
) {
    let output = media.directory.path().join("new-default-audio.mkv");
    let (review, status) = cli
        .human(&[
            "disposition",
            "patch",
            "--asset",
            asset,
            "--stream",
            "2",
            "--exclusive-default",
            "--out",
            output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{review}");
    let plan = &review["result"];
    assert_eq!(plan["resolution"]["action"], "remux");
    assert_eq!(
        plan["resolution"]["streams"][1]["dispositions"],
        json!(["comment"])
    );
    assert_eq!(
        plan["resolution"]["streams"][2]["dispositions"],
        json!(["default", "original"])
    );
    submit(cli, scope, "change-default-audio", plan).await;
    let output = observe(media, &output).await;
    let previous = &output["streams"][1]["disposition"];
    let selected = &output["streams"][2]["disposition"];
    assert_eq!(previous["default"], 0);
    assert_eq!(previous["comment"], 1);
    assert_eq!(selected["default"], 1);
    assert_eq!(selected["original"], 1);
    assert_eq!(output["chapters"].as_array().unwrap().len(), 1);
    assert_eq!(artist(&output), "Fixture artist");
    verify_scoped_disposition_review(cli, media, scope).await;
}

async fn verify_scoped_disposition_review(cli: &Cli, media: &fixture::Media, owner_scope: &str) {
    use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

    let root = media.directory.path();
    let profile = "disposition-review";
    let created = cli.mutation(owner_scope, "disposition-review-profile", "access.profiles.put", json!({
        "name":profile,"expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,
        "allowed_command_ids":["access.replay_scope.create","assets.register","disposition.patch"],
        "object_grants":[],"read_roots":[root],"write_roots":[root]
    })).await;
    assert_eq!(created["ok"], true);
    let mut bridge = cli.command();
    bridge.args(["bridge", "--access-profile", profile]);
    let mcp = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let registered = call!(
        mcp,
        "assets.register",
        json!({"path":root.join("chapter.mkv")}),
        json!({"replay_scope":scope["replay_scope"],"idempotency_key":"register-disposition-source"})
    );
    let asset = registered["id"].as_str().unwrap();
    let output = root.join("scoped-disposition-review.mkv");
    let patch = json!({"stream":2,"add":["dub"],"remove":["original"],"clear_all":false,"exclusive_default":true});
    let result = mcp
        .call_tool(
            CallToolRequestParams::new("disposition.patch").with_arguments(rmcp::object!({
                "params":{"asset_id":asset,"output":output,"patch":patch},
                "context":{"request_id":"scoped-disposition-review-mcp"}
            })),
        )
        .await
        .unwrap();
    let envelope = serde_json::to_value(result).unwrap();
    let response = &envelope["structuredContent"];
    assert_eq!(response["ok"], true);
    assert_eq!(response["request_id"], "scoped-disposition-review-mcp");
    assert!(response["receipt_id"].is_null());
    let (typed, exit) = cli
        .human(&[
            "--access-profile",
            profile,
            "disposition",
            "patch",
            "--asset",
            asset,
            "--stream",
            "2",
            "--add",
            "dub",
            "--remove",
            "original",
            "--exclusive-default",
            "--out",
            output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0);
    assert!(typed["receipt_id"].is_null());
    assert_eq!(typed["result"]["hash"], response["result"]["hash"]);
    let resolution = &typed["result"]["resolution"];
    assert_eq!(resolution, &response["result"]["resolution"]);
    assert_eq!(resolution["action"], "remux");
    assert_eq!(resolution["streams"][1]["dispositions"], json!(["comment"]));
    assert_eq!(
        resolution["streams"][2]["dispositions"],
        json!(["default", "dub"])
    );
    assert!(!output.exists(), "Review must not publish media");
    mcp.cancel().await.unwrap();
}

pub(super) async fn verify_metadata(cli: &Cli, media: &fixture::Media, scope: &str, asset: &str) {
    let directory = media.directory.path();
    let global = directory.join("global-metadata.mkv");
    let patch = directory.join("global-metadata.json");
    std::fs::write(
        &patch,
        r#"{"target":{"scope":"global"},"set":{"project_code":"ویرایش شماره ۲"},"remove":["title"]}"#,
    )
    .unwrap();
    let (review, status) = cli
        .human(&[
            "metadata",
            "patch",
            "--asset",
            asset,
            "--out",
            global.to_str().unwrap(),
            "--patch",
            patch.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{review}");
    let plan = &review["result"];
    assert_eq!(plan["resolution"]["action"], "remux");
    assert_eq!(
        plan["resolution"]["metadata_patch"]["target"]["scope"],
        "global"
    );
    submit(cli, scope, "patch-container-metadata", plan).await;
    let global = observe(media, &global).await;
    let source = observe(media, &directory.join("chapter.mkv")).await;
    assert_eq!(
        tag(&global["format"], "project_code"),
        Some(&json!("ویرایش شماره ۲"))
    );
    assert!(tag(&global["format"], "title").is_none());
    assert_eq!(artist(&global), artist(&source));
    assert_eq!(global["chapters"], source["chapters"]);

    let stream = directory.join("stream-metadata.mkv");
    let input = json!({"asset_id":asset, "output":stream, "patch":{
        "target":{"scope":"stream","index":2},
        "set":{"title":"گویندهٔ دوم","project_code":"cue=2"},"remove":["language"]
    }});
    let plan = cli.query("metadata.patch", input.clone()).await;
    submit(cli, scope, "patch-track-metadata", &plan).await;
    let observed = observe(media, &stream).await;
    for key in ["language", "review_note"] {
        assert_eq!(
            tag(&observed["streams"][1], key),
            tag(&source["streams"][1], key)
        );
    }
    assert_eq!(
        observed["streams"][1]["disposition"],
        source["streams"][1]["disposition"]
    );
    assert_eq!(
        tag(&observed["streams"][2], "title"),
        Some(&json!("گویندهٔ دوم"))
    );
    assert_eq!(
        tag(&observed["streams"][2], "project_code"),
        Some(&json!("cue=2"))
    );
    assert!(tag(&observed["streams"][2], "language").is_none());
    assert_eq!(artist(&observed), artist(&source));

    let mut contradictory = input;
    contradictory["output"] = json!(directory.join("invalid-tag-change.mkv"));
    contradictory["patch"]["remove"] = json!(["title"]);
    let invalid = cli
        .raw(&nw_domain::commands::Request::query(
            "metadata.patch",
            contradictory,
        ))
        .await;
    assert_eq!(invalid["error"]["code"], "VALIDATION_ERROR");
    verify_authored_global_duration(cli, media, scope).await;
}

async fn verify_authored_global_duration(cli: &Cli, media: &fixture::Media, scope: &str) {
    let directory = media.directory.path();
    let source = directory.join("authored-global-duration.mkv");
    let tag_value = "Authored duration for review";
    let ffmpeg = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=8:duration=0.25",
        "-c:v",
        "ffv1",
        "-metadata",
        &format!("XURATION={tag_value}"),
        "-write_crc32",
        "0",
        "-f",
        "matroska",
        source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &ffmpeg,
        Duration::from_secs(10),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    // The muxer filters DURATION, so author the same-width EBML name in this fixture.
    let mut bytes = std::fs::read(&source).unwrap();
    let key = b"\x45\xa3\x88XURATION";
    let mut names = bytes
        .windows(key.len())
        .enumerate()
        .filter(|(_, item)| *item == key);
    let (position, _) = names.next().expect("The fixture has a global tag name");
    assert!(names.next().is_none());
    bytes[position + 3] = b'D';
    std::fs::write(&source, &bytes).unwrap();
    let actual = observe(media, &source).await;
    assert_eq!(tag(&actual["format"], "duration"), Some(&json!(tag_value)));
    assert_eq!(actual["format"]["duration"], "0.250000");

    let registered = cli
        .mutation(
            scope,
            "register-authored-global-duration",
            "assets.register",
            json!({"path":source}),
        )
        .await;
    assert_eq!(registered["ok"], true, "{registered}");
    let asset = &registered["result"]["id"];
    let rejected_path = directory.join("preserving-global-duration.mkv");
    let rejected = cli.raw(&nw_domain::commands::Request::query("metadata.patch", json!({
        "asset_id":asset,"output":rejected_path,"patch":{"target":{"scope":"global"},"set":{"title":"Metadata edit"}}
    }))).await;
    assert_eq!(
        rejected["error"]["code"], "INCOMPATIBLE_PRESERVATION",
        "{rejected}"
    );
    assert!(
        rejected["error"]["message"]
            .as_str()
            .unwrap()
            .contains("global DURATION tag")
    );
    assert!(!rejected_path.exists());

    let exact_path = directory.join("exact-global-duration.mkv");
    let mut intent = nw_domain::mux::CleanIntent::preserving_all();
    let exact = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset,"output":exact_path,"intent":intent}),
        )
        .await;
    assert_eq!(exact["resolution"]["action"], "copy_unchanged");
    submit(cli, scope, "copy-authored-global-duration", &exact).await;
    assert_eq!(std::fs::read(&exact_path).unwrap(), bytes);

    intent.preservation.global_tags = false;
    let stripped_path = directory.join("stripped-global-duration.mkv");
    let stripped = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset,"output":stripped_path,"intent":intent}),
        )
        .await;
    assert_eq!(stripped["resolution"]["action"], "remux");
    submit(cli, scope, "strip-authored-global-duration", &stripped).await;
    let stripped = observe(media, &stripped_path).await;
    assert!(tag(&stripped["format"], "duration").is_none());
    assert_eq!(
        tag(&stripped["streams"][0], "duration"),
        tag(&actual["streams"][0], "duration")
    );
    assert_eq!(
        packet_ledger(media, &source).await,
        packet_ledger(media, &stripped_path).await
    );
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
}

async fn submit(cli: &Cli, scope: &str, key: &str, plan: &Value) {
    let submission = cli
        .mutation(
            scope,
            key,
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
    assert_eq!(submission["ok"], true, "{submission}");
    let id = submission["result"]["job_id"].as_str().unwrap();
    assert_eq!(cli.completed(id).await["state"], "succeeded");
}

async fn observe(media: &fixture::Media, input: &Path) -> Value {
    let args = [
        "-v",
        "error",
        "-show_chapters",
        "-show_format",
        "-show_streams",
        "-of",
        "json",
        input.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let observed = nw_platform::process::run(
        &media.bin.join("ffprobe"),
        &args,
        Duration::from_secs(10),
        64 * 1024,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    serde_json::from_slice(&observed.stdout).unwrap()
}

async fn packet_ledger(media: &fixture::Media, input: &Path) -> Value {
    let args = [
        "-v",
        "error",
        "-show_packets",
        "-show_data_hash",
        "sha256",
        "-show_entries",
        "packet=stream_index,pts,dts,duration,flags,data_hash",
        "-of",
        "json",
        input.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let observed = nw_platform::process::run(
        &media.bin.join("ffprobe"),
        &args,
        Duration::from_secs(10),
        1024 * 1024,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let value: Value = serde_json::from_slice(&observed.stdout).unwrap();
    assert!(!value["packets"].as_array().unwrap().is_empty());
    value["packets"].clone()
}

fn artist(observed: &Value) -> &Value {
    tag(&observed["format"], "artist").unwrap()
}

fn tag<'a>(row: &'a Value, name: &str) -> Option<&'a Value> {
    row["tags"]
        .as_object()?
        .iter()
        .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value))
}
