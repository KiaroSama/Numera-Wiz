//! Hosted copy-only config proof with real duplicate and distinct authored audio tracks.
use super::{Cli, fixture};
use serde_json::{Value, json};
use std::{io::Write, path::Path};

pub async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
    let root = media.directory.path().canonicalize().unwrap();
    let path = root.join("configured-duplicate-input.mkv");
    let output = root.join("configured-duplicate-output.mkv");
    let result = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&media.source)
        .args(["-itsoffset", "0.25", "-i"])
        .arg(&media.source)
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.02:sample_rate=48000",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-map",
            "0:a:0",
            "-map",
            "0:a:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-map",
            "2:a:0",
            "-c",
            "copy",
            "-disposition:a",
            "0",
            "-metadata:s:a:2",
            "language=fas",
            "-metadata:s:a:4",
            "language=eng",
            "-metadata:s:a:5",
            "language=eng",
        ])
        .arg(&path)
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let asset = cli
        .mutation(
            scope,
            "f02-config-audio-asset",
            "assets.register",
            json!({"path":path}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset = asset["result"]["id"].as_str().unwrap();

    let source = concat!(
        "input_path=configured-duplicate-input.mkv\noutput_path=configured-duplicate-output.mkv\n",
        "output_format=n\nvideo_codec=copy\naudio_codec=copy\n",
        "audio_tracks=d\ndetect_duplicate_audio=y\nsubtitle_tracks=none\n",
    );
    let config = root.join("configured-duplicate.env");
    let job = root.join("configured-duplicate.json");
    std::fs::write(&config, source).unwrap();
    let (imported, exit) = cli
        .human(&[
            "config",
            "import-ffmwiz",
            "--input",
            config.to_str().unwrap(),
            "--out",
            job.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{imported}");
    assert_eq!(imported["result"]["input_valid"], true);
    let request = [
        "jobs",
        "plan",
        "--asset",
        asset,
        "--file",
        job.to_str().unwrap(),
    ];
    let (review, exit) = cli.human(&request).await;
    assert_eq!(exit, 0, "{review}");
    let review = &review["result"];
    let expected: Vec<u32> = vec![1, 3, 4, 5, 6];
    let mut manual = nw_domain::mux::CleanIntent::preserving_all();
    manual.audio_selection.selector = nw_domain::mux::Selector::SourceIndices {
        values: expected.clone(),
    };
    manual.audio_selection.no_match = nw_domain::mux::NoMatch::Reject;
    manual.audio_order = expected;
    manual.subtitle_selection.selector = nw_domain::mux::Selector::None;
    let equivalent = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset,"output":output,"intent":manual}),
        )
        .await;
    assert_eq!(review["hash"], equivalent["hash"]);
    let retained = review["resolution"]["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stream| stream["index"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(retained, [0, 1, 3, 4, 5, 6]);

    let denied_profile = json!({
        "name":"no-f02-detector","expected_revision":null,"enabled":true,
        "mode":"operate","owned_object_access":true,
        "allowed_command_ids":["jobs.plan","streams.clean"],
        "object_grants":[],"read_roots":[root],"write_roots":[root]
    });
    let accepted = cli
        .mutation(
            scope,
            "f02-denied-profile",
            "access.profiles.put",
            denied_profile,
        )
        .await;
    assert_eq!(accepted["ok"], true, "{accepted}");
    let mut denied_args = vec!["--access-profile", "no-f02-detector"];
    denied_args.extend(request);
    let (denied, exit) = cli.human(&denied_args).await;
    assert_ne!(exit, 0);
    assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");
    assert!(
        denied["error"]["message"]
            .as_str()
            .unwrap()
            .contains("media.analyze.audio_tracks")
    );

    let accepted = cli
        .mutation(
            scope,
            "f02-config-audio-submit",
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
    assert_eq!(accepted["ok"], true, "{accepted}");
    let completed = cli
        .completed(accepted["result"]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(completed["state"], "succeeded", "{completed}");
    assert!(
        completed["verification"]
            .as_str()
            .unwrap()
            .contains("Full packet read:")
    );
    let probed = fixture::probe(&media.bin, &output).await;
    let languages = probed["streams"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|stream| stream["tags"]["language"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(languages, ["eng", "fas", "eng", "eng", "eng"]);

    verify_combined(cli, media, scope, &root, asset, source).await;

    let changed = root.join("configured-duplicate-changed.mkv");
    std::fs::write(
        &config,
        source.replace(
            "configured-duplicate-output.mkv",
            "configured-duplicate-changed.mkv",
        ),
    )
    .unwrap();
    let changed_job = root.join("configured-duplicate-changed.json");
    let (changed_import, exit) = cli
        .human(&[
            "config",
            "import-ffmwiz",
            "--input",
            config.to_str().unwrap(),
            "--out",
            changed_job.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{changed_import}");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(&[0])
        .unwrap();
    let (rejected, exit) = cli
        .human(&[
            "jobs",
            "plan",
            "--asset",
            asset,
            "--file",
            changed_job.to_str().unwrap(),
        ])
        .await;
    assert_ne!(exit, 0);
    assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED");
    assert!(!changed.exists());
}

async fn verify_combined(
    cli: &Cli,
    media: &fixture::Media,
    scope: &str,
    root: &Path,
    asset: &str,
    source: &str,
) {
    let output = root.join("configured-combined-output.mkv");
    let mut reviews = Vec::new();
    for mode in ["de", "ed"] {
        let text = source
            .replace("audio_tracks=d\n", &format!("audio_tracks={mode}\n"))
            .replace(
                "configured-duplicate-output.mkv",
                "configured-combined-output.mkv",
            );
        let imported = cli
            .query(
                "config.import.ffmwiz",
                json!({
                    "source":text,"base_directory":root,"compatibility_profile":"ffmwiz_v1"
                }),
            )
            .await;
        assert_eq!(imported["input_valid"], true, "{imported}");
        let job = root.join(format!("combined-{mode}.json"));
        std::fs::write(&job, serde_json::to_vec(&imported).unwrap()).unwrap();
        let (response, exit) = cli
            .human(&[
                "jobs",
                "plan",
                "--asset",
                asset,
                "--file",
                job.to_str().unwrap(),
            ])
            .await;
        assert_eq!(exit, 0, "{response}");
        let review = response["result"].clone();
        let retained: Vec<_> = review["resolution"]["streams"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stream| stream["index"].as_u64().unwrap())
            .collect();
        assert_eq!(retained, [0, 1, 3, 4]);
        reviews.push(review);
    }
    assert_eq!(reviews[0]["hash"], reviews[1]["hash"]);
    let mut intent = nw_domain::mux::CleanIntent::preserving_all();
    intent.audio_selection.selector = nw_domain::mux::Selector::SourceIndices {
        values: vec![1, 3, 4],
    };
    intent.audio_selection.no_match = nw_domain::mux::NoMatch::Reject;
    intent.audio_order = vec![1, 3, 4];
    intent.subtitle_selection.selector = nw_domain::mux::Selector::None;
    let equivalent = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset,"output":output,"intent":intent}),
        )
        .await;
    assert_eq!(reviews[0]["hash"], equivalent["hash"]);
    let accepted = cli
        .mutation(
            scope,
            "f02-combined-submit",
            "jobs.submit",
            json!({
                "plan_id":reviews[0]["id"],"plan_hash":reviews[0]["hash"]
            }),
        )
        .await;
    assert_eq!(accepted["ok"], true, "{accepted}");
    let completed = cli
        .completed(accepted["result"]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(completed["state"], "succeeded", "{completed}");
    assert!(
        completed["verification"]
            .as_str()
            .unwrap()
            .contains("Full packet read:")
    );
    let probed: Value = fixture::probe(&media.bin, &output).await;
    let languages: Vec<_> = probed["streams"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|stream| stream["tags"]["language"].as_str().unwrap())
        .collect();
    assert_eq!(languages, ["eng", "fas", "eng"]);
}
