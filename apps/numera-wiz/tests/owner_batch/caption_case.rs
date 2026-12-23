//! Verify native caption and style rendering with authentic output.
use super::*;
use std::collections::BTreeSet;
#[path = "caption_h264.rs"]
mod h264;

async fn validate_historical_template(
    components: &Path,
    picture: &Path,
    external: &Path,
    output: &Path,
    request: Value,
) {
    use nw_domain::subtitle_burn::{BurnInput, SubtitleInput, SubtitleSource};

    let creator = "caption-replay-fixture";
    let engine = nw_engine::Engine::new(components.join("ffmpeg"), components.join("ffprobe"))
        .await
        .unwrap();
    let cancellation = CancellationToken::new();
    let source = engine
        .register(picture.to_owned(), creator.into(), cancellation.clone())
        .await
        .unwrap();
    let request: BurnInput = serde_json::from_value(request).unwrap();
    let subtitle = match &request.subtitle {
        SubtitleInput::Embedded { stream_index } => SubtitleSource::Embedded {
            stream_index: *stream_index,
        },
        SubtitleInput::External { .. } => SubtitleSource::External {
            source: Box::new(
                engine
                    .register(external.to_owned(), creator.into(), cancellation)
                    .await
                    .unwrap(),
            ),
        },
    };
    let mut historical = engine
        .subtitle_burn_plan_at(
            source,
            output,
            request,
            subtitle,
            creator,
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    let args = &mut historical.argv_template;
    let output_options = args.len() - 3;
    if args[output_options - 1].starts_with("nwencod=") {
        args.drain(output_options - 6..output_options);
    } else if args[output_options - 2..output_options] == ["-fflags", "+bitexact"] {
        args.drain(output_options - 2..output_options);
    }
    let clock = args
        .iter()
        .position(|argument| argument == "-enc_time_base:v")
        .unwrap();
    historical.hash = nw_engine::plan_digest(&historical).unwrap();
    engine.validate_plan(&historical).unwrap();
    historical.argv_template.drain(clock..clock + 2);
    historical.hash = nw_engine::plan_digest(&historical).unwrap();
    let stored = serde_json::to_value(&historical).unwrap();
    let decoded = nw_domain::plans::decode(stored.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), stored);
    engine.validate_plan(&decoded).unwrap();
    if matches!(
        &decoded.subtitle_burn.as_ref().unwrap().subtitle,
        SubtitleSource::External { .. }
    ) {
        let error = engine
            .execute(&decoded, CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.code, "VERIFICATION_FAILED");
        assert_eq!(
            error.message,
            "Rendered caption video does not preserve the original frame presentation sequence"
        );
        assert!(!output.exists());
    }
    let mut tampered = decoded;
    tampered
        .argv_template
        .splice(clock..clock, ["-enc_time_base:v".into(), "1/1001".into()]);
    tampered.hash = nw_engine::plan_digest(&tampered).unwrap();
    assert_eq!(
        engine.validate_plan(&tampered).unwrap_err().code,
        "INVALID_PLAN"
    );
}

