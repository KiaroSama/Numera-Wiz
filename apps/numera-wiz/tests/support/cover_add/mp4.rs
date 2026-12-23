//! Verify lossless MP4 cover addition, removal and replacement through typed commands.
use super::{
    COMMAND, Cli, Request, ServiceExt, TokioChildProcess, accepted, hash, packets, probe, run,
    succeeded,
};
use nw_domain::cover_edit::{REMOVE, REPLACE};
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) async fn original(components: &Path, path: &Path, audio: bool, timescale: &str) {
    let mut args = vec![
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x72:rate=30000/1001:duration=1",
    ];
    if audio {
        args.extend([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=340:sample_rate=48000:duration=1",
        ]);
    }
    args.extend([
        "-map",
        "0:v:0",
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-profile:v",
        "high",
        "-g",
        "15",
        "-bf",
        "2",
        "-threads:v",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
        "-metadata:s:v:0",
        "language=eng",
        "-metadata:s:v:0",
        "handler_name=Picture Original",
        "-disposition:0",
        "default",
        "-metadata",
        "title=آزمون Cover",
        "-metadata",
        "artist=Fixture artist",
        "-metadata",
        "comment=Retain these exact container tags",
        "-metadata",
        "date=2024",
        "-metadata",
        "creation_time=2024-01-02T03:04:05Z",
        "-video_track_timescale",
        timescale,
    ]);
    if audio {
        args.extend([
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-ac",
            "2",
            "-metadata:s:a:0",
            "language=fas",
            "-metadata:s:a:0",
            "handler_name=Sound Original",
            "-disposition:1",
            "default",
        ]);
    }
    args.extend(["-f", "mp4", path.to_str().unwrap()]);
    run(components, "ffmpeg", &args, 4096).await;
}

const PROFILE: &str = "mp4-cover-editor";

struct Picture {
    codec: &'static str,
    extension: &'static str,
    path: PathBuf,
    bytes: Vec<u8>,
    id: String,
}

async fn picture(components: &Path, path: &Path, codec: &str) -> Vec<u8> {
    let bytes = run(
        components,
        "ffmpeg",
        &[
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=32x32:rate=1",
            "-frames:v",
            "1",
            "-threads:v",
            "1",
            "-c:v",
            codec,
            "-f",
            "image2pipe",
            "pipe:1",
        ],
        64 * 1024,
    )
    .await;
    std::fs::write(path, &bytes).unwrap();
    bytes
}

fn strip_derived_rate(row: &Value) -> Value {
    let mut normalized = row.clone();
    if let Some(map) = normalized.as_object_mut() {
        map.remove("avg_frame_rate");
        map.remove("bit_rate");
    }
    normalized
}

