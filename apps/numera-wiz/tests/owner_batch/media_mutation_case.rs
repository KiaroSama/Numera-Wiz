//! Verify track append, exact cuts, replacement and normalized outputs.
use super::*;

use super::{
    explicit_case::ExplicitEvidence, http_case::HttpEvidence, intake_case::PreparedIntake,
};

pub(super) struct EditEvidence {
    pub(super) append_job: Value,
    pub(super) font_append: Value,
    pub(super) standalone_subrip: Value,
    pub(super) cut_job: Value,
    pub(super) accurate_job: Value,
    pub(super) split_batch: Value,
    pub(super) replace_job: Value,
    pub(super) strip_job: Value,
    pub(super) normalized_job: Value,
    pub(super) independently_measured: Vec<Value>,
}

async fn require_succeeded(cli: &Cli, job: &Value) {
    let terminal = cli.completed(job["job_id"].as_str().unwrap()).await;
    assert_eq!(terminal["state"], "succeeded", "{terminal}");
}

async fn assert_pcm_frequency(media: &fixture::Media, file: &Path, index: u64, hz: usize) {
    let result = nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &[
            "-hide_banner".into(),
            "-nostdin".into(),
            "-v".into(),
            "error".into(),
            "-i".into(),
            file.to_str().unwrap().into(),
            "-map".into(),
            format!("0:{index}"),
            "-c:a".into(),
            "pcm_s16le".into(),
            "-f".into(),
            "s16le".into(),
            "pipe:1".into(),
        ],
        Duration::from_secs(15),
        512 * 1024,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let (pcm, trailing) = result.stdout.as_chunks::<2>();
    assert!(trailing.is_empty());
    let samples: Vec<_> = pcm.iter().copied().map(i16::from_le_bytes).collect();
    assert_eq!(samples.len(), 5 * 48_000);
    let positive_crossings = samples
        .windows(2)
        .filter(|pair| pair[0] <= 0 && pair[1] > 0)
        .count();
    assert!(
        positive_crossings.abs_diff(hz * 5) <= 5,
        "Unexpected tone in stream {index}"
    );
}

