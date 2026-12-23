//! Verify real CPU AVC media and configured output plans.
use super::*;

pub(super) fn video_milliseconds(stream: &Value, rows: &[Value]) -> Vec<i64> {
    let time_base = stream["time_base"].as_str().unwrap();
    let (numerator, denominator) = time_base.split_once('/').unwrap();
    let numerator: i64 = numerator.parse().unwrap();
    let denominator: i64 = denominator.parse().unwrap();
    assert!(numerator > 0 && denominator > 0);
    rows.iter()
        .map(|packet| {
            let tick = packet["pts"].as_i64().unwrap();
            let value = tick * numerator * 1000;
            assert_eq!(value % denominator, 0);
            value / denominator
        })
        .collect()
}

async fn review_fit_boundaries(cli: &Cli, directory: &Path, asset: &Value) {
    let output = directory.join("avc-fit-boundary.mkv");
    let mut settings = json!({
        "video_stream":0,"container":"matroska","crf":18,"preset":"balanced","audio":{"kind":"drop"},
        "picture":{
            "crop":{"width":240,"height":120,"x":40,"y":30},
            "resize":{"width":2,"height":2,"aspect":"fit"}
        }
    });
    for (rotation, width, error) in [
        ("none", 2, "AVC_EXPORT_UNQUALIFIED"),
        ("clockwise", 2, "AVC_EXPORT_UNQUALIFIED"),
        ("none", 3, "VALIDATION_ERROR"),
    ] {
        settings["picture"]["rotation"] = json!(rotation);
        settings["picture"]["resize"]["width"] = json!(width);
        let input = json!({"asset_id":asset,"output":output,"settings":settings});
        let denied = cli
            .raw(&nw_domain::commands::Request::query("media.encode", input))
            .await;
        assert_eq!(denied["error"]["code"], error, "{denied}");
        if error == "AVC_EXPORT_UNQUALIFIED" {
            assert!(
                denied["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("Fit with padding")
            );
        }
        assert!(!output.exists());
    }

    // SAR 4:3 projects the 120x80 crop to exactly 2:1. The rounded short side
    // remains two pixels even though its unrounded fit is one pixel.
    settings["picture"]["crop"]["width"] = json!(120);
    settings["picture"]["crop"]["height"] = json!(80);
    settings["picture"]["resize"]["width"] = json!(2);
    let plan = cli
        .query(
            "media.encode",
            json!({"asset_id":asset,"output":output,"settings":settings}),
        )
        .await;
    assert!(
        plan["argv_template"].as_array().unwrap().iter().any(|value| {
            value.as_str().is_some_and(|arg| {
                arg.contains("scale=2:2:force_original_aspect_ratio=decrease:force_divisible_by=2:reset_sar=1")
                    && arg.contains("pad=2:2:(ow-iw)/2:(oh-ih)/2")
            })
        }),
        "{plan}"
    );
    assert!(!output.exists());
}

pub(super) async fn cpu_avc_export(parent: &Path) -> Value {
    let components = std::path::PathBuf::from(
        std::env::var_os("NW_CAPTION_COMPONENTS")
            .expect("Hosted AVC export needs the authenticated FFmpeg CPU tools"),
    );
    let directory = parent.join("cpu-avc-export");
    std::fs::create_dir(&directory).unwrap();
    let cli = Cli {
        data: directory.join("state"),
        components: components.clone(),
        request_timeout: Duration::from_secs(60),
    };
    let scope = cli.query("access.replay_scope.create", json!({})).await["replay_scope"]
        .as_str()
        .unwrap()
        .to_owned();
    nvenc_plan::strict_nvenc_plan(&cli, &scope, &directory).await;
    super::verified_cpu_case::verify(&cli, &scope, &components, &directory).await;
    let path = directory.join("original-vfr-export.mkv");
    let generate = [
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=1000:d=0.520",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=800:sample_rate=48000:d=0.52",
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-vf",
        r"select=eq(n\,0)+eq(n\,32)+eq(n\,120)+eq(n\,224)+eq(n\,376)+eq(n\,512),setsar=4/3",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-c:v",
        "ffv1",
        "-c:a",
        "pcm_s16le",
        path.to_str().unwrap(),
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
    let original = accepted(
        &cli,
        &scope,
        "register-avc-source",
        "assets.register",
        json!({"path":path}),
    )
    .await;
    let original_probe = fixture::probe(&components, &path).await;
    assert_eq!(original_probe["streams"][0]["color_range"], "tv");
    review_fit_boundaries(&cli, &directory, &original["id"]).await;
    let mut results = Vec::new();
    for (label, container, extension, transform) in [
        ("mp4", "mp4", "mp4", false),
        ("matroska", "matroska", "mkv", false),
        ("picture", "mp4", "mp4", true),
    ] {
        let output = directory.join(format!("avc-{label}.{extension}"));
        let mut input = json!({"asset_id":original["id"],"output":output,"settings":{
            "video_stream":0,"container":container,"crf":18,"preset":"balanced",
            "audio":{"kind":"aac","stream_index":1,"bitrate_kbps":128}
        }});
        if transform {
            input["settings"]["picture"] = json!({
                "crop":{"width":240,"height":120,"x":40,"y":30},
                "rotation":"clockwise","flip_horizontal":true,
                "resize":{"width":160,"height":200,"aspect":"preserve_display"}
            });
        }
        let plan = cli.query("media.encode", input.clone()).await;
        let document = directory.join(format!("avc-{label}.json"));
        std::fs::write(&document, serde_json::to_vec(&input).unwrap()).unwrap();
        let (typed, code) = cli
            .human(&["media", "encode", "--file", document.to_str().unwrap()])
            .await;
        assert_eq!(code, 0, "{typed}");
        assert_eq!(typed["result"]["hash"], plan["hash"]);
        if label == "matroska" {
            nvenc_plan::legacy_cpu_plan(&cli, &input, &plan).await;
        }
        let job = accepted(
            &cli,
            &scope,
            &format!("run-avc-{label}"),
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
        succeeded(&cli, &job).await;
        let probe = fixture::probe(&components, &output).await;
        assert_eq!(probe["streams"][0]["codec_name"], "h264");
        let expected_aspect = if transform { "15:32" } else { "4:3" };
        assert_eq!(probe["streams"][0]["sample_aspect_ratio"], expected_aspect);
        if transform {
            assert_eq!(probe["streams"][0]["width"], 160);
            assert_eq!(probe["streams"][0]["height"], 200);
            assert_eq!(probe["streams"][0]["display_aspect_ratio"], "3:8");
        }
        let range = &probe["streams"][0]["color_range"];
        assert!(
            range == "tv" || (container == "mp4" && (range.is_null() || range == "unknown")),
            "Unexpected AVC color range: {range}"
        );
        assert_eq!(probe["streams"][1]["codec_name"], "aac");
        assert_eq!(probe["streams"][1]["sample_rate"], "48000");
        let clock = video_milliseconds(
            &probe["streams"][0],
            &packets(&components, &output).await[&0],
        );
        assert_eq!(clock, [0, 32, 120, 224, 376, 512]);
        results.push(json!({"job":job["job_id"],"container":container,"source_presentation_ms":clock,
            "picture":"h264","audio":"aac","sample_aspect_ratio":expected_aspect,"geometry_transformed":transform}));
    }
    let common = directory.join("registered-h264-with-b-frames.mp4");
    let generate_common = [
        "-v",
        "error",
        "-i",
        path.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-pix_fmt",
        "yuv420p",
        "-bf",
        "2",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        common.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &generate_common,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let pts = |packets: &[Value]| {
        packets
            .iter()
            .map(|packet| packet["pts"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    let original_pts = pts(&packets(&components, &common).await[&0]);
    assert!(original_pts.windows(2).any(|times| times[0] > times[1]));
    let common_asset = accepted(
        &cli,
        &scope,
        "register-avc-reordered",
        "assets.register",
        json!({"path":common}),
    )
    .await;
    let destination = directory.join("reordered-export.mp4");
    let common_plan = cli
        .query(
            "media.encode",
            json!({"asset_id":common_asset["id"],"output":destination,"settings":{
                "video_stream":0,"container":"mp4","crf":20,"preset":"balanced",
                "audio":{"kind":"aac","stream_index":1,"bitrate_kbps":128}
            }}),
        )
        .await;
    let common_job = accepted(
        &cli,
        &scope,
        "run-avc-reordered",
        "jobs.submit",
        json!({
            "plan_id":common_plan["id"],"plan_hash":common_plan["hash"]
        }),
    )
    .await;
    succeeded(&cli, &common_job).await;
    let actual = fixture::probe(&components, &destination).await;
    assert_eq!(actual["streams"][0]["time_base"], "1/16000");
    assert_eq!(actual["streams"][1]["codec_name"], "aac");
    let actual_pts = pts(&packets(&components, &destination).await[&0]);
    assert_eq!(actual_pts, [0, 512, 1920, 3584, 6016, 8192]);
    results.push(json!({"job":common_job["job_id"],"container":"mp4","reordered_original_packet_pts":original_pts,"verified_decoded_pts":actual_pts}));

    let millisecond_source = directory.join("registered-millisecond-avc.mp4");
    let remux_clock = [
        "-v",
        "error",
        "-copyts",
        "-avoid_negative_ts",
        "disabled",
        "-i",
        common.to_str().unwrap(),
        "-map",
        "0",
        "-c",
        "copy",
        "-video_track_timescale",
        "1000",
        millisecond_source.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &components.join("ffmpeg"),
        &remux_clock,
        Duration::from_secs(30),
        4096,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let registered = accepted(
        &cli,
        &scope,
        "register-millisecond-avc",
        "assets.register",
        json!({"path":millisecond_source}),
    )
    .await;
    let source = fixture::probe(&components, &millisecond_source).await;
    assert_eq!(source["streams"][0]["time_base"], "1/1000");
    assert!(source["streams"][0]["color_range"].is_null());
    let destination = directory.join("avc-range-signal.mkv");
    let reviewed = cli
        .query(
            "media.encode",
            json!({"asset_id":registered["id"],"output":destination,
        "settings":{"video_stream":0,"container":"matroska","crf":20,"preset":"balanced",
        "audio":{"kind":"aac","stream_index":1,"bitrate_kbps":128}}}),
        )
        .await;
    let job = accepted(
        &cli,
        &scope,
        "run-millisecond-avc",
        "jobs.submit",
        json!({"plan_id":reviewed["id"],"plan_hash":reviewed["hash"]}),
    )
    .await;
    succeeded(&cli, &job).await;
    let observed = fixture::probe(&components, &destination).await;
    assert_eq!(observed["streams"][0]["color_range"], "tv");
    assert_eq!(
        pts(&packets(&components, &destination).await[&0]),
        [0, 32, 120, 224, 376, 512]
    );
    results.push(json!({"job":job["job_id"],"container":"matroska","range":"limited"}));

    for (codec, encoder, tag, container, extension, mode) in [
        ("hevc", "libx265", Some("hvc1"), "mp4", "mp4", "quality_vbr"),
        ("hevc", "libx265", None, "matroska", "mkv", "quality_vbr"),
        (
            "av1",
            "libsvtav1",
            Some("av01"),
            "mp4",
            "mp4",
            "quality_vbr",
        ),
        ("av1", "libsvtav1", None, "matroska", "mkv", "quality_vbr"),
        (
            "av1",
            "libsvtav1",
            Some("av01"),
            "mp4",
            "mp4",
            "strict_size",
        ),
        (
            "vp9",
            "libvpx-vp9",
            Some("vp09"),
            "mp4",
            "mp4",
            "quality_vbr",
        ),
        ("vp9", "libvpx-vp9", None, "matroska", "mkv", "quality_vbr"),
        (
            "vp9",
            "libvpx-vp9",
            Some("vp09"),
            "mp4",
            "mp4",
            "strict_size",
        ),
        ("mpeg4", "mpeg4", Some("mp4v"), "mp4", "mp4", "quality_vbr"),
        ("mpeg4", "mpeg4", None, "matroska", "mkv", "strict_size"),
    ] {
        let output = directory.join(format!("{codec}-export-{mode}.{extension}"));
        let settings = json!({
            "video_stream":0,"container":container,"codec":codec,"preset":"balanced",
            "bitrate":{"average_kbps":700,"mode":mode},"audio":{"kind":"drop"}
        });
        let plan = cli
            .query(
                "media.encode",
                json!({
                    "asset_id":original["id"],"output":output,"settings":settings
                }),
            )
            .await;
        let legacy = format!(
            "input_path={}\noutput_path={}\noutput_format={extension}\nvideo_codec={encoder}\nuse_gpu=n\nvideo_bitrate_kbps=700\nvideo_bitrate_mode={mode}\naudio_tracks=none\nsubtitle_tracks=none\nkeep_source_metadata=n\n",
            path.display(),
            output.display(),
        );
        let imported = cli
            .query(
                "config.import.ffmwiz",
                json!({
                    "source":legacy,"base_directory":directory,"compatibility_profile":"ffmwiz_v1"
                }),
            )
            .await;
        assert_eq!(imported["input_valid"], true, "{imported}");
        let imported_plan = cli
            .query(
                "jobs.plan",
                json!({
                    "asset_id":original["id"],"job_document":imported["job"]
                }),
            )
            .await;
        assert_eq!(imported_plan["hash"], plan["hash"]);
        let accepted = accepted(
            &cli,
            &scope,
            &format!("run-{codec}-{extension}-{mode}"),
            "jobs.submit",
            json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
        )
        .await;
        succeeded(&cli, &accepted).await;
        let observed = fixture::probe(&components, &output).await;
        let picture = &observed["streams"][0];
        assert_eq!(picture["codec_name"], codec);
        assert_eq!(picture["sample_aspect_ratio"], "4:3");
        if codec == "mpeg4" && container == "mp4" {
            assert!(picture["color_range"].is_null() || picture["color_range"] == "tv");
        } else {
            assert_eq!(picture["color_range"], "tv");
        }
        if let Some(tag) = tag {
            assert_eq!(picture["codec_tag_string"], tag);
        }
        let clock = video_milliseconds(picture, &packets(&components, &output).await[&0]);
        assert_eq!(clock, [0, 32, 120, 224, 376, 512]);
        results.push(
            json!({"job":accepted["job_id"],"container":container,"codec":codec,"rate_mode":mode,
          "presentation_ms":clock,"matching_import_plan":true}),
        );
    }

    let unsupported_aspect = directory.join("mpeg4-unrepresentable-sar.mkv");
    let refused = cli
        .raw(&nw_domain::commands::Request::query(
            "media.encode",
            json!({"asset_id":original["id"],"output":unsupported_aspect,"settings":{
                "video_stream":0,"container":"matroska","codec":"mpeg4","quantizer":4,
                "preset":"balanced","audio":{"kind":"drop"},
                "picture":{"resize":{"width":1274,"height":720,"aspect":"preserve_display"}}
            }}),
        ))
        .await;
    assert_eq!(refused["error"]["code"], "AVC_EXPORT_UNQUALIFIED");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("eight bits")
    );
    assert!(!unsupported_aspect.exists());

    let output = directory.join("mpeg4-export-quantizer.mp4");
    let plan = cli
        .query(
            "media.encode",
            json!({"asset_id":original["id"],"output":output,"settings":{
                "video_stream":0,"container":"mp4","codec":"mpeg4","quantizer":4,
                "preset":"balanced","audio":{"kind":"drop"}
            }}),
        )
        .await;
    let quantizer_job = accepted(
        &cli,
        &scope,
        "run-mpeg4-quantizer",
        "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
    )
    .await;
    succeeded(&cli, &quantizer_job).await;
    let observed = fixture::probe(&components, &output).await;
    let picture = &observed["streams"][0];
    assert_eq!(picture["codec_name"], "mpeg4");
    assert_eq!(picture["codec_tag_string"], "mp4v");
    assert_eq!(picture["sample_aspect_ratio"], "4:3");
    let clock = video_milliseconds(picture, &packets(&components, &output).await[&0]);
    assert_eq!(clock, [0, 32, 120, 224, 376, 512]);
    results.push(
        json!({"job":quantizer_job["job_id"],"container":"mp4","codec":"mpeg4",
        "quantizer":4,"presentation_ms":clock}),
    );

    for (mode, peak, buffer, crop, resize) in [
        ("quality_vbr", "1400k", "2800k", "crop=31,41,39,29", false),
        (
            "strict_size",
            "700k",
            "1400k",
            "crop=y\ncrop_top=31\ncrop_left=41\ncrop_right=39\ncrop_bottom=29",
            true,
        ),
    ] {
        let output = directory.join(format!("imported-{mode}.mp4"));
        let resolution = if resize { "160x120" } else { "n" };
        let look = if resize {
            "denoise=light,blur=medium"
        } else {
            "hflip,gray,bright=0.0625,contrast=1.125,gamma=1.25,denoise=medium,sharpen=light"
        };
        let legacy = format!(
            "input_path={}\noutput_path={}\noutput_format=mp4\nvideo_codec=H264\nuse_gpu=n\nvideo_bitrate_kbps=700\nvideo_bitrate_mode={mode}\n{crop}\nresolution={resolution}\nvideo_look={look}\naudio_tracks=0\naudio_codec=aac\naudio_bitrate_kbps=128\nsubtitle_tracks=none\nkeep_source_metadata=n\n",
            path.display(),
            output.display(),
        );
        let import = cli.query("config.import.ffmwiz", json!({"source":legacy,"base_directory":directory,"compatibility_profile":"ffmwiz_v1"})).await;
        assert_eq!(import["input_valid"], true, "{import}");
        let plan = cli
            .query(
                "jobs.plan",
                json!({"asset_id": original["id"], "job_document":import["job"]}),
            )
            .await;
        let mut picture = json!({"crop":{"width":240,"height":120,"x":40,"y":30}});
        if resize {
            picture["resize"] = json!({"width":160,"height":120,"aspect":"fit"});
            picture["look"] =
                json!({"denoise":"light","detail":{"kind":"blur","strength":"medium"}});
        } else {
            picture["flip_horizontal"] = json!(true);
            picture["look"] = json!({"grayscale":true,"denoise":"medium",
                "brightness":{"num":"1","den":"16"},"contrast":{"num":"9","den":"8"},
                "gamma":{"num":"5","den":"4"},"detail":{"kind":"sharpen","strength":"light"}});
        }
        let direct = cli.query("media.encode", json!({"asset_id":original["id"],"output":output,"settings":{
            "video_stream":0,"container":"mp4","bitrate":{"average_kbps":700,"mode":mode},"preset":"balanced",
            "audio":{"kind":"aac","stream_index":1,"bitrate_kbps":128},
            "picture":picture,
        }})).await;
        assert_eq!(plan["hash"], direct["hash"]);
        let options = plan["argv_template"].as_array().unwrap();
        for (flag, expected) in [
            ("-b:v", "700k"),
            ("-maxrate:v", peak),
            ("-bufsize:v", buffer),
        ] {
            assert!(
                options
                    .windows(2)
                    .any(|pair| pair[0] == flag && pair[1] == expected)
            );
        }
        let graph = options
            .windows(2)
            .find(|pair| pair[0] == "-filter:v")
            .unwrap()[1]
            .as_str()
            .unwrap();
        let expected_filters = if resize {
            assert!(
                graph.contains(
                    "force_original_aspect_ratio=decrease:force_divisible_by=2:reset_sar=1"
                )
            );
            assert!(graph.contains("pad=160:120:(ow-iw)/2:(oh-ih)/2"));
            "hqdn3d=2:1.5:3:2.25,boxblur=5:1"
        } else {
            "eq=brightness=1/16:contrast=9/8:saturation=0/1:gamma=5/4,hqdn3d=4:3:6:4.5,unsharp=5:5:0.5:5:5:0.0"
        };
        assert!(graph.ends_with(expected_filters), "{graph}");
        let accepted = accepted(
            &cli,
            &scope,
            &format!("encode-import-{mode}"),
            "jobs.submit",
            json!({
                "plan_id":plan["id"],"plan_hash":plan["hash"]
            }),
        )
        .await;
        succeeded(&cli, &accepted).await;
        let probe = fixture::probe(&components, &output).await;
        let (width, aspect) = if resize { (160, "1:1") } else { (240, "4:3") };
        assert_eq!(probe["streams"][0]["width"], width);
        assert_eq!(probe["streams"][0]["height"], 120);
        assert_eq!(probe["streams"][0]["sample_aspect_ratio"], aspect);
        assert_eq!(probe["streams"][0]["codec_name"], "h264");
        let rgb = caption_frame(&components, &output, "0.120").await;
        assert_eq!(rgb.len(), width * 120 * 3);
        if resize {
            let center = 60 * width * 3;
            assert!(rgb[..width * 3].iter().all(|&byte| byte <= 8));
            assert!(
                rgb[center..center + width * 3]
                    .iter()
                    .any(|&byte| byte > 32)
            );
        } else {
            assert!(rgb.as_chunks::<3>().0.iter().all(|pixel| {
                // A few codes of chroma rounding survive the lossy CPU profile.
                pixel.iter().max().unwrap() - pixel.iter().min().unwrap() <= 8
            }));
        }
        results.push(
            json!({"job":accepted["job_id"],"import_rate_mode":mode,"average_kbps":700,
            "peak":peak,"buffer":buffer,"width":width,"sample_aspect_ratio":aspect}),
        );
    }

    for (label, resolution, width, height, aspect) in [
        ("width", "width=81", 80, 214, "fit"),
        ("height", "height=321", 120, 320, "fit"),
        ("preset", "144p", 144, 384, "fit"),
        ("stretch", "exact:161x121", 160, 120, "square_pixels"),
    ] {
        let output = directory.join(format!("scaled-{label}.mp4"));
        let legacy = format!(
            "input_path={}\noutput_path={}\noutput_format=mp4\nvideo_codec=H264\nuse_gpu=n\nvideo_bitrate_kbps=700\ncrop=30,40,40,30\nresolution={resolution}\nvideo_look=90cw\naudio_tracks=none\nsubtitle_tracks=none\nkeep_source_metadata=n\n",
            path.display(),
            output.display(),
        );
        let imported = cli
            .query(
                "config.import.ffmwiz",
                json!({
                    "source":legacy,"base_directory":directory,"compatibility_profile":"ffmwiz_v1"
                }),
            )
            .await;
        assert_eq!(imported["input_valid"], true, "{imported}");
        let reviewed = cli
            .query(
                "jobs.plan",
                json!({
                    "asset_id":original["id"],"job_document":imported["job"]
                }),
            )
            .await;
        let direct = cli.query("media.encode", json!({
            "asset_id":original["id"],"output":output,"settings":{
                "video_stream":0,"container":"mp4","preset":"balanced",
                "bitrate":{"average_kbps":700,"mode":"quality_vbr"},"audio":{"kind":"drop"},
                "picture":{"crop":{"width":240,"height":120,"x":40,"y":30},"rotation":"clockwise",
                    "resize":{"width":width,"height":height,"aspect":aspect}}
            }
        })).await;
        assert_eq!(reviewed["hash"], direct["hash"], "{label}");
    }

    let intake = directory.join("encode-intake");
    let output_root = directory.join("encode-outputs");
    std::fs::create_dir_all(intake.join("second")).unwrap();
    std::fs::create_dir(&output_root).unwrap();
    std::fs::copy(&path, intake.join("first.mkv")).unwrap();
    std::fs::copy(&millisecond_source, intake.join("second/first.MP4")).unwrap();
    std::fs::write(intake.join("notes.txt"), b"Inventory only").unwrap();
    let snapshot = accepted(
        &cli,
        &scope,
        "capture-encode-folder",
        "assets.register_folder",
        json!({
            "path":intake,"recursive":true,"exclude_relative":[],"companion_policy":"inventory",
            "probe_timeout":{"mode":"finite","seconds":30}
        }),
    )
    .await;
    assert_eq!(snapshot["complete"], true);
    let entries = snapshot["entries"].as_array().unwrap();
    let expected = [
        ("first.mkv", "mkv", "matroska"),
        ("second/first.MP4", "mp4", "mp4"),
    ]
    .map(|(relative, extension, container)| {
        let entry = entries
            .iter()
            .find(|entry| entry["relative_path"] == relative)
            .unwrap_or_else(|| panic!("Missing registered fixture {relative}"));
        (
            relative,
            entry["asset_id"].as_str().unwrap(),
            entry["identity"]["sha256"].as_str().unwrap(),
            extension,
            container,
        )
    });
    assert_ne!(expected[0].1, expected[1].1);
    let input = json!({"snapshot_id":snapshot["id"],"snapshot_hash":snapshot["hash"],
        "output_root":output_root,"container":"mp4","crf":18,"preset":"balanced",
        "audio":{"kind":"aac","ordinal":1,"bitrate_kbps":128},"failure_policy":"reject_all"});
    let fixed = cli.query("media.encode_folder_plan", input.clone()).await;
    let fixed_items = fixed["plan"]["items"].as_array().unwrap();
    assert_eq!(fixed_items.len(), expected.len());
    for (relative, asset_id, source_sha256, _, _) in expected {
        let item = fixed_items
            .iter()
            .find(|item| item["asset_id"] == asset_id)
            .unwrap_or_else(|| panic!("Missing fixed MP4 plan for {relative}"));
        assert_eq!(item["source_sha256"], source_sha256, "{relative}");
        let output = Path::new(item["output_path"].as_str().unwrap());
        assert_eq!(output.extension().unwrap(), "mp4", "{relative}");
    }
    let mut input = input;
    input["container"] = json!("source");
    let review = cli.query("media.encode_folder_plan", input.clone()).await;
    let document = directory.join("folder-encode.json");
    std::fs::write(&document, serde_json::to_vec(&input).unwrap()).unwrap();
    let (typed, code) = cli
        .human(&[
            "batches",
            "encode-folder",
            "--file",
            document.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{typed}");
    assert_eq!(typed["result"]["plan"]["hash"], review["plan"]["hash"]);
    assert_eq!(review["excluded"].as_array().unwrap().len(), 1);
    assert_eq!(review["excluded"][0]["outcome"], "companion_inventoried");
    let candidates = review["plan"]["items"].as_array().unwrap();
    assert_eq!(candidates.len(), expected.len());
    let outputs = expected.map(
        |(relative, asset_id, source_sha256, extension, container)| {
            let item = candidates
                .iter()
                .find(|item| item["asset_id"] == asset_id)
                .unwrap_or_else(|| panic!("Missing source-container plan for {relative}"));
            assert_eq!(item["source_sha256"], source_sha256, "{relative}");
            let output = Path::new(item["output_path"].as_str().unwrap());
            assert!(output.starts_with(&output_root) && !output.exists());
            assert!(item["plan"].is_object(), "{item}");
            assert_eq!(output.extension().unwrap(), extension, "{relative}");
            (output, container)
        },
    );
    assert_ne!(outputs[0].0, outputs[1].0);
    let batch = accepted(
        &cli,
        &scope,
        "run-folder-encode",
        "batches.submit",
        json!({
            "plan_id":review["plan"]["id"],"plan_hash":review["plan"]["hash"]
        }),
    )
    .await;
    let id = batch["batch_id"].as_str().unwrap();
    let (finished, code) = cli.human(&["batches", "wait", id]).await;
    assert_eq!(code, 0, "{finished}");
    assert_eq!(finished["result"]["succeeded"], 2, "{finished}");
    for (output, expected) in outputs {
        let report = fixture::probe(&components, output).await;
        let format = report["format"]["format_name"].as_str().unwrap();
        assert!(format.split(',').any(|name| name == expected), "{report}");
        assert_eq!(report["streams"][0]["codec_name"], "h264");
        assert_eq!(report["streams"][0]["sample_aspect_ratio"], "4:3");
        assert_eq!(report["streams"][1]["codec_name"], "aac");
    }
    json!({"single":results,"folder":{"batch":id,"verified_h264_outputs":2,"companions_excluded":1}})
}