async fn assert_output(
    components: &Path,
    output: &Path,
    original_probe: &Value,
    original_packets: &BTreeMap<u64, Vec<Value>>,
    cover: Option<&Picture>,
) {
    let result = probe(components, output).await;
    let rows = result["streams"].as_array().unwrap();
    let retained = original_probe["streams"].as_array().unwrap();
    let index = retained.len();
    assert_eq!(rows.len(), index + usize::from(cover.is_some()));
    let got: Vec<Value> = rows[..index].iter().map(strip_derived_rate).collect();
    let want: Vec<Value> = retained.iter().map(strip_derived_rate).collect();
    assert_eq!(got, want);
    assert_eq!(result["format"]["tags"], original_probe["format"]["tags"]);
    assert_eq!(result["chapters"], original_probe["chapters"]);
    let mut written = packets(components, output).await;
    if let Some(cover) = cover {
        let stream = &rows[index];
        assert_eq!(stream["codec_name"], cover.codec);
        assert_eq!(stream["disposition"]["attached_pic"], 1);
        assert!(
            stream["disposition"]
                .as_object()
                .unwrap()
                .iter()
                .all(|(name, flag)| name == "attached_pic" || flag.as_u64() == Some(0))
        );
        assert!(
            stream["tags"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
        let packet = written.remove(&(index as u64)).unwrap();
        assert_eq!(packet.len(), 1);
        let digest = hash(&cover.bytes);
        assert_eq!(packet[0]["data_hash"], format!("SHA256:{digest}"));
        let map = format!("0:{index}");
        let extracted = run(
            components,
            "ffmpeg",
            &[
                "-v",
                "error",
                "-nostdin",
                "-i",
                output.to_str().unwrap(),
                "-map",
                &map,
                "-c",
                "copy",
                "-f",
                "image2pipe",
                "pipe:1",
            ],
            64 * 1024,
        )
        .await;
        assert_eq!(extracted, cover.bytes);
    }
    assert_eq!(&written, original_packets);
}

fn assert_refused(reply: &Value, code: &str) {
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(reply["error"]["code"], code, "{reply}");
    assert!(reply["receipt_id"].is_null(), "{reply}");
    assert!(reply["result"].is_null(), "{reply}");
}

async fn assert_invalid_source(cli: &Cli, id: &str, index: usize, image_id: &str, output: &Path) {
    for command in [REMOVE, REPLACE] {
        let mut params = json!({"asset_id":id,"stream_index":index,"output":output});
        if command == REPLACE {
            params["image_asset_id"] = json!(image_id);
        }
        let reply = cli.raw(&Request::query(command, params)).await;
        assert_refused(&reply, "COVER_UNSUPPORTED");
        assert!(!output.exists());
    }
}

async fn assert_timed_and_multiple_refused(
    cli: &Cli,
    owner_scope: &str,
    original: &Path,
    image: &Picture,
    output: &Path,
) {
    let image_path = image.path.to_str().unwrap();
    let timed = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=32x32:rate=2:duration=1",
        "-map",
        "0:v:0",
        "-map",
        "1:v:0",
        "-c",
        "copy",
        "-c:v:1",
        "mjpeg",
        "-threads:v:1",
        "1",
        "-pix_fmt:v:1",
        "yuvj420p",
        "-disposition:v:1",
        "default",
    ];
    let multiple = [
        "-i",
        image_path,
        "-i",
        image_path,
        "-map",
        "0:v:0",
        "-map",
        "1:v:0",
        "-map",
        "2:v:0",
        "-c",
        "copy",
        "-disposition:v:1",
        "attached_pic",
        "-disposition:v:2",
        "attached_pic",
    ];
    for (name, args, count, attached, codec) in [
        ("timed-jpeg", timed.as_slice(), 2, 0, "mjpeg"),
        ("multiple-covers", multiple.as_slice(), 3, 1, image.codec),
    ] {
        let input = original.with_file_name(format!("{name}.mp4"));
        let mut argv = vec!["-v", "error", "-nostdin", "-i", original.to_str().unwrap()];
        argv.extend_from_slice(args);
        argv.extend([
            "-video_track_timescale",
            "30000",
            "-f",
            "mp4",
            input.to_str().unwrap(),
        ]);
        run(&cli.components, "ffmpeg", &argv, 4096).await;
        let measured = probe(&cli.components, &input).await;
        let streams = measured["streams"].as_array().unwrap();
        assert_eq!(streams.len(), count);
        assert_eq!(streams[0]["codec_name"], "h264");
        for stream in &streams[1..] {
            assert_eq!(stream["codec_name"], codec);
            assert_eq!(stream["disposition"]["attached_pic"], attached);
        }
        if attached == 0 {
            assert_eq!(packets(&cli.components, &input).await[&1].len(), 2);
        }
        let registered = accepted(
            cli,
            owner_scope,
            name,
            "assets.register",
            json!({"path":input}),
        )
        .await;
        assert_invalid_source(
            cli,
            registered["id"].as_str().unwrap(),
            count - 1,
            &image.id,
            output,
        )
        .await;
    }
}

fn fixture_box(bytes: &[u8], bounds: Range<usize>, name: &[u8; 4]) -> Range<usize> {
    let mut found = None;
    let mut start = bounds.start;
    while start < bounds.end {
        assert!(bounds.end - start >= 8);
        let size = u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap()) as usize;
        assert!((8..=bounds.end - start).contains(&size));
        let end = start + size;
        if &bytes[start + 4..start + 8] == name {
            assert!(found.replace(start..end).is_none());
        }
        start = end;
    }
    found.expect("Expected one box in the generated MP4 fixture")
}

