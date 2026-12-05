//! Hosted configured sparse selection based on independently inspected packet data.
use super::{Cli, fixture};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub async fn verify(cli: &Cli, media: &fixture::Media, scope: &str) {
    let root = media.directory.path().canonicalize().unwrap();
    let input = root.join("configured-sparse-source.mkv");
    let result = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&media.source)
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=12:sample_rate=32000",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.02:sample_rate=48000",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.07:sample_rate=48000",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=12:sample_rate=2000",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-map",
            "3:a:0",
            "-map",
            "4:a:0",
            "-c",
            "copy",
            "-disposition:a",
            "0",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:2",
            "language=fas",
            "-metadata:s:a:3",
            "language=jpn",
        ])
        .arg(&input)
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let actual = packet_facts(&media.bin, &input).await;
    assert_eq!(actual[&1].0, 768_000);
    assert_eq!(actual[&2].0, 1920);
    assert_eq!(actual[&3].0, 6720);
    assert_eq!(actual[&4].0, 48_000);
    assert!(actual[&1].1 > 11.9 && actual[&4].1 > 11.9);
    assert!(actual[&2].1 < 0.1 && actual[&3].1 < 0.1);
    let probe = fixture::probe(&media.bin, &input).await;
    assert!(
        probe["streams"][3]["duration"]
            .as_str()
            .is_none_or(|value| value == "N/A")
    );
    assert!(
        probe["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap()
            > 11.9
    );

    let (review, asset, output) = review_sparse(cli, &root, &input, "f02-sparse-main", scope).await;
    assert_eq!(retained_indices(&review), [0, 1, 3]);
    let manual_indices = vec![1, 3];
    let mut manual = nw_domain::mux::CleanIntent::preserving_all();
    manual.audio_selection.selector = nw_domain::mux::Selector::SourceIndices {
        values: manual_indices.clone(),
    };
    manual.audio_selection.no_match = nw_domain::mux::NoMatch::Reject;
    manual.audio_order = manual_indices;
    manual.subtitle_selection.selector = nw_domain::mux::Selector::None;
    let equivalent = cli
        .query(
            "streams.clean",
            json!({"asset_id":asset,"output":output,"intent":manual}),
        )
        .await;
    assert_eq!(review["hash"], equivalent["hash"]);
    let accepted = cli
        .mutation(
            scope,
            "f02-sparse-main-submit",
            "jobs.submit",
            json!({"plan_id":review["id"],"plan_hash":review["hash"]}),
        )
        .await;
    assert_eq!(accepted["ok"], true, "{accepted}");
    let outcome = cli
        .completed(accepted["result"]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(outcome["state"], "succeeded", "{outcome}");
    assert!(
        outcome["verification"]
            .as_str()
            .unwrap()
            .contains("Full packet read:")
    );
    let saved = fixture::probe(&media.bin, &output).await;
    assert_eq!(saved["streams"].as_array().unwrap().len(), 3);
    assert_eq!(saved["streams"][1]["tags"]["language"], "eng");
    assert_eq!(saved["streams"][2]["tags"]["language"], "fas");

    let all_sparse = root.join("configured-sparse-fallback-source.mkv");
    let result = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&input)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:1",
            "-map",
            "0:a:3",
            "-c",
            "copy",
            "-disposition:a",
            "0",
        ])
        .arg(&all_sparse)
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let actual = packet_facts(&media.bin, &all_sparse).await;
    assert_eq!(actual[&1].0, 1920);
    assert_eq!(actual[&2].0, 48_000);
    assert!(actual[&2].1 > 11.9);
    let (fallback, _, _) =
        review_sparse(cli, &root, &all_sparse, "f02-sparse-fallback", scope).await;
    assert_eq!(retained_indices(&fallback), [0, 2]);
}

async fn review_sparse(
    cli: &Cli,
    root: &Path,
    input: &Path,
    id: &str,
    scope: &str,
) -> (Value, String, std::path::PathBuf) {
    let asset = cli
        .mutation(scope, id, "assets.register", json!({"path":input}))
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset = asset["result"]["id"].as_str().unwrap().to_owned();
    let output_name = format!("{id}.mkv");
    let text = format!(
        "input_path={}\noutput_path={output_name}\noutput_format=n\nvideo_codec=copy\naudio_codec=copy\naudio_tracks=e\nsubtitle_tracks=none\n",
        input.file_name().unwrap().to_str().unwrap(),
    );
    let import = cli
        .query(
            "config.import.ffmwiz",
            json!({"source":text,"base_directory":root,"compatibility_profile":"ffmwiz_v1"}),
        )
        .await;
    assert_eq!(import["input_valid"], true, "{import}");
    let job = root.join(format!("{id}.json"));
    std::fs::write(&job, serde_json::to_vec(&import).unwrap()).unwrap();
    let (review, exit) = cli
        .human(&[
            "jobs",
            "plan",
            "--asset",
            &asset,
            "--file",
            job.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{review}");
    (review["result"].clone(), asset, root.join(output_name))
}

fn retained_indices(review: &Value) -> Vec<u64> {
    review["resolution"]["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stream| stream["index"].as_u64().unwrap())
        .collect()
}

async fn packet_facts(bin: &Path, path: &Path) -> BTreeMap<u64, (u64, f64)> {
    let captured = tokio::process::Command::new(bin.join("ffprobe"))
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_packets",
            "-show_entries",
            "packet=stream_index,pts_time,duration_time,size",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .output()
        .await
        .unwrap();
    assert!(
        captured.status.success() && captured.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&captured.stderr)
    );
    let observed: Value = serde_json::from_slice(&captured.stdout).unwrap();
    let mut measurements = BTreeMap::<u64, (u64, f64, f64)>::new();
    for row in observed["packets"].as_array().unwrap() {
        let index = row["stream_index"].as_u64().unwrap();
        let size = row["size"].as_str().unwrap().parse::<u64>().unwrap();
        let start = row["pts_time"].as_str().unwrap().parse::<f64>().unwrap();
        let duration = row["duration_time"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        let observed = measurements.entry(index).or_insert((0, start, start));
        observed.0 += size;
        observed.1 = observed.1.min(start);
        observed.2 = observed.2.max(start + duration);
    }
    measurements
        .into_iter()
        .map(|(index, (bytes, start, end))| (index, (bytes, end - start)))
        .collect()
}
