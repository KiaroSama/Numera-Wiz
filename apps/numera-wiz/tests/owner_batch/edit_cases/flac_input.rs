//! Observe original FLAC, then verify requested sample and channel order in the output.
use super::*;

async fn ffmpeg(cli: &Cli, args: &[&str], bound: usize) -> Vec<u8> {
    nw_platform::process::run(
        &cli.components.join("ffmpeg"),
        &args.iter().copied().map(str::to_owned).collect::<Vec<_>>(),
        Duration::from_secs(30),
        bound,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn generate_native_flac(cli: &Cli, pcm: &Path, output: &Path, sample_fmt: &str, bits: &str) {
    ffmpeg(
        cli,
        &[
            "-v",
            "error",
            "-f",
            "s16le",
            "-ar",
            "48000",
            "-ch_layout",
            "5.1",
            "-i",
            pcm.to_str().unwrap(),
            "-c:a",
            "flac",
            "-sample_fmt",
            sample_fmt,
            "-bits_per_raw_sample",
            bits,
            "-threads:a",
            "1",
            "-f",
            "flac",
            output.to_str().unwrap(),
        ],
        4096,
    )
    .await;
}

pub(super) async fn exercise(
    cli: &Cli,
    owner_scope: &str,
    directory: &Path,
    pcm: &Path,
    samples: &[u8],
) -> Value {
    let source = directory.join("نمونه-اصلی.flac");
    let wrapped = directory.join("flac-with-decoy.mka");
    let high_precision = directory.join("source-24bit.flac");
    generate_native_flac(cli, pcm, &source, "s16", "16").await;
    generate_native_flac(cli, pcm, &high_precision, "s32", "24").await;
    ffmpeg(
        cli,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=937:sample_rate=48000:duration=1",
            "-i",
            source.to_str().unwrap(),
            "-map",
            "0:a:0",
            "-map",
            "1:a:0",
            "-c:a:0",
            "pcm_s16le",
            "-c:a:1",
            "copy",
            "-f",
            "matroska",
            wrapped.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let observed = fixture::probe(&cli.components, &wrapped).await;
    assert_eq!(observed["streams"][0]["codec_name"], "pcm_s16le");
    assert_eq!(observed["streams"][1]["codec_name"], "flac");
    let pieces = [
        (120, 2560, false),
        (5700, 9801, true),
        (14953, 15000, false),
    ];
    let (frames, partial) = samples.as_chunks::<12>();
    assert!(partial.is_empty());
    let expected = frames[120..2560]
        .iter()
        .chain(frames[5700..9801].iter().rev())
        .chain(&frames[14953..15000])
        .flat_map(|frame| frame.iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(expected.len(), 6588 * 12);
    let pieces = pieces.map(|(start,end,reverse)| json!({"start_sample":start,"end_sample":end,"reverse":reverse,"tempo_hundredths":100}));
    accepted(cli, owner_scope, "flac-edit-profile", "access.profiles.put", json!({
        "name":"flac-editor","expected_revision":null,"enabled":true,"mode":"operate","owned_object_access":true,
        "allowed_command_ids":["access.replay_scope.create","assets.register","audio.edit"],
        "object_grants":[],"read_roots":[directory],"write_roots":[directory]
    })).await;
    let mut command = cli.command();
    command.args(["bridge", "--access-profile", "flac-editor"]);
    let mcp = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let sdk_scope = call!(mcp, "access.replay_scope.create", json!({}), json!({}));
    let document = directory.join("flac-edit.json");
    let mut results = Vec::new();
    for (label, original_path, index, ext, codec) in [
        ("native", &source, 0, "wav", "pcm_s16le"),
        ("wrapped", &wrapped, 1, "mka", "flac"),
    ] {
        let source_bytes = std::fs::read(original_path).unwrap();
        let source_probe = fixture::probe(&cli.components, original_path).await;
        let original = &source_probe["streams"][index];
        assert_eq!(original["sample_fmt"], "s16");
        assert_eq!(original["bits_per_raw_sample"], "16");
        let registered = call!(
            mcp,
            "assets.register",
            json!({"path":original_path}),
            json!({
                "replay_scope":sdk_scope["replay_scope"],"idempotency_key":format!("flac-source-{label}")
            })
        );
        let destination = directory.join(format!("from-{label}.{ext}"));
        let params = json!({"asset_id":registered["id"],"output":destination,"stream_index":index,"pieces":pieces});
        let review = call!(mcp, "audio.edit", params.clone(), json!({}));
        assert_eq!(review["audio_edit"]["source_samples"], 15000);
        assert_eq!(review["audio_edit"]["stream_index"], index);
        assert_eq!(review["audio_edit"]["sample_rate"], 48000);
        assert_eq!(review["audio_edit"]["channel_layout"], "5.1");
        assert_eq!(review["resolution"]["streams"][0]["codec"], codec);
        std::fs::write(&document, serde_json::to_vec(&params).unwrap()).unwrap();
        let (typed, code) = cli
            .human(&["media", "edit-audio", "--file", document.to_str().unwrap()])
            .await;
        assert_eq!(code, 0, "{typed}");
        assert_eq!(typed["result"]["hash"], review["hash"]);
        let canonical = cli.query("audio.edit", params).await;
        assert_eq!(canonical["hash"], review["hash"]);
        let job = accepted(
            cli,
            owner_scope,
            &format!("execute-flac-source-{label}"),
            "jobs.submit",
            json!({
                "plan_id":canonical["id"],"plan_hash":canonical["hash"]
            }),
        )
        .await;
        succeeded(cli, &job).await;
        let actual = ffmpeg(
            cli,
            &[
                "-v",
                "error",
                "-i",
                destination.to_str().unwrap(),
                "-map",
                "0:0",
                "-c:a",
                "pcm_s16le",
                "-f",
                "s16le",
                "pipe:1",
            ],
            128 * 1024,
        )
        .await;
        assert!(
            actual == expected,
            "FLAC input did not retain the requested samples and channel order"
        );
        let emitted = fixture::probe(&cli.components, &destination).await;
        assert_eq!(emitted["streams"].as_array().unwrap().len(), 1);
        assert_eq!(emitted["streams"][0]["sample_rate"], "48000");
        assert_eq!(emitted["streams"][0]["channel_layout"], "5.1");
        assert_eq!(emitted["streams"][0]["codec_name"], codec);
        assert_eq!(std::fs::read(original_path).unwrap(), source_bytes);
        results.push(json!({"input":label,"stream_index":index,"output_codec":codec,"job":job["job_id"],
            "source_frames":15000,"output_frames":6588,"exact_pcm_sha256":nw_domain::projects::hash(&actual)}));
    }
    mcp.cancel().await.unwrap();
    let source_probe = fixture::probe(&cli.components, &high_precision).await;
    assert_eq!(source_probe["streams"][0]["bits_per_raw_sample"], "24");
    let high = accepted(
        cli,
        owner_scope,
        "reject-high-precision-flac",
        "assets.register",
        json!({"path":high_precision}),
    )
    .await;
    let absent = directory.join("unqualified-flac.wav");
    let rejection = cli
        .raw(&nw_domain::commands::Request::query(
            "audio.edit",
            json!({
                "asset_id":high["id"],"output":absent,"stream_index":0,"pieces":pieces,
            }),
        ))
        .await;
    assert_eq!(
        rejection["error"]["code"], "AUDIO_EDIT_UNQUALIFIED",
        "{rejection}"
    );
    assert!(!absent.exists());
    json!({"ordered_edits":results,"higher_precision_rejected":true,"native_cli_and_mcp_match":true,"originals_unchanged":true})
}