async fn assert_unknown_cover_refused(
    cli: &Cli,
    owner_scope: &str,
    original: &Path,
    attached: &Path,
    index: usize,
    replacement: &Picture,
    output: &Path,
) {
    const UNKNOWN_IMAGE: &[u8] = b"\0\0\0\x14data\0\0\0\x7f\0\0\0\0unad";
    let mut bytes = std::fs::read(attached).unwrap();
    assert!(bytes.len() <= 64 * 1024);
    let mdat = fixture_box(&bytes, 0..bytes.len(), b"mdat");
    let moov = fixture_box(&bytes, 0..bytes.len(), b"moov");
    assert!(mdat.end <= moov.start);
    let udta = fixture_box(&bytes, moov.start + 8..moov.end, b"udta");
    let meta = fixture_box(&bytes, udta.start + 8..udta.end, b"meta");
    let ilst = fixture_box(&bytes, meta.start + 12..meta.end, b"ilst");
    let covr = fixture_box(&bytes, ilst.start + 8..ilst.end, b"covr");
    let data = fixture_box(&bytes, covr.start + 8..covr.end, b"data");
    assert_eq!(data, covr.start + 8..covr.end);

    let mut unreported = bytes.clone();
    let data_type = data.start + 8..data.start + 12;
    assert_eq!(&unreported[data_type.clone()], &[0, 0, 0, 14]);
    unreported[data_type].copy_from_slice(&[0, 0, 0, 127]);
    let unreported_path = original.with_file_name("unknown-only-cover.mp4");
    std::fs::write(&unreported_path, &unreported).unwrap();
    let original_probe = probe(&cli.components, original).await;
    let original_packets = packets(&cli.components, original).await;
    assert_output(
        &cli.components,
        &unreported_path,
        &original_probe,
        &original_packets,
        None,
    )
    .await;
    let unreported_asset = accepted(
        cli,
        owner_scope,
        "mp4-unknown-only-cover",
        "assets.register",
        json!({"path":unreported_path}),
    )
    .await;
    // Metadata follows the media data, so adding an item leaves the sample offsets intact.
    drop(bytes.splice(covr.end..covr.end, UNKNOWN_IMAGE.iter().copied()));
    for parent in [moov, udta, meta, ilst, covr] {
        let size = u32::try_from(parent.len() + UNKNOWN_IMAGE.len()).unwrap();
        bytes[parent.start..parent.start + 4].copy_from_slice(&size.to_be_bytes());
    }
    let hidden = attached.with_file_name("unknown-cover-item.mp4");
    std::fs::write(&hidden, &bytes).unwrap();
    let visible = probe(&cli.components, attached).await;
    let measured = probe(&cli.components, &hidden).await;
    assert_eq!(measured["streams"], visible["streams"]);
    assert_eq!(measured["format"]["tags"], visible["format"]["tags"]);
    assert_eq!(measured["streams"].as_array().unwrap().len(), index + 1);
    assert_eq!(measured["streams"][index]["disposition"]["attached_pic"], 1);
    assert_eq!(
        packets(&cli.components, &hidden).await,
        packets(&cli.components, attached).await
    );
    let asset = accepted(
        cli,
        owner_scope,
        "mp4-hidden-cover",
        "assets.register",
        json!({"path":hidden}),
    )
    .await;
    let before = cli.query("jobs.list", json!({"limit":16})).await;
    assert_invalid_source(
        cli,
        asset["id"].as_str().unwrap(),
        index,
        &replacement.id,
        output,
    )
    .await;
    let refused = cli
        .raw(&Request::query(
            COMMAND,
            json!({"asset_id":unreported_asset["id"],"image_asset_id":replacement.id,"output":output}),
        ))
        .await;
    assert_refused(&refused, "COVER_UNSUPPORTED");
    assert!(!output.exists());
    let after = cli.query("jobs.list", json!({"limit":16})).await;
    assert_eq!(after["items"], before["items"]);
    assert_eq!(std::fs::read(&hidden).unwrap(), bytes);
    assert_eq!(std::fs::read(&unreported_path).unwrap(), unreported);
}