pub(super) async fn caption_burn(parent: &Path) -> Value {
    let components = std::path::PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS")
            .expect("Hosted caption proof needs the same-source authenticated CPU media profile"),
    );
    let directory = parent.join("caption 'unicode [راست]:0");
    std::fs::create_dir(&directory).unwrap();
    let subtitles = directory.join("ترجمه فارسی.srt");
    std::fs::write(
        &subtitles,
        "1\n00:00:00,375 --> 00:00:01,125\nسلام دنیا و العربية!\n\n",
    )
    .unwrap();
    let cli = Cli {
        data: directory.join("state"),
        components: components.clone(),
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    let external = accepted(
        &cli,
        &scope,
        "register-external-caption",
        "assets.register",
        json!({"path":subtitles}),
    )
    .await;
    let mut cases = Vec::new();
    for transfer in ["bt709", "smpte2084", "arib-std-b67"] {
        let hdr = transfer != "bt709";
        let input = directory.join(format!("original-{transfer}.mkv"));
        let output = directory.join(format!("burned-{transfer}.mkv"));
        let (matrix, primaries, pixel_format) = if hdr {
            ("bt2020nc", "bt2020", "yuv420p10le")
        } else {
            ("bt709", "bt709", "yuv420p")
        };
        let filter = format!(
            r"settb=1/1000,setpts=PTS+if(eq(N\,1)\,7\,0),setsar=4/3,format={pixel_format},setparams=range=limited:color_primaries={primaries}:color_trc={transfer}:colorspace={matrix}"
        );
        let args = [
            "-v",
            "error",
            "-filter_threads",
            "1",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=96x64:rate=8:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:sample_rate=48000:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=550:sample_rate=48000:duration=2",
            "-i",
            subtitles.to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-map",
            "3:s",
            "-vf",
            &filter,
            "-c:v",
            "ffv1",
            "-fps_mode:v",
            "passthrough",
            "-enc_time_base:v",
            "1/1000",
            "-pix_fmt",
            pixel_format,
            "-color_range",
            "tv",
            "-colorspace",
            matrix,
            "-color_primaries",
            primaries,
            "-color_trc",
            transfer,
            "-c:a:0",
            "pcm_s16le",
            "-c:a:1",
            "flac",
            "-c:s",
            "copy",
            input.to_str().unwrap(),
        ]
        .map(str::to_owned);
        nw_platform::process::run(
            &components.join("ffmpeg"),
            &args,
            Duration::from_secs(30),
            4096,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let original_probe = fixture::probe(&components, &input).await;
        let original_picture = &original_probe["streams"][0];
        assert_eq!(
            original_picture["color_transfer"], transfer,
            "{original_picture}"
        );
        assert_eq!(original_picture["color_primaries"], primaries);
        assert_eq!(original_picture["color_space"], matrix);
        assert_eq!(original_picture["color_range"], "tv");
        assert_eq!(original_picture["pix_fmt"], pixel_format);
        let registered = accepted(
            &cli,
            &scope,
            &format!("register-caption-{transfer}"),
            "assets.register",
            json!({"path":input}),
        )
        .await;
        let subtitle = if hdr {
            json!({"kind":"embedded","stream_index":3})
        } else {
            json!({"kind":"external","asset_id":external["id"]})
        };
        let color = if hdr {
            json!({"kind":"tone_map_bt709","peak_nits":1000})
        } else {
            json!({"kind":"preserve_sdr"})
        };
        let params = json!({"asset_id":registered["id"],"output":output,"video_stream":0,"subtitle":subtitle,
            "color":color,"audio":{"kind":"copy_selected","indices":[2,1]},"quality":"lossless_ffv1"});
        if transfer != "arib-std-b67" {
            validate_historical_template(&components, &input, &subtitles, &output, params.clone())
                .await;
        }
        let review = cli.query("subtitles.burn", params.clone()).await;
        let document = directory.join(format!("burn-{transfer}.json"));
        std::fs::write(&document, serde_json::to_vec(&params).unwrap()).unwrap();
        let (typed, code) = cli
            .human(&[
                "media",
                "burn-subtitles",
                "--file",
                document.to_str().unwrap(),
            ])
            .await;
        assert_eq!(code, 0, "{typed}");
        assert_eq!(typed["result"]["hash"], review["hash"]);
        assert!(
            review["argv_template"]
                .as_array()
                .unwrap()
                .windows(2)
                .any(|pair| { pair[0] == "-enc_time_base:v" && pair[1] == "1/1000" })
        );
        assert_eq!(
            review["subtitle_burn"]["font_sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        let job = accepted(
            &cli,
            &scope,
            &format!("burn-caption-{transfer}"),
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let probe = fixture::probe(&components, &output).await;
        assert_eq!(probe["streams"].as_array().unwrap().len(), 3);
        let video = &probe["streams"][0];
        assert_eq!(video["sample_aspect_ratio"], "4:3");
        assert_eq!(video["pix_fmt"], "yuv420p");
        assert_eq!(video["color_range"], "tv");
        for key in ["color_primaries", "color_space", "color_transfer"] {
            if hdr {
                assert_eq!(video[key], "bt709");
            } else {
                assert_eq!(video[key], original_probe["streams"][0][key]);
            }
        }
        assert!(video.get("side_data_list").is_none());
        assert_eq!(probe["streams"][1]["codec_name"], "flac");
        assert_eq!(probe["streams"][2]["codec_name"], "pcm_s16le");
        let original_packets = packets(&components, &input).await;
        let burned_packets = packets(&components, &output).await;
        let video_pts = |packets: &[Value]| {
            packets
                .iter()
                .map(|packet| packet["pts"].as_i64().unwrap())
                .collect::<Vec<_>>()
        };
        let original_pts = video_pts(&original_packets[&0]);
        assert_eq!(&original_pts[..4], &[0, 132, 250, 375]);
        assert_eq!(video_pts(&burned_packets[&0]), original_pts);
        for (input_index, output_index) in [(2, 1), (1, 2)] {
            let expected: Vec<_> = original_packets[&input_index]
                .iter()
                .cloned()
                .map(|mut packet| {
                    packet["stream_index"] = json!(output_index);
                    packet
                })
                .collect();
            assert_eq!(burned_packets[&output_index], expected);
        }
        let frame = caption_frame(&components, &output, "0.500").await;
        assert_eq!(frame.len(), 96 * 64 * 3);
        let reference = if hdr {
            let reference = directory.join(format!("tone-map-only-{transfer}.mkv"));
            render_tone_map_reference(&components, &input, &reference, transfer).await;
            reference
        } else {
            input.clone()
        };
        assert_ne!(frame, caption_frame(&components, &reference, "0.500").await);
        for time in ["0", "1.500"] {
            let inactive = caption_frame(&components, &output, time).await;
            assert_eq!(inactive.len(), 96 * 64 * 3);
            assert_eq!(inactive, caption_frame(&components, &reference, time).await);
        }
        cases.push(
            json!({"job":job["job_id"],"source_transfer":transfer,"correct_sdr_tags":true,
            "non_square_sar_preserved":true,"independent_audio_packet_equality":true,
            "caption_picture_sha256":hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&frame))}),
        );
    }
    let black = directory.join("punctuation-reference.mkv");
    let generate = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=black:s=320x160:r=8:d=2",
        "-c:v",
        "ffv1",
        "-fflags",
        "+bitexact",
        "-write_crc32",
        "0",
        black.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &generate,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    set_test_muxing_app(&black);
    let original_probe = fixture::probe(&components, &black).await;
    assert_eq!(original_probe["format"]["tags"]["encoder"], "MkVx");
    let blank = caption_frame(&components, &black, "0.5").await;
    let oracle_directory = parent.join("caption-punctuation-oracle");
    std::fs::create_dir(&oracle_directory).unwrap();
    let fonts = components.parent().unwrap().join("fonts");
    let font = std::fs::read(fonts.join("DejaVuSans.ttf")).unwrap();
    let font_sha = nw_domain::projects::hash(&font);
    let picture = accepted(
        &cli,
        &scope,
        "register-punctuation-reference",
        "assets.register",
        json!({"path":black}),
    )
    .await;
    for (language, sentence, punctuation, mark, right) in [
        ("fa", "سلام این آزمون است", "؟", '\u{200f}', false),
        ("he", "שלום זה מבחן", "?", '\u{200f}', false),
        ("en", "Hello, is 2 < 3", "?", '\u{200e}', true),
    ] {
        // Keep terminal punctuation separated from the nearest word for the visual oracle.
        let caption = format!("{sentence}  {punctuation}");
        let sidecar = directory.join(format!("reading-order-{language}.srt"));
        let content = format!(
            "1\n00:00:00,000 --> 00:00:00,950\n{caption}\n\n2\n00:00:01,000 --> 00:00:01,950\n{mark}{caption}{mark}\n"
        );
        std::fs::write(&sidecar, content).unwrap();
        let captions = accepted(
            &cli,
            &scope,
            &format!("register-punctuation-{language}"),
            "assets.register",
            json!({"path":sidecar}),
        )
        .await;
        let output = directory.join(format!("reading-order-{language}.mkv"));
        let params = json!({"asset_id":picture["id"],"video_stream":0,"output":output,
            "subtitle":{"kind":"external","asset_id":captions["id"]},"audio":{"kind":"none"},
            "color":{"kind":"preserve_sdr"},"quality":"lossless_ffv1"});
        let plan = cli.query("subtitles.burn", params).await;
        assert_eq!(plan["subtitle_burn"]["font_sha256"], font_sha);
        let job = accepted(
            &cli,
            &scope,
            &format!("render-punctuation-{language}"),
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let plain = caption_frame(&components, &output, "0.5").await;
        let explicit = caption_frame(&components, &output, "1.5").await;
        assert!(
            plain != blank && plain == explicit,
            "Direction marks changed {language} cue"
        );
        let observed = fixture::probe(&components, &output).await;
        let tags = &observed["format"]["tags"];
        let tags = tags.as_object().unwrap();
        assert!(
            tags.iter()
                .any(|(key, value)| key.eq_ignore_ascii_case("encoder") && value == "MkVx")
        );
        assert!(tags.keys().all(|key| !key.eq_ignore_ascii_case("nwencod")));

        let isolated = oracle_directory.join(format!("{language}.srt"));
        std::fs::write(
            &isolated,
            format!("1\n00:00:00,000 --> 00:00:00,950\n{punctuation}\n"),
        )
        .unwrap();
        let reference = render_glyph(&components, &black, &oracle_filter(&isolated, &fonts)).await;
        let reference = edge_ink(&reference, false);
        let expected = edge_ink(&plain, right)
            .symmetric_difference(&reference)
            .count();
        let opposite = edge_ink(&plain, !right)
            .symmetric_difference(&reference)
            .count();
        assert!(
            expected <= 11 && expected + 4 <= opposite,
            "Terminating punctuation is on the wrong side in {language}: expected {expected}, opposite {opposite}"
        );
        cases.push(json!({"language":language,"reading_order":"whole_event","matched_direction_mark_reference":true}));
    }
    cases.extend(
        subtitle_burn_styles::rejects_styled_cues(
            &components,
            &directory,
            &cli,
            &scope,
            &black,
            &picture,
        )
        .await,
    );
    h264::exercise(parent, &components, &cli, &scope).await;
    json!(cases)
}

fn set_test_muxing_app(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let field = b"\x4d\x80\x84Lavf";
    let mut offsets = bytes
        .windows(field.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == field);
    let (offset, _) = offsets.next().unwrap();
    assert!(offsets.next().is_none());
    bytes[offset + 3..offset + field.len()].copy_from_slice(b"MkVx");
    std::fs::write(path, bytes).unwrap();
}

fn oracle_filter(cue: &Path, fonts: &Path) -> String {
    fn path_text(path: &Path) -> &str {
        let path = path.to_str().unwrap();
        assert!(
            path.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
        );
        path
    }
    format!(
        "subtitles=filename={}:fontsdir={}:force_style=FontName=DejaVu Sans\\,Encoding=-1:wrap_unicode=1",
        path_text(cue),
        path_text(fonts),
    )
}

const GLYPH_WIDTH: usize = 320;
const GLYPH_HEIGHT: usize = 160;

fn edge_ink(frame: &[u8], right: bool) -> BTreeSet<(usize, usize)> {
    assert_eq!(frame.len(), GLYPH_WIDTH * GLYPH_HEIGHT * 3);
    let (pixels, tail) = frame.as_chunks::<3>();
    assert!(tail.is_empty());
    let ink: Vec<_> = pixels
        .iter()
        .enumerate()
        .filter_map(|(index, pixel)| {
            (pixel[0] >= 64).then_some((index % GLYPH_WIDTH, index / GLYPH_WIDTH))
        })
        .collect();
    let mut columns = [false; GLYPH_WIDTH];
    for &(x, _) in &ink {
        columns[x] = true;
    }
    let (left, end) = if right {
        let end = columns.iter().rposition(|&drawn| drawn).unwrap() + 1;
        (
            columns[..end]
                .iter()
                .rposition(|&drawn| !drawn)
                .map_or(0, |gap| gap + 1),
            end,
        )
    } else {
        let left = columns.iter().position(|&drawn| drawn).unwrap();
        let end = columns[left..]
            .iter()
            .position(|&drawn| !drawn)
            .map_or(GLYPH_WIDTH, |gap| left + gap);
        (left, end)
    };
    let glyph: Vec<_> = ink
        .into_iter()
        .filter(|(x, _)| (left..end).contains(x))
        .collect();
    let top = glyph.iter().map(|&(_, y)| y).min().unwrap();
    glyph
        .into_iter()
        .map(|(x, y)| (x - left, y - top))
        .collect()
}

async fn render_glyph(components: &Path, source: &Path, filter: &str) -> Vec<u8> {
    let args = [
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-i",
        source.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-vf",
        filter,
        "-frames:v",
        "1",
        "-pix_fmt",
        "rgb24",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &args,
        Duration::from_secs(30),
        GLYPH_WIDTH * GLYPH_HEIGHT * 3,
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .stdout
}

async fn render_tone_map_reference(
    components: &Path,
    source: &Path,
    output: &Path,
    transfer: &str,
) {
    let filter = format!(
        concat!(
            "zscale=matrixin=bt2020nc:transferin={}:primariesin=bt2020:rangein=limited:",
            "matrix=gbr:primaries=bt2020:range=full:transfer=linear:npl=100,format=gbrpf32le,",
            "zscale=matrixin=0:transferin=linear:primariesin=bt2020:matrix=0:transfer=linear:primaries=bt709,",
            "tonemap=mobius:param=0.3:desat=2:peak=10,",
            "zscale=matrixin=0:transferin=linear:primariesin=bt709:transfer=bt709:matrix=bt709:primaries=bt709:range=limited,",
            "format=yuv420p"
        ),
        transfer
    );
    let args = [
        "-v",
        "error",
        "-xerror",
        "-filter_threads",
        "1",
        "-i",
        source.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-vf",
        &filter,
        "-c:v",
        "ffv1",
        "-fps_mode:v",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        output.to_str().unwrap(),
    ]
    .map(str::to_owned);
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
