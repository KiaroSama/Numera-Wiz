//! Hosted proof of the explicit CPU alternative and required-NVIDIA refusal.
use super::*;
use nw_domain::commands::Request;

const FRAME_BYTES: usize = 256 * 256 * 3 / 2;
const LUMA_BYTES: usize = 256 * 256;

async fn command(components: &Path, arguments: &[&str], limit: usize) -> Vec<u8> {
    let arguments = arguments
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<Vec<_>>();
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &arguments,
        Duration::from_secs(30),
        limit,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn decoded(components: &Path, input: &Path, filter: Option<&str>) -> Vec<u8> {
    let mut arguments = vec![
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-i",
        input.to_str().unwrap(),
    ];
    if let Some(filter) = filter {
        arguments.extend(["-vf", filter]);
    }
    arguments.extend([
        "-map",
        "0:v:0",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let output = command(components, &arguments, FRAME_BYTES * 6).await;
    assert_eq!(output.len(), FRAME_BYTES * 6);
    output
}

fn assert_composition(original: &[u8], reference: &[u8], actual: &[u8]) {
    let (original, original_tail) = original.as_chunks::<FRAME_BYTES>();
    let (reference, reference_tail) = reference.as_chunks::<FRAME_BYTES>();
    let (actual, actual_tail) = actual.as_chunks::<FRAME_BYTES>();
    assert!(original_tail.is_empty() && reference_tail.is_empty() && actual_tail.is_empty());
    assert_eq!([original.len(), reference.len(), actual.len()], [6; 3]);
    for (index, ((original, reference), actual)) in
        original.iter().zip(reference).zip(actual).enumerate()
    {
        let caption = (0..LUMA_BYTES)
            .filter(|&p| original[p].abs_diff(reference[p]) >= 32)
            .collect::<Vec<_>>();
        let error = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2))
            .sum::<u64>();
        assert!(
            error <= 32 * FRAME_BYTES as u64,
            "Frame {index} compression error"
        );
        if matches!(index, 1 | 2) {
            assert!(caption.len() >= 70, "Expected shaped cue in frame {index}");
            let close = caption
                .iter()
                .filter(|&&p| actual[p].abs_diff(reference[p]) <= 28)
                .count();
            assert!(close * 10 >= caption.len() * 9, "Caption geometry differs");
        } else {
            assert!(
                caption.is_empty(),
                "Unexpected reference cue outside its timed interval"
            );
            let stray = (0..LUMA_BYTES)
                .filter(|&pixel| actual[pixel].abs_diff(reference[pixel]) >= 32)
                .count();
            assert!(
                stray <= 12,
                "Visible off-cue luma changed in frame {index}: {stray} pixels"
            );
        }
    }
}

pub(super) async fn exercise(parent: &Path, components: &Path, cli: &Cli, scope: &str) {
    let directory = parent.join("fixed-h264-caption");
    std::fs::create_dir(&directory).unwrap();
    let source = directory.join("original.mkv");
    let cue = directory.join("captions.srt");
    let output = directory.join("cpu-caption.mkv");
    std::fs::write(
        &cue,
        "1
00:00:00,041 --> 00:00:00,124
سلام دنیا

",
    )
    .unwrap();
    command(
        components,
        &[
            "-v",
            "error",
            "-xerror",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=256x256:rate=24:duration=1",
            "-an",
            "-frames:v",
            "6",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-colorspace",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_range",
            "tv",
            "-preset",
            "ultrafast",
            "-vf",
            "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
            "-x264-params",
            "colorprim=bt709:transfer=bt709:colormatrix=bt709",
            "-fflags",
            "+bitexact",
            "-write_crc32",
            "0",
            source.to_str().unwrap(),
        ],
        4096,
    )
    .await;
    let mut bytes = std::fs::read(&source).unwrap();
    let tag = b"\x4d\x80\x84Lavf";
    let mut locations = bytes
        .windows(tag.len())
        .enumerate()
        .filter(|(_, row)| *row == tag);
    let (offset, _) = locations.next().unwrap();
    assert!(locations.next().is_none());
    bytes[offset + 3..offset + tag.len()].copy_from_slice(b"MkVx");
    std::fs::write(&source, bytes).unwrap();
    let probe = fixture::probe(components, &source).await;
    assert_eq!(probe["format"]["tags"]["encoder"], "MkVx");
    let original_sha = nw_domain::projects::hash(&std::fs::read(&source).unwrap());
    let cue_sha = nw_domain::projects::hash(&std::fs::read(&cue).unwrap());
    let original = accepted(
        cli,
        scope,
        "h264-caption-video",
        "assets.register",
        json!({"path":source}),
    )
    .await;
    let subtitle = accepted(
        cli,
        scope,
        "h264-caption-text",
        "assets.register",
        json!({"path":cue}),
    )
    .await;
    let request = json!({
        "asset_id":original["id"], "video_stream":0, "output":output,
        "subtitle":{"kind":"external","asset_id":subtitle["id"]}, "audio":{"kind":"none"},
        "color":{"kind":"preserve_sdr"}, "quality":"h264_cpu_crf18", "compute":{"mode":"cpu_only"},
    });
    let mut strict = request.clone();
    strict["quality"] = json!("h264_nvenc_cqp18");
    strict["compute"] = json!({
        "mode":"gpu_required","stages":["encode"],"profile":"h264_nvenc_cqp18",
        "device":"GPU-8932f937-d72c-4106-c12f-20bd9faed9f6",
    });
    let before = cli.query("jobs.list", json!({})).await;
    let mut unsupported = request.clone();
    unsupported["compute"] = json!({"mode":"auto"});
    let denied = cli
        .raw(&Request::query("subtitles.burn", unsupported))
        .await;
    assert_eq!(
        denied["error"]["code"], "GPU_PROFILE_UNSUPPORTED",
        "{denied}"
    );
    let refused = cli.raw(&Request::query("subtitles.burn", strict)).await;
    assert_eq!(
        refused["error"]["code"], "GPU_ROUTE_UNAVAILABLE",
        "{refused}"
    );
    let after = cli.query("jobs.list", json!({})).await;
    assert_eq!(after["items"], before["items"]);
    assert_eq!(after["total_count"], before["total_count"]);
    assert!(
        !output.exists(),
        "Strict refusal must never start a CPU fallback"
    );
    let review = cli.query("subtitles.burn", request.clone()).await;
    assert_eq!(review["subtitle_burn"]["quality"], "h264_cpu_crf18");
    let argv = review["argv_template"].as_array().unwrap();
    for flag in ["-reinit_filter:0", "-drop_changed:0"] {
        assert!(
            argv.windows(2)
                .any(|pair| pair[0] == flag && pair[1] == "0")
        );
    }
    assert!(argv.iter().any(|argument| argument == "-noautoscale"));
    assert!(
        argv.windows(2)
            .any(|pair| pair[0] == "-metadata" && pair[1] == "nwencod=MkVx")
    );
    let document = directory.join("cpu-caption.json");
    std::fs::write(&document, serde_json::to_vec(&request).unwrap()).unwrap();
    let (human, exit) = cli
        .human(&[
            "media",
            "burn-subtitles",
            "--file",
            document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{human}");
    assert_eq!(human["result"]["hash"], review["hash"]);
    let submitted = accepted(
        cli,
        scope,
        "h264-caption-accept",
        "jobs.submit",
        json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
    )
    .await;
    succeeded(cli, &submitted).await;
    assert_eq!(
        nw_domain::projects::hash(&std::fs::read(&source).unwrap()),
        original_sha
    );
    assert_eq!(
        nw_domain::projects::hash(&std::fs::read(&cue).unwrap()),
        cue_sha
    );
    let probe = fixture::probe(components, &output).await;
    let writers = probe["format"]["tags"]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(key, value)| key.eq_ignore_ascii_case("encoder").then_some(value))
        .collect::<Vec<_>>();
    assert!(matches!(writers.as_slice(), [writer] if *writer == "MkVx"));
    let stream = &probe["streams"][0];
    assert_eq!(probe["streams"].as_array().unwrap().len(), 1);
    assert_eq!(stream["codec_name"], "h264");
    assert_eq!(
        nw_domain::avc_export::H264Profile::from_probe(&stream["profile"]),
        Some(nw_domain::avc_export::H264Profile::High)
    );
    assert_eq!(stream["sample_aspect_ratio"], "1:1");
    assert_eq!(stream["width"], 256);
    assert_eq!(stream["height"], 256);
    for tag in ["color_space", "color_primaries", "color_transfer"] {
        assert_eq!(stream[tag], "bt709");
    }
    assert_eq!(stream["color_range"], "tv");
    let observed = packets(components, &output).await;
    let ticks = observed[&0]
        .iter()
        .map(|packet| packet["pts"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ticks, [0, 42, 83, 125, 167, 208]);
    let fonts = components.parent().unwrap().join("fonts");
    let font = std::fs::read(fonts.join("DejaVuSans.ttf")).unwrap();
    assert_eq!(
        review["subtitle_burn"]["font_sha256"],
        nw_domain::projects::hash(&font)
    );
    let filter = oracle_filter(&cue, &fonts);
    let original = decoded(components, &source, None).await;
    let reference = decoded(components, &source, Some(&filter)).await;
    let actual = decoded(components, &output, None).await;
    assert_composition(&original, &reference, &actual);
}