async fn assert_stale_and_occupied_refused(
    cli: &Cli,
    owner_scope: &str,
    id: &str,
    index: usize,
    picture: &Picture,
    output: &Path,
) {
    let stale = output.with_extension(picture.extension);
    std::fs::write(&stale, &picture.bytes).unwrap();
    let registered = accepted(
        cli,
        owner_scope,
        "mp4-stale-image",
        "assets.register",
        json!({"path":stale}),
    )
    .await;
    let replacement = cli.query(REPLACE, json!({"asset_id":id,"stream_index":index,"image_asset_id":registered["id"],"output":output})).await;
    let mut changed = picture.bytes.clone();
    changed.push(0);
    std::fs::write(&stale, changed).unwrap();
    let reject = cli
        .mutation(
            owner_scope,
            "mp4-stale-replace",
            "jobs.submit",
            json!({"plan_id":replacement["id"],"plan_hash":replacement["hash"]}),
        )
        .await;
    assert_refused(&reject, "SOURCE_CHANGED");
    assert!(!output.exists());

    let params = json!({"asset_id":id,"stream_index":index,"output":output});
    let plan = cli.query(REMOVE, params.clone()).await;
    let sentinel = b"Keep the existing MP4 destination bytes";
    std::fs::write(output, sentinel).unwrap();
    assert_refused(
        &cli.raw(&Request::query(REMOVE, params)).await,
        "OUTPUT_COLLISION",
    );
    let reject = cli
        .mutation(
            owner_scope,
            "mp4-occupied-remove",
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
    assert_refused(&reject, "OUTPUT_COLLISION");
    assert_eq!(std::fs::read(output).unwrap(), sentinel);
}

pub(crate) async fn journey(parent: &Path) -> Value {
    let components = PathBuf::from(std::env::var_os("NW_CAPTION_COMPONENTS").unwrap());
    let root = parent.join("mp4-cover-add");
    std::fs::create_dir(&root).unwrap();
    let cli = Cli {
        data: root.join("state"),
        components,
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await;
    let owner_scope = scope["replay_scope"].as_str().unwrap();
    accepted(&cli, owner_scope, "mp4-cover-profile", "access.profiles.put", json!({
        "name":PROFILE,"expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,
        "allowed_command_ids":["access.replay_scope.create","assets.register",COMMAND,REMOVE,REPLACE,"jobs.submit","jobs.inspect"],
        "object_grants":[],"read_roots":[root],"write_roots":[root]
    })).await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", PROFILE]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let scoped_replay = scope["replay_scope"].as_str().unwrap();
    let mut pictures = Vec::new();
    for (codec, extension) in [("png", "png"), ("mjpeg", "jpg")] {
        let path = root.join(format!("جلد.{extension}"));
        let bytes = picture(&cli.components, &path, codec).await;
        let registered = call!(
            mcp,
            "assets.register",
            json!({"path":path}),
            json!({"replay_scope":scoped_replay,"idempotency_key":format!("mp4-cover-image-{extension}")})
        );
        pictures.push(Picture {
            codec,
            extension,
            path,
            bytes,
            id: registered["id"].as_str().unwrap().to_owned(),
        });
    }
    let [png, jpeg] = pictures.as_slice() else {
        unreachable!()
    };
    let mut cases = Vec::new();
    for (cover, replacement, audio, clock) in
        [(png, jpeg, true, "1000"), (jpeg, png, false, "30000")]
    {
        let extension = cover.extension;
        let source = root.join(format!("آغاز-{extension}.mp4"));
        original(&cli.components, &source, audio, clock).await;
        let original_bytes = std::fs::read(&source).unwrap();
        let original_probe = probe(&cli.components, &source).await;
        let original_packets = packets(&cli.components, &source).await;
        assert_eq!(
            original_probe["streams"][0]["time_base"],
            format!("1/{clock}")
        );
        assert!(
            original_packets[&0]
                .iter()
                .any(|row| row["dts"].as_i64().is_some_and(|ticks| ticks < 0))
        );
        assert!(
            original_packets[&0]
                .windows(2)
                .any(|pair| pair[0]["pts"].as_i64().unwrap() > pair[1]["pts"].as_i64().unwrap())
        );
        if audio {
            assert!(original_packets[&1].iter().any(|row| {
                row["side_data_list"].as_array().is_some_and(|values| {
                    values.iter().any(|item| {
                        item["side_data_type"] == "Skip Samples" && item["skip_samples"] == 1024
                    })
                })
            }));
        }
        let digest = hash(&cover.bytes);
        let primary = call!(
            mcp,
            "assets.register",
            json!({"path":source}),
            json!({"replay_scope":scoped_replay,"idempotency_key":format!("mp4-cover-source-{extension}")})
        );
        let id = primary["id"].as_str().unwrap();
        let dest = root.join(format!("attached-{extension}.mp4"));
        let params = json!({"asset_id":id,"image_asset_id":cover.id,"output":dest});
        let sdk = call!(mcp, COMMAND, params, json!({}));
        let (typed, code) = cli
            .human(&[
                "media",
                "add-cover",
                "--asset",
                id,
                "--image",
                &cover.id,
                "--out",
                dest.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{typed}");
        let review = &typed["result"];
        assert_eq!(review["hash"], sdk["hash"]);
        assert_eq!(review["cover_add"], sdk["cover_add"]);
        let index = 1 + usize::from(audio);
        assert_eq!(
            review["cover_add"]["output_index"].as_u64(),
            Some(index as u64)
        );
        assert_eq!(review["cover_add"]["image_sha256"], digest);
        assert!(review["cover_add"].get("filename").is_none());
        assert!(review["cover_add"].get("mime_type").is_none());
        assert!(!dest.exists());
        let job = accepted(
            &cli,
            owner_scope,
            &format!("mp4-attach-{extension}"),
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        assert_output(
            &cli.components,
            &dest,
            &original_probe,
            &original_packets,
            Some(cover),
        )
        .await;
        let attached_bytes = std::fs::read(&dest).unwrap();
        let with_cover = call!(
            mcp,
            "assets.register",
            json!({"path":dest}),
            json!({"replay_scope":scoped_replay,"idempotency_key":format!("mp4-result-{extension}")})
        );
        let with_cover = with_cover["id"].as_str().unwrap();
        let second = root.join(format!("duplicate-{extension}.mp4"));
        let rejected = cli
            .raw(&Request::query(
                COMMAND,
                json!({"asset_id":with_cover,"image_asset_id":cover.id,"output":second}),
            ))
            .await;
        assert_refused(&rejected, "COVER_UNSUPPORTED");
        assert!(!second.exists());
        assert_invalid_source(&cli, with_cover, 0, &replacement.id, &second).await;
        assert_invalid_source(&cli, id, index, &replacement.id, &second).await;

        let mut edits = Vec::new();
        let index_text = index.to_string();
        for (command, verb, operation) in [
            (REMOVE, "remove-cover", "remove"),
            (REPLACE, "replace-cover", "replace"),
        ] {
            let output = root.join(format!("{operation}-{extension}.mp4"));
            let mut params = json!({"asset_id":with_cover,"stream_index":index,"output":output});
            let mut arguments = vec![
                "--access-profile",
                PROFILE,
                "media",
                verb,
                "--asset",
                with_cover,
                "--stream-index",
                &index_text,
                "--out",
                output.to_str().unwrap(),
            ];
            let replace = command == REPLACE;
            if replace {
                params["image_asset_id"] = json!(replacement.id);
                arguments.extend(["--image", replacement.id.as_str()]);
            }
            let sdk = call!(mcp, command, params, json!({}));
            let (typed, code) = cli.human(&arguments).await;
            assert_eq!(code, 0, "{typed}");
            let review = &typed["result"];
            assert_eq!(review["hash"], sdk["hash"]);
            assert_eq!(review["resolution"], sdk["resolution"]);
            let edit = &review["cover_edit"];
            assert_eq!(edit, &sdk["cover_edit"]);
            assert_eq!(edit["operation"], operation);
            assert_eq!(edit["stream_index"].as_u64(), Some(index as u64));
            let removed = &review["resolution"]["outcomes"][index];
            assert_eq!(removed["source_index"].as_u64(), Some(index as u64));
            assert_eq!(removed.get("output_index"), Some(&Value::Null));
            let replacement_digest = replace.then(|| hash(&replacement.bytes));
            if let Some(digest) = &replacement_digest {
                let new = &edit["replacement"];
                assert_eq!(new["image_asset_id"], replacement.id);
                assert_eq!(new["image_sha256"].as_str(), Some(digest.as_str()));
                assert_eq!(new["output_index"].as_u64(), Some(index as u64));
                assert_eq!(
                    new["format"],
                    if replacement.codec == "png" {
                        "png"
                    } else {
                        "jpeg"
                    }
                );
                assert!(new.get("filename").is_none());
                assert!(new.get("mime_type").is_none());
            } else {
                assert!(edit.get("replacement").is_none());
            }
            assert!(!output.exists());
            let key = format!("mp4-{operation}-{extension}");
            let (submit, code) = cli
                .human(&[
                    "--access-profile",
                    PROFILE,
                    "jobs",
                    "submit",
                    "--plan",
                    review["id"].as_str().unwrap(),
                    "--plan-hash",
                    review["hash"].as_str().unwrap(),
                    "--replay-scope",
                    scoped_replay,
                    "--idempotency-key",
                    &key,
                ])
                .await;
            assert_eq!(code, 0, "{submit}");
            assert_eq!(submit["ok"], true, "{submit}");
            assert!(submit["receipt_id"].is_string());
            let job_id = submit["result"]["job_id"].as_str().unwrap();
            let (completed, code) = cli
                .human(&[
                    "--access-profile",
                    PROFILE,
                    "jobs",
                    "wait",
                    job_id,
                    "--timeout-seconds",
                    "30",
                ])
                .await;
            assert_eq!(code, 0, "{completed}");
            assert_eq!(completed["result"]["state"], "succeeded", "{completed}");
            assert_output(
                &cli.components,
                &output,
                &original_probe,
                &original_packets,
                replace.then_some(replacement),
            )
            .await;
            edits.push(json!({
                "operation":operation,"selected_stream":index,"replacement_sha256":replacement_digest,
                "plan_sha256":review["hash"],"job":job_id,"submission_receipt":submit["receipt_id"],
                "original_packet_records_exact":true,"original_stream_records_exact":true,"tags_and_chapters_exact":true
            }));
        }
        if audio {
            assert_unknown_cover_refused(
                &cli,
                owner_scope,
                &source,
                &dest,
                index,
                replacement,
                &second,
            )
            .await;
            assert_stale_and_occupied_refused(
                &cli,
                owner_scope,
                with_cover,
                index,
                replacement,
                &root.join("occupied-output.mp4"),
            )
            .await;
        } else {
            assert_timed_and_multiple_refused(&cli, owner_scope, &source, replacement, &second)
                .await;
        }
        assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
        assert_eq!(std::fs::read(&dest).unwrap(), attached_bytes);
        assert_eq!(std::fs::read(&cover.path).unwrap(), cover.bytes);
        assert_eq!(std::fs::read(&replacement.path).unwrap(), replacement.bytes);
        cases.push(json!({"cover":extension,"output_stream":index,"image_sha256":digest,"video_timescale":clock,
            "original_packet_records_exact":true,"original_stream_records_exact":true,"tags_exact":true,"job":job["job_id"],"edits":edits}));
    }
    mcp.cancel().await.unwrap();
    json!({"cases":cases,"duplicate_refused":true,"wrong_stream_no_cover_timed_multiple_stale_occupied_refused":true,"extra_cover_item_hidden_from_ffprobe_refused":true,"add_refuses_unreported_original_cover":true,"scoped_mcp_and_cli_match":true})
}