pub(super) async fn run(
    media: &fixture::Media,
    intake: &PreparedIntake,
    explicit: &ExplicitEvidence,
    http_case: &HttpEvidence,
) -> EditEvidence {
    let PreparedIntake {
        cli,
        stdio,
        sdk_scope,
        sdk_assets,
        ..
    } = intake;
    let HttpEvidence {
        http, http_scope, ..
    } = http_case;

    let original_packets = &explicit.original_packets;
    let append_audio = media.directory.path().join("append-external-audio.mkv");
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            media.source.to_str().unwrap(),
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=530:sample_rate=48000:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1140:sample_rate=48000:duration=1",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-c:v",
            "copy",
            "-c:a",
            "pcm_s16le",
            append_audio.to_str().unwrap(),
        ]
        .map(str::to_owned),
        Duration::from_secs(15),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let addition_packets = packets(&media.bin, &append_audio).await;
    for index in [1, 2] {
        assert_ne!(addition_packets[&index], original_packets[&index]);
    }
    let append_captions = media.directory.path().join("زیرنویس-append.srt");
    std::fs::write(&append_captions, subrip_case::PERSIAN_CUES).unwrap();
    let append_translation = media.directory.path().join("append-translation.srt");
    std::fs::write(
        &append_translation,
        "1\n00:00:00,250 --> 00:00:00,875\nEnglish translation\n",
    )
    .unwrap();
    let mut added_assets = Vec::new();
    for (ordinal, file) in [&append_audio, &append_captions, &append_translation]
        .into_iter()
        .enumerate()
    {
        added_assets.push(call!(
            stdio,
            "assets.register",
            json!({"path":file}),
            json!({"replay_scope":sdk_scope,"idempotency_key":format!("append-file-{ordinal}")})
        ));
    }
    let appended = media.directory.path().join("append-verified.mkv");
    let append_request = json!({"target":sdk_assets[0]["id"],"output":appended,"conversion":"forbid",
    "additions":[
        {"asset_id":added_assets[0]["id"],"selector":{"kind":"explicit","tracks":[
            {"stream_index":1,"language":"eng","title":"External one","disposition":[]},
            {"stream_index":2,"language":"fas","title":"صدای دوم","disposition":["comment"]}]}},
        {"asset_id":added_assets[1]["id"],"selector":{"kind":"explicit","tracks":[
            {"stream_index":0,"language":"fas","title":"زیرنویس","disposition":[]}]}},
        {"asset_id":added_assets[2]["id"],"selector":{"kind":"explicit","tracks":[
            {"stream_index":0,"language":"eng","title":"English","disposition":["forced"]}]}}
    ]});
    let append_document = media.directory.path().join("append-tracks.json");
    std::fs::write(
        &append_document,
        serde_json::to_vec(&append_request).unwrap(),
    )
    .unwrap();
    let (cli_append, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "streams",
            "add",
            "--file",
            append_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{cli_append}");
    let stdio_append = call!(stdio, "streams.add", append_request.clone(), json!({}));
    let http_append = call!(http, "streams.add", append_request.clone(), json!({}));
    assert_eq!(cli_append["result"]["hash"], stdio_append["hash"]);
    assert_eq!(http_append["hash"], stdio_append["hash"]);
    assert_eq!(http_append["added_tracks"], stdio_append["added_tracks"]);
    assert_eq!(http_append["added_tracks"][0]["first_output_index"], 3);
    assert_eq!(http_append["added_tracks"][1]["first_output_index"], 5);
    assert_eq!(http_append["added_tracks"][2]["first_output_index"], 6);
    let mut forbidden = append_request.clone();
    forbidden["additions"][0]["selector"]["tracks"][0]["stream_index"] = json!(0);
    let refused = sdk!(http, "streams.add", forbidden, json!({}));
    assert_eq!(refused["error"]["code"], "INVALID_TRACK_ADDITION");
    let unqualified = media.directory.path().join("append-refused.mp4");
    let mut forbidden_container = append_request;
    forbidden_container["output"] = json!(unqualified);
    let refused = sdk!(http, "streams.add", forbidden_container, json!({}));
    assert_eq!(refused["error"]["code"], "INCOMPATIBLE_PRESERVATION");
    assert!(!unqualified.exists());
    assert!(!appended.exists());
    let append_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":http_append["id"],"plan_hash":http_append["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"append-verified"})
    );
    require_succeeded(cli, &append_job).await;
    let appended_probe = fixture::probe(&media.bin, &appended).await;
    assert_eq!(appended_probe["streams"].as_array().unwrap().len(), 7);
    assert_eq!(
        appended_probe["streams"][3]["tags"]["title"],
        "External one"
    );
    assert_eq!(appended_probe["streams"][4]["tags"]["title"], "صدای دوم");
    assert_eq!(appended_probe["streams"][4]["disposition"]["comment"], 1);
    assert_eq!(appended_probe["streams"][5]["tags"]["language"], "fas");
    assert_eq!(appended_probe["streams"][5]["tags"]["title"], "زیرنویس");
    assert_eq!(appended_probe["streams"][6]["tags"]["title"], "English");
    assert_eq!(appended_probe["streams"][6]["disposition"]["forced"], 1);
    let appended_packets = packets(&media.bin, &appended).await;
    let subrip = packets(&media.bin, &append_captions).await;
    let translation = packets(&media.bin, &append_translation).await;
    for (output, (original, index)) in [
        (original_packets, 0u64),
        (original_packets, 1),
        (original_packets, 2),
        (&addition_packets, 1),
        (&addition_packets, 2),
        (&subrip, 0),
        (&translation, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut expected = original[&index].clone();
        for packet in &mut expected {
            packet["stream_index"] = json!(output);
        }
        assert_eq!(appended_packets[&(output as u64)], expected);
    }

    let standalone_subrip = subrip_case::verify(media, intake, http_case, &appended).await;
    iso_track_addition::verify(media.directory.path(), &append_captions).await;
    let font_append = font_track_addition::verify(
        media.directory.path(),
        &media.source,
        &append_audio,
        &append_captions,
    )
    .await;

    let gop_source = media.directory.path().join("cut-keyframe-grid.mkv");
    let mut gop_args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=96x64:rate=8:duration=2",
        "-c:v",
        "ffv1",
        "-g",
        "4",
        "-f",
        "matroska",
    ]
    .map(str::to_owned)
    .to_vec();
    gop_args.push(gop_source.to_str().unwrap().into());
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &gop_args,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let cut_source = call!(
        stdio,
        "assets.register",
        json!({"path":gop_source}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"register-cut-grid"})
    );
    let cut_output = media.directory.path().join("verified-packet-cut.mkv");
    let cut = json!({"asset_id":cut_source["id"], "output":cut_output, "chapters":"drop",
        "range":{"start":{"num":"1","den":"2"},"end":{"num":"3","den":"2"}}});
    let mut mid_gop = cut.clone();
    mid_gop["range"]["start"] = json!({"num":"3","den":"4"});
    let rejected_cut = sdk!(http, "media.cut", mid_gop, json!({}));
    assert_eq!(rejected_cut["error"]["code"], "COPY_BOUNDARY_UNQUALIFIED");
    assert!(!cut_output.exists());
    let (typed_cut, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "media",
            "cut",
            "--asset",
            cut_source["id"].as_str().unwrap(),
            "--start",
            "1/2",
            "--end",
            "3/2",
            "--out",
            cut_output.to_str().unwrap(),
            "--drop-chapters",
        ])
        .await;
    assert_eq!(code, 0, "{typed_cut}");
    let stdio_cut = call!(stdio, "media.cut", cut.clone(), json!({}));
    let http_cut = call!(http, "media.cut", cut.clone(), json!({}));
    assert_eq!(http_cut["packet_cut"], cut["range"]);
    assert_eq!(typed_cut["result"]["hash"], stdio_cut["hash"]);
    assert_eq!(stdio_cut["hash"], http_cut["hash"]);
    let cut_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":http_cut["id"],"plan_hash":http_cut["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"keyframe-copy-cut"})
    );
    require_succeeded(cli, &cut_job).await;
    let source_packets = packets(&media.bin, &gop_source).await;
    let cut_packets = packets(&media.bin, &cut_output).await;
    let expected_cut: Vec<_> = source_packets[&0]
        .iter()
        .filter(|packet| (500..1500).contains(&packet["pts"].as_i64().unwrap()))
        .cloned()
        .collect();
    assert_eq!(expected_cut.len(), 8);
    assert_eq!(cut_packets[&0], expected_cut);

    let accurate_output = media.directory.path().join("accurate-picture-cut.mkv");
    let accurate = json!({
        "asset_id":cut_source["id"],"output":accurate_output,"chapters":"drop",
        "strategy":"accurate","picture":{"stream_index":0,"audio":"drop"},
        "range":{"start":{"num":"3","den":"4"},"end":{"num":"5","den":"4"}}
    });
    let accurate_http = call!(http, "media.cut", accurate.clone(), json!({}));
    let accurate_stdio = call!(stdio, "media.cut", accurate.clone(), json!({}));
    let old_retime = call!(
        http,
        "media.retime",
        json!({"asset_id":cut_source["id"],"output":accurate_output,"range":accurate["range"],
            "video_stream":0,"tempo_hundredths":100,"reverse":false,"audio":"drop"}),
        json!({})
    );
    let (typed_accurate, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "media",
            "cut",
            "--asset",
            cut_source["id"].as_str().unwrap(),
            "--start",
            "3/4",
            "--end",
            "5/4",
            "--out",
            accurate_output.to_str().unwrap(),
            "--strategy",
            "accurate",
            "--video-stream",
            "0",
            "--drop-audio",
            "--drop-chapters",
        ])
        .await;
    assert_eq!(code, 0, "{typed_accurate}");
    assert_eq!(accurate_http["hash"], accurate_stdio["hash"]);
    assert_eq!(accurate_http["hash"], typed_accurate["result"]["hash"]);
    assert_eq!(accurate_http["hash"], old_retime["hash"]);
    assert!(accurate_http["packet_cut"].is_null());
    assert_eq!(
        accurate_http["video_retime"]["input_clock_ms"],
        json!([750, 875, 1000, 1125])
    );
    let mut mid_frame = accurate.clone();
    mid_frame["range"]["start"] = json!({"num":"4","den":"5"});
    let rejected_accurate = sdk!(http, "media.cut", mid_frame, json!({}));
    assert_eq!(rejected_accurate["error"]["code"], "INVALID_TIME");
    assert!(!accurate_output.exists());

    let accurate_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":accurate_http["id"],"plan_hash":accurate_http["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"decoded-exact-cut"})
    );
    succeeded(cli, &accurate_job).await;
    let output_pts: Vec<_> = packets(&media.bin, &accurate_output).await[&0]
        .iter()
        .map(|packet| packet["pts"].as_i64().unwrap())
        .collect();
    assert_eq!(output_pts, [0, 125, 250, 375]);
    let raw_decode = |path: &Path| {
        [
            "-v",
            "error",
            "-i",
            path.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned)
    };
    let mut decoded = Vec::new();
    for path in [&gop_source, &accurate_output] {
        decoded.push(
            nw_platform::process::run(
                &media.bin.join("ffmpeg"),
                &raw_decode(path),
                Duration::from_secs(30),
                256 * 1024,
                CancellationToken::new(),
            )
            .await
            .unwrap()
            .stdout,
        );
    }
    let frame_bytes = 96 * 64 * 3 / 2;
    assert_eq!(decoded[0].len(), 16 * frame_bytes);
    assert_eq!(
        decoded[1].as_slice(),
        &decoded[0][6 * frame_bytes..10 * frame_bytes]
    );

    let existing_alias = media.directory.path().join("original-cut-hard-link.mkv");
    let original_bytes = std::fs::read(&gop_source).unwrap();
    std::fs::hard_link(&gop_source, &existing_alias).unwrap();
    let mut alias_cut = accurate;
    alias_cut["output"] = json!(existing_alias);
    let refused = sdk!(http, "media.cut", alias_cut, json!({}));
    assert_eq!(refused["error"]["code"], "OUTPUT_COLLISION");
    assert_eq!(std::fs::read(&existing_alias).unwrap(), original_bytes);
    assert_eq!(std::fs::read(&gop_source).unwrap(), original_bytes);

    let split_outputs = [
        media.directory.path().join("split-اول.mkv"),
        media.directory.path().join("split-دوم.mkv"),
    ];
    let split = json!({"asset_id":cut_source["id"],"chapters":"drop","outputs":[
        {"output":split_outputs[0],"range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}}},
        {"output":split_outputs[1],"range":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}}}
    ]});
    let keep_from_removed = json!({
        "asset_id":cut_source["id"],"chapters":"drop",
        "removed_ranges":{
            "window":{"start":{"num":"0","den":"1"}, "end":{"num":"2","den":"1"}},
            "ranges":[
                {"start":{"num":"3","den":"4"}, "end":{"num":"1","den":"1"}},
                {"start":{"num":"1","den":"2"}, "end":{"num":"7","den":"8"}}
            ],
            "destinations":split_outputs
        }
    });
    let mut explicit_keeps = split.clone();
    explicit_keeps["outputs"][0]["range"]["end"] = json!({"num":"1","den":"2"});
    let legacy_result = call!(http, "media.split_plan", explicit_keeps, json!({}));
    let remove_result = call!(
        http,
        "media.split_plan",
        keep_from_removed.clone(),
        json!({})
    );
    assert_eq!(remove_result["hash"], legacy_result["hash"]);
    assert_eq!(
        remove_result["items"][0]["packet_cut"]["end"],
        json!({"num":"1","den":"2"})
    );
    let mut remove_entire_source = keep_from_removed;
    remove_entire_source["removed_ranges"]["ranges"] =
        json!([remove_entire_source["removed_ranges"]["window"]]);
    let no_keep = sdk!(http, "media.split_plan", remove_entire_source, json!({}));
    assert_eq!(no_keep["error"]["code"], "NO_KEEP_INTERVALS");
    assert!(split_outputs.iter().all(|path| !path.exists()));

    let mut rejected_split = split.clone();
    rejected_split["outputs"][1]["range"]["start"] = json!({"num":"5","den":"4"});
    let rejected = call!(http, "media.split_plan", rejected_split, json!({}));
    assert_eq!(
        rejected["items"][1]["error"]["code"],
        "COPY_BOUNDARY_UNQUALIFIED"
    );
    assert_eq!(
        sdk!(
            http,
            "batches.submit",
            json!({"plan_id":rejected["id"],"plan_hash":rejected["hash"]}),
            json!({"replay_scope":http_scope,"idempotency_key":"reject-unqualified-packet-split"})
        )["error"]["code"],
        "BATCH_REJECTED",
    );
    assert!(split_outputs.iter().all(|path| !path.exists()));
    let split_document = media.directory.path().join("packet-split.json");
    std::fs::write(&split_document, serde_json::to_vec(&split).unwrap()).unwrap();
    let (typed_split, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "media",
            "split",
            "--file",
            split_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{typed_split}");
    let stdio_split = call!(stdio, "media.split_plan", split.clone(), json!({}));
    let http_split = call!(http, "media.split_plan", split.clone(), json!({}));
    assert_eq!(typed_split["result"]["hash"], stdio_split["hash"]);
    assert_eq!(stdio_split["hash"], http_split["hash"]);
    for index in 0..split_outputs.len() {
        assert_eq!(
            http_split["items"][index]["packet_cut"],
            split["outputs"][index]["range"]
        );
    }
    let split_batch = call!(
        http,
        "batches.submit",
        json!({"plan_id":http_split["id"],"plan_hash":http_split["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"verified-original-clock-split"})
    );
    let split_result = finished!(http, split_batch["batch_id"]);
    assert_eq!(split_result["succeeded"], 2, "{split_result}");
    for (index, path) in split_outputs.iter().enumerate() {
        let start = i64::try_from(index).unwrap() * 1000;
        let expected: Vec<_> = source_packets[&0]
            .iter()
            .filter(|packet| (start..start + 1000).contains(&packet["pts"].as_i64().unwrap()))
            .cloned()
            .collect();
        assert_eq!(expected.len(), 8);
        assert_eq!(packets(&media.bin, path).await[&0], expected);
    }

    let replacement_output = media.directory.path().join("track-replacement.mkv");
    let replacement = json!({"target":sdk_assets[0]["id"],"output":replacement_output,"conversion":"forbid",
    "metadata":"strip_global","remove":[{"kind":"type_ordinal","track_kind":"audio","ordinal":1}],
    "additions":[{"asset_id":added_assets[0]["id"],"selector":{"kind":"explicit","tracks":[
        {"stream_index":1,"title":"Alternate mix","language":"fas","disposition":[]}
    ]}}]});
    let replacement_document = media.directory.path().join("track-replacement.json");
    std::fs::write(
        &replacement_document,
        serde_json::to_vec(&replacement).unwrap(),
    )
    .unwrap();
    let (typed_replace, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "streams",
            "replace",
            "--file",
            replacement_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{typed_replace}");
    let stdio_replace = call!(stdio, "streams.replace", replacement.clone(), json!({}));
    let http_replace = call!(http, "streams.replace", replacement, json!({}));
    assert_eq!(typed_replace["result"]["hash"], stdio_replace["hash"]);
    assert_eq!(stdio_replace["hash"], http_replace["hash"]);
    assert!(http_replace["resolution"]["outcomes"][2]["output_index"].is_null());
    assert_eq!(http_replace["added_tracks"][0]["first_output_index"], 2);
    let replace_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":http_replace["id"],"plan_hash":http_replace["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"verified-track-replacement"})
    );
    require_succeeded(cli, &replace_job).await;
    let replacement_probe = fixture::probe(&media.bin, &replacement_output).await;
    assert!(replacement_probe["format"]["tags"]["title"].is_null());
    assert_eq!(replacement_probe["streams"].as_array().unwrap().len(), 3);
    assert_eq!(
        replacement_probe["streams"][2]["tags"]["title"],
        "Alternate mix"
    );
    assert_eq!(replacement_probe["streams"][2]["tags"]["language"], "fas");
    let replacement_packets = packets(&media.bin, &replacement_output).await;
    assert_eq!(replacement_packets[&0], original_packets[&0]);
    assert_eq!(replacement_packets[&1], original_packets[&1]);
    let mut expected_replacement = addition_packets[&1].clone();
    for packet in &mut expected_replacement {
        packet["stream_index"] = json!(2);
    }
    assert_eq!(replacement_packets[&2], expected_replacement);

    let strip_output = media.directory.path().join("metadata-only.mkv");
    let strip = call!(
        http,
        "streams.replace",
        json!({"target":sdk_assets[0]["id"],
        "output":strip_output,"conversion":"forbid","metadata":"strip_global"}),
        json!({})
    );
    assert_eq!(strip["resolution"]["action"], "remux");
    let strip_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":strip["id"],"plan_hash":strip["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"verified-metadata-only"})
    );
    require_succeeded(cli, &strip_job).await;
    assert!(fixture::probe(&media.bin, &strip_output).await["format"]["tags"]["title"].is_null());
    assert_eq!(packets(&media.bin, &strip_output).await, *original_packets);

    let normalize_source = media.directory.path().join("different-loudness.mkv");
    let mut sampled = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(str::to_owned)
        .to_vec();
    for input in [
        "testsrc2=size=64x48:rate=4:duration=5",
        "sine=frequency=440:sample_rate=48000:duration=5",
        "sine=frequency=950:sample_rate=48000:duration=5",
        "sine=frequency=650:sample_rate=48000:duration=5",
    ] {
        sampled.extend(["-f", "lavfi", "-i", input].map(str::to_owned));
    }
    sampled.extend(
        [
            "-filter_complex",
            "[2:a]volume=0.1[quiet]",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "[quiet]",
            "-map",
            "3:a",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            "-write_crc32",
            "0",
            "-f",
            "matroska",
        ]
        .map(str::to_owned),
    );
    sampled.push(normalize_source.to_str().unwrap().into());
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &sampled,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let writer = |probe: Value| {
        let tags = probe["format"]["tags"].as_object().unwrap();
        let (_, tag) = tags
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("encoder"))
            .unwrap();
        tag.as_str().unwrap().to_owned()
    };
    let generated = writer(fixture::probe(&media.bin, &normalize_source).await);
    assert!(generated.starts_with("Lavf") && generated.len() < 127);
    let mut expected_encoder = generated.clone();
    let digit = expected_encoder.pop().unwrap();
    assert!(digit.is_ascii_digit());
    expected_encoder.push(if digit == '0' { '1' } else { '0' });
    let mut source_bytes = std::fs::read(&normalize_source).unwrap();
    let length = [0x80 | u8::try_from(generated.len()).unwrap()];
    for field in [b"\x4d\x80".as_slice(), b"\x45\xa3\x87ENCODER\x44\x87"] {
        let needle = [field, &length, generated.as_bytes()].concat();
        let mut hits = source_bytes
            .windows(needle.len())
            .enumerate()
            .filter(|(_, value)| *value == needle.as_slice());
        let (start, _) = hits.next().unwrap();
        assert!(hits.next().is_none());
        let end = start + needle.len();
        source_bytes[end - generated.len()..end].copy_from_slice(expected_encoder.as_bytes());
    }
    std::fs::write(&normalize_source, source_bytes).unwrap();
    assert_eq!(
        writer(fixture::probe(&media.bin, &normalize_source).await),
        expected_encoder
    );
    let audio = call!(
        stdio,
        "assets.register",
        json!({"path":normalize_source}),
        json!({"replay_scope":sdk_scope,"idempotency_key":"distinct-normalization-tracks"})
    );
    let normalize_output = media.directory.path().join("normalized-independently.mkv");
    let normalize = json!({"asset_id":audio["id"],"output":normalize_output,
        "tracks":[{"stream_index":1},{"stream_index":2}]});
    let normalize_document = media.directory.path().join("normalize.json");
    std::fs::write(&normalize_document, serde_json::to_vec(&normalize).unwrap()).unwrap();
    let (typed_normalize, code) = cli
        .human(&[
            "--access-profile",
            "batch-operator",
            "media",
            "normalize",
            "--file",
            normalize_document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{typed_normalize}");
    let stdio_normalize = call!(stdio, "audio.normalize", normalize.clone(), json!({}));
    let http_normalize = call!(http, "audio.normalize", normalize, json!({}));
    assert_eq!(typed_normalize["result"]["hash"], stdio_normalize["hash"]);
    assert_eq!(stdio_normalize["hash"], http_normalize["hash"]);
    let measurements = http_normalize["audio_normalization"].as_array().unwrap();
    assert_eq!(measurements.len(), 2);
    let first_lufs = measurements[0]["measurement"]["integrated_centi_lufs"]
        .as_i64()
        .unwrap();
    let second_lufs = measurements[1]["measurement"]["integrated_centi_lufs"]
        .as_i64()
        .unwrap();
    assert!((first_lufs - second_lufs).abs() > 1500);
    let normalized_job = call!(
        http,
        "jobs.submit",
        json!({"plan_id":http_normalize["id"],"plan_hash":http_normalize["hash"]}),
        json!({"replay_scope":http_scope,"idempotency_key":"verified-independent-normalization"})
    );
    require_succeeded(cli, &normalized_job).await;
    assert_eq!(
        writer(fixture::probe(&media.bin, &normalize_output).await),
        expected_encoder
    );
    let input_packets = packets(&media.bin, &normalize_source).await;
    let output_packets = packets(&media.bin, &normalize_output).await;
    assert_eq!(input_packets[&0], output_packets[&0]);
    assert_eq!(input_packets[&3], output_packets[&3]);
    let mut independently_measured = Vec::new();
    for (index, frequency) in [(1, 440), (2, 950)] {
        assert_pcm_frequency(media, &normalize_output, index, frequency).await;
        let bytes = |packets: &[Value]| {
            packets
                .iter()
                .map(|packet| packet["size"].as_str().unwrap().parse::<u64>().unwrap())
                .sum::<u64>()
        };
        assert_eq!(
            bytes(&input_packets[&index]),
            bytes(&output_packets[&index])
        );
        let args = [
            "-hide_banner".into(),
            "-nostdin".into(),
            "-nostats".into(),
            "-v".into(),
            "info".into(),
            "-i".into(),
            normalize_output.to_str().unwrap().into(),
            "-map".into(),
            format!("0:{index}"),
            "-af".into(),
            "loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ];
        let result = nw_platform::process::run(
            &media.bin.join("ffmpeg"),
            &args,
            Duration::from_secs(20),
            4096,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let start = result.stderr_tail.rfind("\n{").unwrap() + 1;
        let end = result.stderr_tail.rfind("\n}").unwrap() + 2;
        let stats: Value = serde_json::from_str(&result.stderr_tail[start..end]).unwrap();
        let lufs = stats["input_i"].as_str().unwrap().parse::<f64>().unwrap();
        let peak = stats["input_tp"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((lufs + 16.0).abs() <= 0.4 && peak <= -1.5);
        independently_measured
            .push(json!({"stream":index,"integrated_lufs":lufs,"true_peak_dbtp":peak}));
    }
    EditEvidence {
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
    }
}
