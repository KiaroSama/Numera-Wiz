//! Copy and remux preservation of authored tags, packets, and stream order.
use super::{fixture, rules};
use nw_domain::{mux::*, records::Plan};
use nw_engine::Engine;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

fn observed_tag<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    value
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))?
        .1
        .as_str()
}

async fn check_foreign_matroska_encoder(
    engine: &Engine,
    media: &fixture::Media,
    token: &CancellationToken,
) {
    let source = media.directory.path().join("foreign-muxing-app.mkv");
    let output = media.directory.path().join("foreign-muxing-app.mka");
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &[
            "-v",
            "error",
            "-i",
            media.source.to_str().unwrap(),
            "-map",
            "0",
            "-c",
            "copy",
            "-fflags",
            "+bitexact",
            "-write_crc32",
            "0",
            "-f",
            "matroska",
            source.to_str().unwrap(),
        ]
        .map(str::to_owned),
        std::time::Duration::from_secs(10),
        4096,
        token.clone(),
    )
    .await
    .unwrap();
    let mut bytes = std::fs::read(&source).unwrap();
    // Author a foreign MuxingApp in this synthetic CRC-free input.
    let field = b"\x4d\x80\x84Lavf";
    let mut matches = bytes
        .windows(field.len())
        .enumerate()
        .filter(|(_, item)| *item == field);
    let (offset, _) = matches.next().unwrap();
    assert!(matches.next().is_none());
    bytes[offset + 3..offset + field.len()].copy_from_slice(b"MkVx");
    std::fs::write(&source, bytes).unwrap();

    let asset = engine
        .register(source, "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    assert_eq!(asset.probe.global_tags["encoder"], "MkVx");
    let plan = engine
        .extract_plan_at(
            asset,
            &output,
            1,
            "fixture-owner",
            nw_platform::epoch_seconds(),
        )
        .unwrap();
    let marker = [
        "-fflags",
        "+bitexact",
        "-write_crc32",
        "0",
        "-metadata",
        "nwencod=MkVx",
    ];
    let position = plan
        .argv_template
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap();
    let mut legacy = plan.clone();
    legacy
        .argv_template
        .drain(position..position + marker.len());
    legacy.hash = nw_engine::plan_digest(&legacy).unwrap();
    engine.validate_plan(&legacy).unwrap();
    let failure = engine.execute(&legacy, token.clone()).await.unwrap_err();
    assert_eq!(failure.code, "VERIFICATION_FAILED");
    assert!(failure.message.contains("encoder"));
    assert!(!output.exists());

    let (published, verification, _) = engine.execute(&plan, token.clone()).await.unwrap();
    assert!(published.is_some() && verification.contains("Full packet read"));
    let observed = fixture::probe(&media.bin, &output).await;
    assert_eq!(
        observed_tag(&observed["format"]["tags"], "encoder"),
        Some("MkVx")
    );
    assert_eq!(observed_tag(&observed["format"]["tags"], "nwencod"), None);
}

async fn demux_packets(probe: &Path, path: &Path) -> Vec<serde_json::Value> {
    let result = nw_platform::process::run(
        probe,
        &[
            "-v".into(),
            "error".into(),
            "-show_packets".into(),
            "-show_data_hash".into(),
            "sha256".into(),
            "-show_entries".into(),
            "packet=stream_index,pos,size,pts,dts,duration,flags,data_hash".into(),
            "-of".into(),
            "json".into(),
            path.to_str().unwrap().into(),
        ],
        std::time::Duration::from_secs(30),
        1024 * 1024,
        CancellationToken::new(),
    )
    .await
    .expect("Independent demux must finish");
    assert!(result.stderr_tail.is_empty(), "{}", result.stderr_tail);
    let mut observed: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    std::mem::take(observed["packets"].as_array_mut().unwrap())
}

fn assert_no_standalone_staging_links(output: &Path) {
    let directory = output.parent().unwrap();
    for entry in std::fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".numera-job-")
        {
            continue;
        }
        for private in std::fs::read_dir(entry.path()).unwrap() {
            let private = private.unwrap();
            if private.file_type().unwrap().is_file() {
                assert!(!nw_platform::files::same_object(&private.path(), output).unwrap());
            }
        }
    }
}

pub(super) async fn check_copy_and_remux(
    engine: &Engine,
    media: &fixture::Media,
    ffprobe: PathBuf,
    token: CancellationToken,
) -> (Plan, CleanIntent) {
    check_foreign_matroska_encoder(engine, media, &token).await;
    let source = media.source.clone();
    let directory = &media.directory;
    let asset = engine
        .register(source.clone(), "fixture-owner".into(), token.clone())
        .await
        .unwrap();
    let copy = directory.path().join("copy.mkv");
    let plan = engine
        .clean_plan(asset.clone(), &copy, &rules(), "fixture-owner")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::CopyUnchanged);
    let mut changed_engine = engine.clone();
    changed_engine.ffmpeg.sha256 = "different-component".into();
    assert_eq!(
        changed_engine
            .execute(&plan, token.clone())
            .await
            .unwrap_err()
            .code,
        "COMPONENT_CHANGED"
    );
    assert!(!copy.exists());
    let publication_links = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let retained_links = publication_links.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let retained = retained_links.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::StagingIntent(intent) => {
                    retained
                        .lock()
                        .unwrap()
                        .push(std::path::PathBuf::from(intent.payload));
                }
                nw_engine::ExecutionEvent::Fence(publication) => {
                    retained
                        .lock()
                        .unwrap()
                        .push(std::path::PathBuf::from(publication.proof));
                }
                _ => {}
            }
            Ok(())
        })
    });
    let (artifact, verification, _) = engine
        .execute_observed(&plan, token.clone(), "held-directory-copy", observer)
        .await
        .unwrap();
    {
        let links = publication_links.lock().unwrap();
        assert_eq!(links.len(), 2);
        for link in links.iter() {
            assert!(nw_platform::files::same_object(link, &copy).unwrap());
            assert_eq!(
                std::fs::read(link).unwrap(),
                std::fs::read(&source).unwrap()
            );
        }
    }
    assert!(artifact.is_some());
    assert!(verification.contains("Full byte"));
    assert_eq!(
        std::fs::read(&source).unwrap(),
        std::fs::read(&copy).unwrap()
    );
    let standalone = directory.path().join("standalone-copy.mkv");
    let standalone_plan = engine
        .clean_plan(asset.clone(), &standalone, &rules(), "fixture-owner")
        .unwrap();
    engine
        .execute(&standalone_plan, token.clone())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&standalone).unwrap(),
        std::fs::read(&source).unwrap()
    );
    assert_no_standalone_staging_links(&standalone);
    let mut clean = rules();
    clean.audio_order = vec![2, 1];
    clean.stream_tag_patches = vec![StreamTagPatch {
        kind: StreamKind::Audio,
        source_indices: vec![2],
        original_languages: vec![],
        language: TagPatch::Keep,
        title: TagPatch::Set {
            value: "Persian first".into(),
        },
    }];
    let remux = directory.path().join("remux.mkv");
    let plan = engine
        .clean_plan(asset, &remux, &clean, "fixture-owner")
        .unwrap();
    assert_eq!(plan.resolution.action, CleanAction::Remux);
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair == ["-i", "fd:"])
    );
    assert!(
        plan.argv_template
            .windows(2)
            .any(|pair| pair == ["-protocol_whitelist", "fd"])
    );
    assert!(!plan.argv_template.contains(&plan.source.identity.path));
    let output_option = plan
        .argv_template
        .windows(2)
        .position(|pair| pair == ["-avoid_negative_ts", "disabled"])
        .unwrap();
    let last_input = plan
        .argv_template
        .iter()
        .rposition(|argument| argument == "-i")
        .unwrap();
    assert!(output_option > last_input);
    let mut historical = plan.clone();
    let staged_encoder = historical.argv_template.len() - 9;
    if historical.argv_template[staged_encoder..].starts_with(&[
        "-fflags".into(),
        "+bitexact".into(),
        "-write_crc32".into(),
        "0".into(),
    ]) {
        historical
            .argv_template
            .drain(staged_encoder..staged_encoder + 6);
    }
    let global = historical
        .argv_template
        .iter()
        .position(|argument| argument == "-copyts")
        .unwrap();
    let options: Vec<_> = historical
        .argv_template
        .drain(output_option..output_option + 2)
        .collect();
    drop(
        historical
            .argv_template
            .splice(global + 1..global + 1, options),
    );
    historical.hash = nw_engine::plan_digest(&historical).unwrap();
    engine.validate_plan(&historical).unwrap();
    let mut old_route = plan.clone();
    for argument in &mut old_route.argv_template {
        if argument == "fd:" {
            *argument = old_route.source.identity.path.clone();
        }
    }
    for option in ["-fd", "-blocksize"] {
        let index = old_route
            .argv_template
            .iter()
            .position(|argument| argument == option)
            .unwrap();
        old_route.argv_template.drain(index..index + 2);
    }
    let whitelist = old_route
        .argv_template
        .iter()
        .position(|argument| argument == "-protocol_whitelist")
        .unwrap();
    old_route.argv_template[whitelist + 1] = "file".into();
    old_route.hash = nw_engine::plan_digest(&old_route).unwrap();
    assert_eq!(
        engine
            .execute(&old_route, token.clone())
            .await
            .unwrap_err()
            .code,
        "INVALID_PLAN"
    );
    assert!(
        !remux.exists(),
        "A current digest does not reactivate an obsolete pathname-input route"
    );
    let (_, verification, _) = engine.execute(&plan, token.clone()).await.unwrap();
    assert!(verification.contains("Full packet read"));
    assert_no_standalone_staging_links(&remux);
    let json = fixture::probe(&media.bin, &remux).await;
    let streams = json["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 3);
    assert_eq!(streams[1]["tags"]["language"], "fas");
    assert_eq!(streams[1]["tags"]["title"], "Persian first");
    assert_eq!(streams[2]["tags"]["language"], "eng");
    assert_eq!(
        observed_tag(&streams[2]["tags"], "review_note"),
        Some("PRESERVE-ME-STREAM-TAG")
    );
    assert_eq!(
        observed_tag(&json["format"]["tags"], "artist"),
        Some("Fixture artist")
    );
    assert!(
        observed_tag(&json["format"]["tags"], "creation_time")
            .unwrap()
            .starts_with("2024-01-02T03:04:05")
    );
    let stripped = directory.path().join("stripped.mkv");
    let mut strip = clean.clone();
    strip.preservation.stream_tags = false;
    strip.preservation.global_tags = false;
    let strip_plan = engine
        .clean_plan(plan.source.clone(), &stripped, &strip, "fixture-owner")
        .unwrap();
    engine.execute(&strip_plan, token.clone()).await.unwrap();
    let stripped_probe = fixture::probe(&media.bin, &stripped).await;
    for stream in stripped_probe["streams"].as_array().unwrap() {
        assert!(observed_tag(&stream["tags"], "review_note").is_none());
    }
    assert!(observed_tag(&stripped_probe["format"]["tags"], "artist").is_none());
    assert!(observed_tag(&stripped_probe["format"]["tags"], "creation_time").is_none());
    // Run independent controls for the held encoder replacement and the
    // stream-only plan, where the preservation verifier examines the edit.
    let mut stream_only = clean.clone();
    stream_only.preservation.global_tags = false;
    for (name, intent, held, code, detail) in [
        ("held-tag", &clean, true, "SOURCE_CHANGED", "change stamp"),
        (
            "changed-tag",
            &stream_only,
            false,
            "VERIFICATION_FAILED",
            "review_note",
        ),
    ] {
        let changed_tag = directory.path().join(format!("{name}.mkv"));
        let tag_plan = engine
            .clean_plan(plan.source.clone(), &changed_tag, intent, "fixture-owner")
            .unwrap();
        assert!(tag_plan.resolution.preservation.stream_tags);
        assert_eq!(
            tag_plan
                .argv_template
                .iter()
                .any(|arg| arg.starts_with("nwencod=")),
            held
        );
        let staged_tag = std::sync::Arc::new(std::sync::Mutex::new(None::<PathBuf>));
        let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
            let staged = staged_tag.clone();
            Box::pin(async move {
                match event {
                    nw_engine::ExecutionEvent::Prepared(args) => {
                        let mut path = staged.lock().unwrap();
                        if path.is_none() {
                            *path = args.last().map(PathBuf::from);
                        }
                    }
                    nw_engine::ExecutionEvent::Verifying => {
                        let path = staged.lock().unwrap().clone().unwrap();
                        let bytes = std::fs::read(&path).unwrap();
                        let marker = b"PRESERVE-ME-STREAM-TAG";
                        let position = bytes
                            .windows(marker.len())
                            .position(|bytes| bytes == marker)
                            .unwrap();
                        use std::io::{Seek, SeekFrom, Write};
                        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
                        file.seek(SeekFrom::Start(position as u64)).unwrap();
                        file.write_all(b"X").unwrap();
                        file.sync_all().unwrap();
                    }
                    _ => {}
                }
                Ok(())
            })
        });
        let rejected = engine
            .execute_observed(&tag_plan, token.clone(), name, observer)
            .await
            .unwrap_err();
        assert_eq!(rejected.code, code);
        assert!(rejected.message.contains(detail), "{rejected}");
        assert!(
            !changed_tag.exists(),
            "A changed authored tag must fail even when every media packet is unchanged"
        );
    }
    let corrupt = directory.path().join("corrupt.mkv");
    let corrupt_plan = engine
        .clean_plan(plan.source.clone(), &corrupt, &stream_only, "fixture-owner")
        .unwrap();
    assert_eq!(corrupt_plan.resolution.streams[1].index, 2);
    let staging = std::sync::Arc::new(std::sync::Mutex::new(None::<std::path::PathBuf>));
    let probe = ffprobe.clone();
    let observer: nw_engine::Observer = std::sync::Arc::new(move |event| {
        let staging = staging.clone();
        let probe = probe.clone();
        Box::pin(async move {
            match event {
                nw_engine::ExecutionEvent::StagingIntent(intent) => {
                    assert!(
                        !std::path::Path::new(&intent.directory).exists(),
                        "Durable staging intent must precede workspace creation"
                    );
                    assert!(!std::path::Path::new(&intent.payload).exists());
                }
                nw_engine::ExecutionEvent::Prepared(args) => {
                    let mut current = staging.lock().unwrap();
                    if current.is_none() {
                        *current = args.last().map(std::path::PathBuf::from);
                    }
                }
                nw_engine::ExecutionEvent::Verifying => {
                    let path = staging.lock().unwrap().clone().unwrap();
                    let before = demux_packets(&probe, &path).await;
                    let (index, packet) = before
                        .iter()
                        .enumerate()
                        .find(|(_, packet)| packet["stream_index"] == 1)
                        .unwrap();
                    let number = |value: &serde_json::Value| {
                        value
                            .as_u64()
                            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                            .unwrap()
                    };
                    let offset = number(&packet["pos"]) + number(&packet["size"]) / 2;
                    use std::io::{Read, Seek, SeekFrom, Write};
                    let mut file = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&path)
                        .unwrap();
                    file.seek(SeekFrom::Start(offset)).unwrap();
                    let mut byte = [0u8];
                    file.read_exact(&mut byte).unwrap();
                    byte[0] ^= 1;
                    file.seek(SeekFrom::Start(offset)).unwrap();
                    file.write_all(&byte).unwrap();
                    file.sync_all().unwrap();
                    drop(file);
                    let mut after = demux_packets(&probe, &path).await;
                    assert!(
                        after[index]["data_hash"]
                            .as_str()
                            .unwrap()
                            .starts_with("SHA256:")
                    );
                    assert_ne!(after[index]["data_hash"], packet["data_hash"]);
                    after[index]["data_hash"] = packet["data_hash"].clone();
                    assert_eq!(after, before, "Only the selected packet payload changed");
                }
                _ => {}
            }
            Ok(())
        })
    });
    let rejected = engine
        .execute_observed(&corrupt_plan, token, "corrupt-fixture", observer)
        .await
        .unwrap_err();
    assert_eq!(rejected.code, "VERIFICATION_FAILED");
    assert_eq!(
        rejected.message,
        "Input 0 stream 2 packet payload, timing, flags or exposed side data changed"
    );
    assert!(
        !corrupt.exists(),
        "Structurally valid changed packet bytes must never publish"
    );
    (plan, clean)
}
