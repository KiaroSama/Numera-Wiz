//! A genuine finite public project compiler review using the actual hosted component profile.
use super::owner::Cli;
use nw_domain::commands::{ProjectRef, Request};
use serde_json::{Value, json};
#[path = "native_preview.rs"]
mod native_preview;

async fn edit(
    cli: &Cli,
    scope: &str,
    project: &str,
    revision: &str,
    key: &str,
    id: &str,
    params: Value,
) -> Value {
    let mut request = Request::query(id, params);
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some(revision.into()),
    });
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some(key.into());
    let response = cli.raw(&request).await;
    assert_eq!(
        response["ok"], true,
        "Public compiler fixture edit {id} ({key}) failed: {} {}",
        response["error"]["code"], response["error"]["message"]
    );
    assert!(response["receipt_id"].is_string());
    response["result"].clone()
}

pub struct FiniteTimeline {
    project: String,
    sequence: String,
}

pub async fn registered_timeline_frame(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    finite: &FiniteTimeline,
    wave_asset: &str,
) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

    let source = media
        .directory
        .path()
        .join("timeline-nonmatching-origins.mkv");
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=4:duration=1",
        "-f",
        "lavfi",
        "-i",
        "sine=440:r=48000:d=2",
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-vf",
        "setpts=PTS+1/TB",
        "-c:v",
        "ffv1",
        "-c:a",
        "pcm_s16le",
    ]
    .map(String::from)
    .to_vec();
    args.push(source.to_str().unwrap().into());
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        std::time::Duration::from_secs(10),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let asset = cli
        .mutation(
            scope,
            "timeline-preview-register",
            "assets.register",
            json!({"path":source}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset_id = asset["result"]["id"].as_str().unwrap();
    let asset = cli.query("assets.inspect", json!({"id":asset_id})).await;
    assert_eq!(asset["probe"]["stream_details"]["0"]["start_pts"], 1000);
    assert_eq!(asset["probe"]["stream_details"]["1"]["start_pts"], 0);
    let project = cli
        .mutation(
            scope,
            "timeline-preview-project",
            "projects.create",
            json!({"name":"Original clocks preview"}),
        )
        .await;
    assert_eq!(project["ok"], true, "{project}");
    let project_id = project["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project_id, "0", "timeline-preview-sequence", "sequences.create", json!({
        "name":"Three tracks", "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Background"},{"kind":"audio","name":"Audio"},{"kind":"video","name":"Picture"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let t = |num: u64, den: u64| json!({"num":num.to_string(),"den":den.to_string()});
    let zero = t(0, 1);
    for (index, (source, start, end, place)) in [
        (
            json!({"kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":t(4,1)}),
            zero.clone(),
            t(4, 1),
            zero.clone(),
        ),
        (
            json!({"kind":"registered","asset_id":asset_id,"stream_index":1}),
            zero.clone(),
            t(2, 1),
            zero.clone(),
        ),
        (
            json!({"kind":"registered","asset_id":asset_id,"stream_index":0}),
            t(1, 1),
            t(2, 1),
            t(1, 2),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        edit(cli, scope, project_id, &(index+1).to_string(), &format!("timeline-preview-clip-{index}"), "clips.place", json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][index]["id"],"source":source,
            "source_range":{"start":start,"end":end},"sequence_start":place,"collision":"reject"
        })).await;
    }
    native_preview::exercise(cli, project_id, sequence_id).await;
    let native = cli
        .human(&[
            "timeline",
            "preview-frame",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
        ])
        .await;
    assert_eq!(native.1, 0, "{}", native.0);
    let frame = &native.0["result"];
    let independent = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":2}),
        )
        .await;
    assert_eq!(frame["rgba_base64"], independent["rgba_base64"]);
    assert_eq!(frame["origin"]["asset_id"], asset_id);
    assert_eq!(frame["origin"]["stream_index"], 0);
    let (observed, code) = cli
        .human(&[
            "previews",
            "observe-timeline",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
        ])
        .await;
    assert_eq!(code, 0, "{observed}");
    let observed = &observed["result"];
    let metadata = &observed["metadata"];
    assert_eq!(metadata["timeline"]["origin"], frame["origin"]);
    assert_eq!(
        metadata["timeline"]["interval"],
        json!({"start":t(1,1),"end":t(5,4)})
    );
    assert_eq!(metadata["timeline"]["original_source_pts"], t(3, 2));
    assert_eq!(metadata["source_sha256"], frame["origin"]["source_sha256"]);
    assert_eq!(metadata["timing"]["pts"], t(1, 1));
    let png = STANDARD
        .decode(observed["png_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(metadata["encoded_sha256"], nw_domain::projects::hash(&png));
    let sample = media.directory.path().join("timeline-observed-frame.png");
    std::fs::write(&sample, png).unwrap();
    let pixels = tokio::process::Command::new(media.bin.join("ffmpeg"))
        .args(["-v", "error", "-f", "png_pipe", "-i"])
        .arg(&sample)
        .args([
            "-frames:v",
            "1",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .await
        .unwrap();
    assert!(
        pixels.status.success(),
        "{}",
        String::from_utf8_lossy(&pixels.stderr)
    );
    assert_eq!(STANDARD.encode(pixels.stdout), frame["rgba_base64"]);
    let exported_path = media.directory.path().join("sequence-poster.png");
    let (exported, status) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project_id,
            "--revision",
            "4",
            "--sequence",
            sequence_id,
            "--at",
            "1",
            "--out",
            exported_path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{exported}");
    let export = &exported["result"];
    let proof = &export["metadata"];
    assert_eq!(proof["width"], 64);
    assert_eq!(proof["height"], 48);
    assert_eq!(proof["display_profile"], "timeline_export_rgba8");
    assert!(proof["timeline"]["original_source_pts"].is_null());
    assert_eq!(proof["timeline"]["mapped_source_pts"], t(3, 2));
    assert_eq!(proof["source_sha256"], metadata["source_sha256"]);
    assert_ne!(proof["graph_sha256"], metadata["graph_sha256"]);
    let bytes = std::fs::read(&exported_path).unwrap();
    assert_eq!(proof["encoded_sha256"], nw_domain::projects::hash(&bytes));
    assert_eq!(STANDARD.encode(&bytes), export["png_base64"]);
    for (at, kind, rgba) in [
        ("1/4", "solid_color", [51, 102, 204, 255]),
        ("4", "gap", [0, 0, 0, 255]),
    ] {
        let (response, exit) = cli
            .human(&[
                "timeline",
                "preview-frame",
                "--project",
                project_id,
                "--revision",
                "4",
                "--sequence",
                sequence_id,
                "--at",
                at,
            ])
            .await;
        assert_eq!(exit, 0, "{response}");
        let pixels = STANDARD
            .decode(response["result"]["rgba_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(pixels.len(), nw_domain::preview::RGBA_BYTES);
        assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| pixel == &rgba));
        assert_eq!(response["result"]["origin"]["kind"], kind);
    }
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let response = sdk.call_tool(CallToolRequestParams::new("timeline.preview_frame").with_arguments(
        rmcp::object!({"params":{"sequence_id":sequence_id,"revision":"4","at":t(1,1)},"context":{"project":{"id":project_id}}}),
    )).await.unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(&response["structuredContent"]["result"], frame);
    let poster = sdk
        .call_tool(
            CallToolRequestParams::new(nw_domain::preview::FRAME_EXPORT_COMMAND).with_arguments(
                rmcp::object!({
                    "params":{"sequence_id":sequence_id,"revision":"4","at":t(1,1)},
                    "context":{"project":{"id":project_id}},
                }),
            ),
        )
        .await
        .unwrap();
    let poster = serde_json::to_value(poster).unwrap();
    assert_eq!(poster["structuredContent"]["ok"], true, "{poster}");
    assert_eq!(poster["content"][0]["mimeType"], "image/png");
    assert_eq!(poster["content"][0]["data"], export["png_base64"]);
    assert_eq!(
        poster["structuredContent"]["result"]["graph_sha256"],
        proof["graph_sha256"]
    );
    let params = |revision, at| {
        json!({
            "kind":"still","target":{"kind":"timeline_frame","project_id":project_id,
                "sequence_id":sequence_id,"revision":revision,"at":at},
            "frame_selection":"exact_sequence_grid","source_policy":"original_required",
            "display_profile":"timeline_monitor_rgba8","fit":"contain",
            "encoding":{"format":"png"},"delivery":"inline"
        })
    };
    let response = sdk
        .call_tool(
            CallToolRequestParams::new("previews.observe")
                .with_arguments(rmcp::object!({"params":params("4",t(1,1))})),
        )
        .await
        .unwrap();
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["structuredContent"]["ok"], true, "{response}");
    assert_eq!(response["content"][0]["type"], "image");
    assert_eq!(response["content"][0]["mimeType"], "image/png");
    assert_eq!(response["content"][0]["data"], observed["png_base64"]);
    for field in [
        "target",
        "timing",
        "timeline",
        "source_sha256",
        "graph_sha256",
        "encoded_sha256",
    ] {
        assert_eq!(
            response["structuredContent"]["result"][field],
            metadata[field]
        );
    }
    let stale = cli
        .raw(&Request::query("previews.observe", params("3", t(1, 1))))
        .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let gap = cli.query("previews.observe", params("4", t(4, 1))).await;
    assert_eq!(gap["metadata"]["timeline"]["origin"]["kind"], "gap");
    assert!(gap["metadata"]["source_sha256"].is_null());
    sdk.cancel().await.unwrap();
    verify_cadence_resampled_frame(cli, scope, media, asset_id, &source).await;
    verify_slipped_registered_picture(cli, scope, media, wave_asset).await;
    accepted_mixed_timeline(cli, project_id, sequence_id, finite).await;
    sequence_markers(cli, project_id, sequence_id).await;
    let placed = edit(
        cli,
        scope,
        project_id,
        "8",
        "wave-cue-occurrence",
        "clips.place",
        json!({
            "sequence_id":sequence_id, "track_id":sequence["created"]["tracks"][1]["id"],
            "source":{"kind":"registered","asset_id":wave_asset,"stream_index":0},
            "source_range":{"start":t(1,4),"end":t(3,4)},
            "sequence_start":t(3,1),"collision":"reject"
        }),
    )
    .await;
    let clip = placed["created"]["clip_ids"][0].as_str().unwrap();
    assert_eq!(placed["revision"], "9");
    let (response, code) = cli
        .human(&[
            "markers",
            "wave-projection",
            "--project",
            project_id,
            "--clip",
            clip,
            "--revision",
            "9",
        ])
        .await;
    assert_eq!(code, 0, "{}", response["error"]);
    assert_eq!(response["result"]["asset_id"], wave_asset);
    assert_eq!(response["result"]["clip_id"], clip);
    assert_eq!(
        response["result"]["cues"],
        json!([{
            "original":{"id":7,"sample_offset":24000,"sample_count":12000,"label":"نشانهٔ موسیقی"},
            "source_start":t(1,2), "source_end":t(3,4),
            "sequence_start":t(13,4), "sequence_end":t(7,2),
        }])
    );
    let (stale, code) = cli
        .human(&[
            "markers",
            "wave-projection",
            "--project",
            project_id,
            "--clip",
            clip,
            "--revision",
            "8",
        ])
        .await;
    assert_ne!(code, 0);
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let projected = sdk.call_tool(CallToolRequestParams::new("markers.wave_projection").with_arguments(
        rmcp::object!({"params":{"clip_id":clip,"revision":"9"},"context":{"project":{"id":project_id}}}),
    )).await.unwrap();
    let projected = serde_json::to_value(projected).unwrap();
    assert_eq!(projected["structuredContent"]["ok"], true, "{projected}");
    assert_eq!(projected["structuredContent"]["result"], response["result"]);
    sdk.cancel().await.unwrap();
}

async fn verify_cadence_resampled_frame(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    asset: &str,
    original: &std::path::Path,
) {
    let response = cli
        .mutation(
            scope,
            "still-cadence-project",
            "projects.create",
            json!({"name":"Still cadence fixture"}),
        )
        .await;
    assert_eq!(response["ok"], true, "{response}");
    let project = response["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project, "0", "still-cadence-sequence", "sequences.create", json!({
        "name":"8 fps sequence", "settings":{"width":64,"height":48,"frame_rate":{"num":"8","den":"1"},
            "sample_rate":48000,"audio_layout":"mono"}, "tracks":[{"kind":"video","name":"Picture"}],
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    edit(
        cli,
        scope,
        project,
        "1",
        "still-cadence-source",
        "clips.place",
        json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"registered","asset_id":asset,"stream_index":0},
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject",
        }),
    )
    .await;

    // The pinned original runs at 4 fps: its first two picture timestamps
    // are 1 and 5/4. The requested 8 fps output at 1/8 duplicates the first
    // picture, even though no original picture exists at the mapped 9/8.
    let poster = media
        .directory
        .path()
        .join("sequence-cadence-duplicate.png");
    let (result, code) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project,
            "--sequence",
            sequence_id,
            "--revision",
            "2",
            "--at",
            "1/8",
            "--out",
            poster.to_str().unwrap(),
        ])
        .await;
    assert_eq!(code, 0, "{result}");
    assert_eq!(
        result["result"]["metadata"]["timeline"]["mapped_source_pts"],
        json!({"num":"9","den":"8"})
    );
    assert!(result["result"]["metadata"]["timeline"]["original_source_pts"].is_null());
    async fn decoded(ffmpeg: &std::path::Path, input: &std::path::Path) -> Vec<u8> {
        let output = tokio::process::Command::new(ffmpeg)
            .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
            .arg(input)
            .args([
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-c:v",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }
    let tool = media.bin.join("ffmpeg");
    let actual = decoded(&tool, &poster).await;
    assert_eq!(actual.len(), 64 * 48 * 4);
    assert_eq!(actual, decoded(&tool, original).await);
}

async fn sequence_markers(cli: &Cli, project: &str, sequence: &str) {
    let (issued, code) = cli
        .human(&["access", "replay-scope", "create", "--json"])
        .await;
    assert_eq!(code, 0);
    let scope = issued["result"]["replay_scope"].as_str().unwrap();
    let (placed, code) = cli
        .human(&[
            "markers",
            "place",
            "--project",
            project,
            "--expected-revision",
            "4",
            "--sequence",
            sequence,
            "--name",
            "نشانه é",
            "--at",
            "1/4",
            "--length",
            "1/2",
            "--color",
            "violet",
            "--comment",
            " =1+1, \"حفظ\"\nline 2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "sequence-grid-marker",
            "--request-id",
            "sequence-grid-marker",
        ])
        .await;
    assert_eq!(code, 0, "{}", placed["error"]);
    let id = &placed["result"]["created"]["marker_id"];
    assert_eq!(placed["result"]["revision"], "5");
    let query = |revision| {
        let mut request = Request::query(
            "sequences.inspect",
            json!({
                "projection":"marker_page","sequence_id":sequence,"revision":revision,
            }),
        );
        request.project = Some(ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        request
    };
    let first = cli.raw(&query("5")).await;
    assert_eq!(first["ok"], true, "{}", first["error"]);
    assert_eq!(
        first["result"]["items"],
        json!([{
            "id":id,"name":"نشانه é","at":{"num":"1","den":"4"},
            "length":{"num":"1","den":"2"},"color":"violet",
            "comment":" =1+1, \"حفظ\"\nline 2",
        }])
    );
    verify_marker_csv(
        cli,
        project,
        sequence,
        id.as_str().unwrap(),
        &first["result"]["items"][0],
    )
    .await;
    edit(
        cli,
        scope,
        project,
        "5",
        "sequence-marker-undo",
        "history.undo",
        json!({}),
    )
    .await;
    assert_eq!(cli.raw(&query("6")).await["result"]["items"], json!([]));
    edit(
        cli,
        scope,
        project,
        "6",
        "sequence-marker-redo",
        "history.redo",
        json!({}),
    )
    .await;
    assert_eq!(
        cli.raw(&query("7")).await["result"]["items"],
        first["result"]["items"]
    );
    edit(
        cli,
        scope,
        project,
        "7",
        "sequence-marker-remove",
        "markers.remove",
        json!({
            "sequence_id":sequence,"marker_id":id,
        }),
    )
    .await;
    assert_eq!(cli.raw(&query("8")).await["result"]["items"], json!([]));
}

async fn verify_marker_csv(cli: &Cli, project: &str, sequence: &str, marker: &str, item: &Value) {
    use nw_domain::projects::{EntityId, ProjectId, Revision, marker_csv, views::MarkerSummary};
    let output = cli
        .data
        .parent()
        .unwrap()
        .join(format!("{project}-markers.csv"));
    let (observed, exit) = cli
        .human(&[
            "markers",
            "export",
            "--project",
            project,
            "--sequence",
            sequence,
            "--revision",
            "5",
            "--marker",
            marker,
            "--out",
            output.to_str().unwrap(),
        ])
        .await;
    assert_eq!(exit, 0, "{observed}");
    assert!(observed["receipt_id"].is_null());
    let result = &observed["result"];
    assert_eq!(
        result["selection"],
        json!({"sequence_id":sequence,"revision":"5","marker_ids":[marker],"format":"csv"})
    );
    assert_eq!(result["marker_ids"], json!([marker]));
    assert_eq!(result["frame_rate"], json!({"num":"4","den":"1"}));
    let doc = result["document"].as_str().unwrap();
    let bytes = std::fs::read(output).unwrap();
    assert_eq!(bytes, doc.as_bytes());
    assert_eq!(result["document_sha256"], nw_domain::projects::hash(&bytes));
    let row = format!(
        "\"{sequence}\",\"Three tracks\",\"{marker}\",\"نشانه é\",\"' =1+1, \"\"حفظ\"\"\nline 2\",\"standard\",\"violet\",\"1/4\",\"3/4\",\"1/2\",\"1\",\"3\",\"2\",\"4/1\",\"4\",\"00:00:00:01\",\"00:00:00:03\"\r\n"
    );
    assert!(doc.ends_with(&row), "{doc:?}");
    let first: MarkerSummary = serde_json::from_value(item.clone()).unwrap();
    let mut second = first.clone();
    second.id = EntityId::parse("00000000-0000-4000-8000-000000000057").unwrap();
    second.at = nw_domain::time::Rational::new(1, 1).unwrap();
    second.name = "'Second".into();
    let selection = marker_csv::Input {
        sequence_id: EntityId::parse(sequence).unwrap(),
        revision: Revision::parse("5").unwrap(),
        marker_ids: vec![second.id.clone(), first.id.clone()],
        format: marker_csv::Format::Csv,
    };
    let ordered = marker_csv::export(
        ProjectId::parse(project).unwrap(),
        selection,
        "Three tracks",
        nw_domain::time::Rational::new(4, 1).unwrap(),
        vec![second.clone(), first.clone()],
    )
    .unwrap();
    assert_eq!(ordered.marker_ids, vec![first.id, second.id]);
    assert!(ordered.document.contains("\"''Second\""));
}

async fn verify_slipped_registered_picture(
    cli: &Cli,
    scope: &str,
    media: &super::fixture::Media,
    wave_asset: &str,
) {
    let original = media.directory.path().join("slip-nonzero-clock.mp4");
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x48:rate=4:duration=2",
        "-vf",
        "setpts=PTS+1/TB",
        "-c:v",
        "mpeg4",
        "-threads:v",
        "1",
        "-bf",
        "0",
        "-video_track_timescale",
        "16384",
        original.to_str().unwrap(),
    ]
    .map(str::to_owned);
    nw_platform::process::run(
        &media.bin.join("ffmpeg"),
        &args,
        std::time::Duration::from_secs(10),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let asset = cli
        .mutation(
            scope,
            "slip-clock-register",
            "assets.register",
            json!({"path":original}),
        )
        .await;
    assert_eq!(asset["ok"], true, "{asset}");
    let asset_id = asset["result"]["id"].as_str().unwrap();
    let inspected = cli.query("assets.inspect", json!({"id":asset_id})).await;
    let clock = &inspected["probe"]["stream_details"]["0"];
    assert_eq!(clock["time_base"], "1/16384");
    assert_eq!(clock["start_pts"], 16384);
    assert_eq!(clock["duration_ts"], 32768);
    let created = cli
        .mutation(
            scope,
            "slip-clock-project",
            "projects.create",
            json!({"name":"Slip on original clock"}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(cli, scope, project, "0", "slip-create-sequence", "sequences.create", json!({
        "name":"Slip picture", "settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Video"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let placed = edit(
        cli,
        scope,
        project,
        "1",
        "slip-place-original",
        "clips.place",
        json!({
            "sequence_id":sequence_id,"track_id":sequence["created"]["tracks"][0]["id"],
            "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"3","den":"2"}},
            "sequence_start":{"num":"0","den":"1"},"collision":"reject"
        }),
    )
    .await;
    let clip = placed["created"]["clip_ids"][0].as_str().unwrap();
    let (slipped, exit) = cli
        .human(&[
            "clips",
            "slip",
            "--clip",
            clip,
            "--delta",
            "-1",
            "--project",
            project,
            "--expected-revision",
            "2",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "slip-clock-earlier",
        ])
        .await;
    assert_eq!(exit, 0, "{slipped}");
    assert_eq!(slipped["result"]["changed_ids"], json!([clip]));
    let earlier = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":0}),
        )
        .await;
    let later = cli
        .query(
            "media.preview_frame",
            json!({"asset_id":asset_id,"stream_index":0,"frame":4}),
        )
        .await;
    assert_ne!(earlier["rgba_base64"], later["rgba_base64"]);
    for (revision, frame) in [("3", &earlier), ("4", &later)] {
        if revision == "4" {
            edit(
                cli,
                scope,
                project,
                "3",
                "slip-clock-undo",
                "history.undo",
                json!({}),
            )
            .await;
        }
        let (observed, status) = cli
            .human(&[
                "timeline",
                "preview-frame",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence_id,
                "--at",
                "0",
            ])
            .await;
        assert_eq!(status, 0, "{observed}");
        assert_eq!(observed["result"]["origin"]["clip_id"], clip);
        assert_eq!(observed["result"]["rgba_base64"], frame["rgba_base64"]);
    }
    let film = edit(cli, scope, project, "4", "edl-create-sequence", "sequences.create", json!({
        "name":"CMX cuts", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"}]
    })).await;
    let film_id = film["created"]["sequence_id"].as_str().unwrap();
    let film_track = film["created"]["tracks"][0]["id"].as_str().unwrap();
    edit(
        cli,
        scope,
        project,
        "5",
        "edl-place-picture",
        "clips.place",
        json!({
            "sequence_id":film_id,"track_id":film_track,
            "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
            "source_range":{"start":{"num":"1","den":"1"},"end":{"num":"3","den":"2"}},
            "sequence_start":{"num":"1","den":"2"},"collision":"reject"
        }),
    )
    .await;
    let destination = media.directory.path().join("cuts.edl");
    let args = [
        "timeline",
        "export-edl",
        "--project",
        project,
        "--revision",
        "6",
        "--sequence",
        film_id,
        "--track",
        film_track,
        "--end",
        "1",
        "--out",
        destination.to_str().unwrap(),
    ];
    let (edl, status) = cli.human(&args).await;
    assert_eq!(status, 0, "{edl}");
    let edl = &edl["result"];
    assert_eq!(edl["reels"][0]["asset_id"], asset_id);
    let text = edl["document"].as_str().unwrap();
    assert_eq!(
        text,
        concat!(
            "TITLE: NUMERA WIZ\nFCM: NON-DROP FRAME\n\n",
            "001  BL       V     C        00:00:00:00 00:00:00:12 00:00:00:00 00:00:00:12\n",
            "002  R0000001 V     C        00:00:01:00 00:00:01:12 00:00:00:12 00:00:01:00\n",
        )
    );
    assert_eq!(
        edl["document_sha256"],
        nw_domain::projects::hash(text.as_bytes())
    );
    assert_eq!(std::fs::read(&destination).unwrap(), text.as_bytes());
    std::fs::write(&destination, b"keep the existing cut list").unwrap();
    let (refusal, status) = cli.human(&args).await;
    assert_ne!(status, 0, "{refusal}");
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        b"keep the existing cut list"
    );

    let target = edit(cli, scope, project, "6", "edl-create-target", "sequences.create", json!({
        "name":"Imported CMX cuts", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"}]
    })).await;
    let target_id = target["created"]["sequence_id"].as_str().unwrap();
    let target_track = target["created"]["tracks"][0]["id"].as_str().unwrap();
    let reel_file = media.directory.path().join("reels.json");
    std::fs::write(&destination, text.as_bytes()).unwrap();
    let mut wrong_reels = edl["reels"].clone();
    wrong_reels[0]["content_sha256"] = json!("0".repeat(64));
    std::fs::write(&reel_file, serde_json::to_vec(&wrong_reels).unwrap()).unwrap();
    let import = |revision: &'static str, key: &'static str| {
        [
            "timeline",
            "import-edl",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--sequence",
            target_id,
            "--track",
            target_track,
            "--fps",
            "24",
            "--file",
            destination.to_str().unwrap(),
            "--reels",
            reel_file.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let (rejected, status) = cli.human(&import("7", "edl-reject-mismatched-reel")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "SOURCE_CHANGED");
    std::fs::write(&reel_file, serde_json::to_vec(&edl["reels"]).unwrap()).unwrap();
    std::fs::write(&destination, text.replacen("00:00:00:00", "::00:00:00:", 1)).unwrap();
    let (rejected, status) = cli.human(&import("7", "edl-reject-invalid-timecode")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "EDL_INVALID");
    std::fs::write(&destination, text.as_bytes()).unwrap();
    let (accepted, status) = cli.human(&import("7", "edl-apply")).await;
    assert_eq!(status, 0, "{accepted}");
    assert_eq!(accepted["result"]["revision"], "8");
    assert_eq!(
        accepted["result"]["created"]["document_sha256"],
        edl["document_sha256"]
    );
    assert_eq!(
        accepted["result"]["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (rejected, status) = cli.human(&import("8", "edl-reject-overlay")).await;
    assert_ne!(status, 0, "{rejected}");
    assert_eq!(rejected["error"]["code"], "CLIP_COLLISION");
    for revision in ["8", "9", "10"] {
        if revision == "9" {
            edit(
                cli,
                scope,
                project,
                "8",
                "edl-undo",
                "history.undo",
                json!({}),
            )
            .await;
        } else if revision == "10" {
            edit(
                cli,
                scope,
                project,
                "9",
                "edl-redo",
                "history.redo",
                json!({}),
            )
            .await;
        }
        let (exported, status) = cli
            .human(&[
                "timeline",
                "export-edl",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                target_id,
                "--track",
                target_track,
                "--end",
                "1",
            ])
            .await;
        assert_eq!(status, 0, "{exported}");
        let result = &exported["result"];
        if revision == "9" {
            assert!(result["reels"].as_array().unwrap().is_empty());
            assert!(result["document"].as_str().unwrap().contains("00:00:01:00"));
        } else {
            assert_eq!(result["document"], edl["document"]);
            assert_eq!(result["reels"], edl["reels"]);
        }
    }
    otio_round_trip(
        cli,
        scope,
        project,
        film_id,
        film_track,
        media.directory.path(),
        wave_asset,
    )
    .await;
    verify_slid_registered_picture(cli, scope, project, asset_id, &later).await;
}

async fn verify_slid_registered_picture(
    cli: &Cli,
    scope: &str,
    project: &str,
    asset_id: &str,
    source_frame: &Value,
) {
    let mut summary = Request::query("projects.inspect", json!({"projection":"summary"}));
    summary.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let summary = cli.raw(&summary).await;
    assert_eq!(summary["ok"], true, "{summary}");
    let base = summary["result"]["project_revision"].as_str().unwrap();
    let parent = summary["result"]["root_bin_id"].as_str().unwrap();
    let (bin, status) = cli
        .human(&[
            "bins",
            "add",
            "--parent",
            parent,
            "--name",
            "Exchange reviews",
            "--project",
            project,
            "--expected-revision",
            base,
            "--replay-scope",
            scope,
            "--idempotency-key",
            "exchange-review-bin",
        ])
        .await;
    assert_eq!(status, 0, "{bin}");
    assert!(bin["result"]["created"]["bin_id"].is_string());
    let base = bin["result"]["revision"].as_str().unwrap();
    let sequence = edit(cli, scope, project, base, "slide-sequence", "sequences.create", json!({
        "name":"Slide picture","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"Picture"}]
    })).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let track_id = sequence["created"]["tracks"][0]["id"].as_str().unwrap();
    let quarter_ticks = |ticks: i64| nw_domain::time::Rational::new(ticks, 4).unwrap();
    let mut revision = sequence["revision"].as_str().unwrap().to_owned();
    let mut clips = Vec::new();
    for (side, (start, end, sequence_start)) in
        [(4, 6, 0), (4, 5, 2), (4, 7, 3)].into_iter().enumerate()
    {
        let placed = edit(
            cli,
            scope,
            project,
            &revision,
            &format!("slide-place-{side}"),
            "clips.place",
            json!({
                "sequence_id":sequence_id,"track_id":track_id,
                "source":{"kind":"registered","asset_id":asset_id,"stream_index":0},
                "source_range":{"start":quarter_ticks(start),"end":quarter_ticks(end)},
                "sequence_start":quarter_ticks(sequence_start),"collision":"reject"
            }),
        )
        .await;
        revision = placed["revision"].as_str().unwrap().into();
        clips.push(
            placed["created"]["clip_ids"][0]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    // Place uses the stream's probe-declared absolute window. Slip then selects
    // the right clip's first frames on the asset-relative presentation clock.
    let slipped = edit(
        cli,
        scope,
        project,
        &revision,
        "slide-right-to-first-frame",
        "clips.slip",
        json!({"clip_ids":[clips[2]],"delta":quarter_ticks(-4),"link_policy":"expand"}),
    )
    .await;
    let revision = slipped["revision"].as_str().unwrap();
    let args = |delta: &'static str, key: &'static str| {
        [
            "clips",
            "slide",
            "--left",
            &clips[0],
            "--clip",
            &clips[1],
            "--right",
            &clips[2],
            "--delta",
            delta,
            "--project",
            project,
            "--expected-revision",
            revision,
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let (failed, status) = cli.human(&args("-1/4", "slide-before-stream")).await;
    assert_ne!(status, 0, "{failed}");
    assert_eq!(failed["error"]["code"], "VALIDATION_ERROR");
    assert!(failed["receipt_id"].is_null());
    let (slid, status) = cli.human(&args("1/4", "slide-picture-right")).await;
    assert_eq!(status, 0, "{slid}");
    assert_eq!(slid["result"]["changed_ids"].as_array().unwrap().len(), 3);
    let (locked, status) = cli
        .human(&[
            "clips",
            "set-locked",
            "--clip",
            &clips[1],
            "--locked",
            "true",
            "--project",
            project,
            "--expected-revision",
            slid["result"]["revision"].as_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "slide-lock-picture",
        ])
        .await;
    assert_eq!(status, 0, "{locked}");
    assert_eq!(locked["result"]["changed_ids"], json!([clips[1]]));
    let (observed, status) = cli
        .human(&[
            "timeline",
            "preview-frame",
            "--project",
            project,
            "--revision",
            locked["result"]["revision"].as_str().unwrap(),
            "--sequence",
            sequence_id,
            "--at",
            "3/4",
        ])
        .await;
    assert_eq!(status, 0, "{observed}");
    assert_eq!(observed["result"]["origin"]["clip_id"], clips[1]);
    assert_eq!(
        observed["result"]["rgba_base64"],
        source_frame["rgba_base64"]
    );
}

async fn otio_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    film: &str,
    picture: &str,
    directory: &std::path::Path,
    wave_asset: &str,
) {
    let target = edit(cli, scope, project, "10", "otio-target", "sequences.create", json!({
        "name":"Imported OTIO", "settings":{"width":64,"height":48,"frame_rate":{"num":"24","den":"1"},"sample_rate":48000,"audio_layout":"mono"},
        "tracks":[{"kind":"video","name":"V1"},{"kind":"audio","name":"A1"}]
    })).await;
    let sequence = target["created"]["sequence_id"].as_str().unwrap();
    let video = target["created"]["tracks"][0]["id"].as_str().unwrap();
    let audio = target["created"]["tracks"][1]["id"].as_str().unwrap();
    let file = directory.join("timeline.otio");
    let bindings = directory.join("otio-sources.json");
    let (exported, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "11",
            "--sequence",
            film,
            "--track",
            picture,
            "--end",
            "3/2",
            "--out",
            file.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{exported}");
    let exported = &exported["result"];
    let text = exported["document"].as_str().unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), text.as_bytes());
    assert_eq!(
        exported["document_sha256"],
        nw_domain::projects::hash(text.as_bytes())
    );
    let document: Value = serde_json::from_str(text).unwrap();
    let items = &document["tracks"]["children"][0]["children"];
    assert_eq!(items[0]["OTIO_SCHEMA"], "Gap.1");
    assert_eq!(items[1]["OTIO_SCHEMA"], "Clip.2");
    assert_eq!(items[2]["OTIO_SCHEMA"], "Gap.1");
    assert_eq!(items[1]["source_range"]["start_time"]["value"], 24);
    let import = |revision: &'static str, key: &'static str| {
        [
            "timeline",
            "import-otio",
            "--project",
            project,
            "--expected-revision",
            revision,
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "2",
            "--file",
            file.to_str().unwrap(),
            "--sources",
            bindings.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            key,
        ]
    };
    let mut invalid = exported["sources"].clone();
    invalid[0]["content_sha256"] = json!("0".repeat(64));
    std::fs::write(&bindings, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let (refused, status) = cli.human(&import("11", "otio-wrong-media")).await;
    assert_ne!(status, 0);
    assert_eq!(refused["error"]["code"], "SOURCE_CHANGED");
    std::fs::write(&bindings, serde_json::to_vec(&exported["sources"]).unwrap()).unwrap();
    let (imported, status) = cli.human(&import("11", "otio-import")).await;
    assert_eq!(status, 0, "{imported}");
    assert_eq!(
        imported["result"]["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        imported["result"]["created"]["document_sha256"],
        exported["document_sha256"]
    );
    let (refused, status) = cli.human(&import("12", "otio-overlap")).await;
    assert_ne!(status, 0);
    assert_eq!(refused["error"]["code"], "CLIP_COLLISION");
    edit(
        cli,
        scope,
        project,
        "12",
        "otio-undo",
        "history.undo",
        json!({}),
    )
    .await;
    for revision in ["13", "14"] {
        if revision == "14" {
            edit(
                cli,
                scope,
                project,
                "13",
                "otio-redo",
                "history.redo",
                json!({}),
            )
            .await;
        }
        let (view, status) = cli
            .human(&[
                "timeline",
                "export-otio",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence,
                "--track",
                video,
                "--start",
                "2",
                "--end",
                "7/2",
            ])
            .await;
        assert_eq!(status, 0, "{view}");
        let view: Value =
            serde_json::from_str(view["result"]["document"].as_str().unwrap()).unwrap();
        let children = &view["tracks"]["children"][0]["children"];
        if revision == "13" {
            assert_eq!(children.as_array().unwrap().len(), 1);
            assert_eq!(children[0]["OTIO_SCHEMA"], "Gap.1");
        } else {
            assert_eq!(children, items);
        }
    }

    edit(
        cli,
        scope,
        project,
        "14",
        "otio-audio-source",
        "clips.place",
        json!({
            "sequence_id":sequence,"track_id":audio,
            "source":{"kind":"registered","asset_id":wave_asset,"stream_index":0},
            "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"48000"}},
            "sequence_start":{"num":"1","den":"48000"},"collision":"reject"
        }),
    )
    .await;
    let (exported_audio, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "15",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--end",
            "1/24",
        ])
        .await;
    assert_eq!(status, 0, "{exported_audio}");
    let exported_audio = &exported_audio["result"];
    let audio_text = exported_audio["document"].as_str().unwrap();
    let audio_document: Value = serde_json::from_str(audio_text).unwrap();
    let audio_track = &audio_document["tracks"]["children"][0];
    assert_eq!(audio_track["kind"], "Audio");
    assert_eq!(
        audio_track["children"][1]["source_range"]["duration"]["rate"],
        48000.0
    );
    assert_eq!(
        audio_track["children"][1]["source_range"]["duration"]["value"],
        1
    );
    let imported_audio = edit(
        cli,
        scope,
        project,
        "15",
        "otio-audio-import",
        "interchange.otio.import",
        json!({
            "sequence_id":sequence,"track_id":audio,"start":{"num":"1","den":"24"},
            "document":audio_text,"sources":exported_audio["sources"]
        }),
    )
    .await;
    assert_eq!(
        imported_audio["created"]["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (audio_round_trip, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "16",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "1/24",
            "--end",
            "1/12",
        ])
        .await;
    assert_eq!(status, 0, "{audio_round_trip}");
    let audio_round_trip: Value =
        serde_json::from_str(audio_round_trip["result"]["document"].as_str().unwrap()).unwrap();
    assert_eq!(&audio_round_trip["tracks"]["children"][0], audio_track);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        let evidence_dir = std::path::PathBuf::from(evidence_dir);
        std::fs::write(
            evidence_dir.join("picture-round-trip.otio"),
            text.as_bytes(),
        )
        .unwrap();
        std::fs::write(
            evidence_dir.join("audio-round-trip.otio"),
            audio_text.as_bytes(),
        )
        .unwrap();
    }
    let fcp7 = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n",
        "<xmeml version=\"5\"><sequence><name>Selected cuts</name><duration>36</duration>",
        "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>",
        "<media><video><track><clipitem id=\"cut1\">",
        "<name>Picture &#38; sound</name><start>12</start><end>24</end><in>24</in><out>36</out>",
        "<file id=\"file1\"><pathurl>file://localhost/example.mov</pathurl></file>",
        "</clipitem></track></video></media></sequence></xmeml>"
    );
    let mut sources = exported["sources"].clone();
    sources[0]["target_url"] = json!("file://localhost/example.mov");
    let mut external = Request::query(
        "interchange.fcp7.import",
        json!({
            "sequence_id":sequence,"track_id":video,"start":{"num":"4","den":"1"},
            "document":fcp7.replace("<!DOCTYPE xmeml>", "<!DOCTYPE xmeml SYSTEM \"https://invalid.example/xmeml.dtd\">"),
            "sources":sources
        }),
    );
    external.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("16".into()),
    });
    external.replay_scope = Some(scope.into());
    external.idempotency_key = Some("fcp7-external-doctype".into());
    let rejected = cli.raw(&external).await;
    assert_eq!(rejected["error"]["code"], "FCP7_INVALID");
    let imported = edit(
        cli,
        scope,
        project,
        "16",
        "fcp7-picture-import",
        "interchange.fcp7.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"4","den":"1"},
            "document":fcp7,"sources":sources}),
    )
    .await;
    assert_eq!(
        imported["created"]["document_sha256"],
        nw_domain::projects::hash(fcp7.as_bytes())
    );
    let (read_back, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "17",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "4",
            "--end",
            "11/2",
        ])
        .await;
    assert_eq!(status, 0, "{read_back}");
    let read_back: Value =
        serde_json::from_str(read_back["result"]["document"].as_str().unwrap()).unwrap();
    assert_eq!(&read_back["tracks"]["children"][0]["children"], items);
    let (xml, status) = cli
        .human(&[
            "timeline",
            "export-fcp7",
            "--project",
            project,
            "--revision",
            "17",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "4",
            "--end",
            "11/2",
        ])
        .await;
    assert_eq!(status, 0, "{xml}");
    let xml = &xml["result"];
    let body = xml["document"].as_str().unwrap();
    assert!(body.contains("<start>12</start><end>24</end><in>24</in><out>36</out>"));
    assert_eq!(
        xml["document_sha256"],
        nw_domain::projects::hash(body.as_bytes())
    );
    let replay = edit(
        cli,
        scope,
        project,
        "17",
        "fcp7-reimport",
        "interchange.fcp7.import",
        json!({
            "sequence_id":sequence,"track_id":video,"start":{"num":"6","den":"1"},
            "document":body,"sources":xml["sources"]
        }),
    )
    .await;
    assert_eq!(replay["created"]["document_sha256"], xml["document_sha256"]);
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(evidence_dir).join("fcp7-round-trip.xml"),
            body,
        )
        .unwrap();
    }
    fcpxml_round_trip(cli, scope, project, sequence, video, exported, directory).await;
    linked_audio_round_trip(cli, scope, project, sequence, audio, audio_track, directory).await;
}

async fn fcpxml_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    video: &str,
    otio: &Value,
    directory: &std::path::Path,
) {
    let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.10">
  <resources>
    <format id="r1" frameDuration="1/24s" width="64" height="48"/>
    <asset id="r2" name="Scene" start="1000s" duration="2s" hasVideo="1" format="r1">
      <media-rep kind="original-media" src="file:///Source%20media/Scene.mov?a=1&amp;b=2"/>
    </asset>
  </resources>
  <library><event><project name="External cut">
    <sequence format="r1" tcStart="3600s" duration="3/2s"><spine>
      <gap offset="3600s" start="0s" duration="1/2s"/>
      <asset-clip ref="r2" offset="7201/2s" start="1001s" duration="1/2s"/>
      <gap offset="3601s" start="0s" duration="1/2s"/>
    </spine></sequence>
  </project></event></library>
</fcpxml>"#;
    let mut sources = otio["sources"].clone();
    sources[0]["target_url"] = json!("file:///Source%20media/Scene.mov?a=1&b=2");
    let mut unbound = Request::query(
        "interchange.fcpxml.import",
        json!({
            "sequence_id":sequence,"track_id":video,"start":{"num":"8","den":"1"},
            "document":document,"sources":[]
        }),
    );
    unbound.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some("18".into()),
    });
    unbound.replay_scope = Some(scope.into());
    unbound.idempotency_key = Some("fcpxml-unbound".into());
    assert_eq!(cli.raw(&unbound).await["error"]["code"], "FCPXML_INVALID");
    let imported = edit(
        cli,
        scope,
        project,
        "18",
        "fcpxml-picture-import",
        "interchange.fcpxml.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"8","den":"1"},
            "document":document,"sources":sources}),
    )
    .await;
    assert_eq!(
        imported["created"]["document_sha256"],
        nw_domain::projects::hash(document.as_bytes())
    );
    let path = directory.join("numera-round-trip.fcpxml");
    let (result, status) = cli
        .human(&[
            "timeline",
            "export-fcpxml",
            "--project",
            project,
            "--revision",
            "19",
            "--sequence",
            sequence,
            "--track",
            video,
            "--start",
            "8",
            "--end",
            "19/2",
            "--out",
            path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{result}");
    let result = &result["result"];
    let exported = result["document"].as_str().unwrap();
    assert!(exported.contains(r#"offset="0s" start="0s" duration="1/2s""#));
    assert!(exported.contains(r#"offset="1/2s" start="1s" duration="1/2s" srcEnable="video""#));
    assert!(exported.contains(r#"offset="1s" start="0s" duration="1/2s""#));
    assert_eq!(std::fs::read(&path).unwrap(), exported.as_bytes());
    assert_eq!(
        result["document_sha256"],
        nw_domain::projects::hash(exported.as_bytes())
    );
    let rebound = edit(
        cli,
        scope,
        project,
        "19",
        "fcpxml-reimport",
        "interchange.fcpxml.import",
        json!({"sequence_id":sequence,"track_id":video,"start":{"num":"10","den":"1"},
            "document":exported,"sources":result["sources"]}),
    )
    .await;
    assert_eq!(
        rebound["created"]["document_sha256"],
        result["document_sha256"]
    );
    if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(evidence_dir).join("fcpxml-round-trip.fcpxml"),
            exported,
        )
        .unwrap();
    }
}

async fn linked_audio_round_trip(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    audio: &str,
    original: &Value,
    directory: &std::path::Path,
) {
    for (format, base, revision, destination, end) in [
        ("aaf", "20", "21", "1", "25/24"),
        ("omf", "21", "22", "2", "49/24"),
    ] {
        let path = directory.join(format!("numera-round-trip.{format}"));
        let bindings = directory.join(format!("numera-round-trip-{format}.json"));
        let (out, status) = cli
            .human(&[
                "timeline",
                &format!("export-{format}"),
                "--project",
                project,
                "--revision",
                base,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--end",
                "1/24",
                "--out",
                path.to_str().unwrap(),
            ])
            .await;
        assert_eq!(status, 0, "{out}");
        let out = &out["result"];
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(out["document_sha256"], nw_domain::projects::hash(&raw));
        assert_eq!(
            nw_domain::interchange::decode_binary_document(
                out["document_base64"].as_str().unwrap(),
                nw_domain::interchange::MAX_BINARY_BYTES
            )
            .unwrap(),
            raw,
        );
        assert!(if format == "aaf" {
            raw.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1])
        } else {
            let label = &raw[raw.len() - 24..];
            label.starts_with(&[0xa4, b'C', b'M', 0xa5, b'H', b'd', b'r', 0xd7])
                && label[12..16] == [0, 2, 0, 0]
        });
        std::fs::write(&bindings, serde_json::to_vec(&out["sources"]).unwrap()).unwrap();
        let (imported, status) = cli
            .human(&[
                "timeline",
                &format!("import-{format}"),
                "--project",
                project,
                "--expected-revision",
                base,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--start",
                destination,
                "--file",
                path.to_str().unwrap(),
                "--sources",
                bindings.to_str().unwrap(),
                "--replay-scope",
                scope,
                "--idempotency-key",
                &format!("linked-{format}-import"),
            ])
            .await;
        assert_eq!(status, 0, "{imported}");
        assert_eq!(
            imported["result"]["created"]["document_sha256"],
            out["document_sha256"]
        );
        let (read_back, status) = cli
            .human(&[
                "timeline",
                "export-otio",
                "--project",
                project,
                "--revision",
                revision,
                "--sequence",
                sequence,
                "--track",
                audio,
                "--start",
                destination,
                "--end",
                end,
            ])
            .await;
        assert_eq!(status, 0, "{read_back}");
        let document: Value =
            serde_json::from_str(read_back["result"]["document"].as_str().unwrap()).unwrap();
        assert_eq!(&document["tracks"]["children"][0], original);
        if let Some(evidence_dir) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
            std::fs::write(
                std::path::PathBuf::from(evidence_dir)
                    .join(format!("{format}-round-trip.{format}")),
                &raw,
            )
            .unwrap();
        }
    }
    independent_omf_import(cli, scope, project, sequence, audio, directory).await;
}

async fn independent_omf_import(
    cli: &Cli,
    scope: &str,
    project: &str,
    sequence: &str,
    audio: &str,
    directory: &std::path::Path,
) {
    // This fixture uses Bento 2.0 property contexts and nonidentity reference keys.
    let fixture = include_bytes!("../fixtures/linked-audio.omf");
    let fixture_path = directory.join("independent-linked-audio.omf");
    let bindings_path = directory.join("independent-omf-sources.json");
    let bindings = std::fs::read(directory.join("numera-round-trip-omf.json")).unwrap();
    let mut bindings: Value = serde_json::from_slice(&bindings).unwrap();
    bindings[0]["target_url"] = json!("linked-audio.wav");
    std::fs::write(&fixture_path, fixture).unwrap();
    std::fs::write(&bindings_path, serde_json::to_vec(&bindings).unwrap()).unwrap();
    let (imported, status) = cli
        .human(&[
            "timeline",
            "import-omf",
            "--project",
            project,
            "--expected-revision",
            "22",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "3",
            "--file",
            fixture_path.to_str().unwrap(),
            "--sources",
            bindings_path.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "external-linked-omf",
        ])
        .await;
    assert_eq!(status, 0, "{imported}");
    assert_eq!(
        imported["result"]["created"]["document_sha256"],
        nw_domain::projects::hash(fixture)
    );
    let (reviewed, status) = cli
        .human(&[
            "timeline",
            "export-otio",
            "--project",
            project,
            "--revision",
            "23",
            "--sequence",
            sequence,
            "--track",
            audio,
            "--start",
            "3",
            "--end",
            "4",
        ])
        .await;
    assert_eq!(status, 0, "{reviewed}");
    let document: Value =
        serde_json::from_str(reviewed["result"]["document"].as_str().unwrap()).unwrap();
    let children = document["tracks"]["children"][0]["children"]
        .as_array()
        .unwrap();
    let expected = [
        ("Gap.1", 0, 3),
        ("Clip.2", 6, 1),
        ("Gap.1", 0, 2),
        ("Clip.2", 12, 4),
        ("Gap.1", 0, 47_990),
    ];
    assert_eq!(children.len(), expected.len());
    for (child, (schema, start, duration)) in children.iter().zip(expected) {
        assert_eq!(child["OTIO_SCHEMA"], schema);
        let range = &child["source_range"];
        assert_eq!(range["start_time"]["value"], start);
        assert_eq!(range["duration"]["value"], duration);
        assert_eq!(range["duration"]["rate"], 48000.0);
    }
}

async fn enable_mixed(cli: &Cli, scope: &str, key: &str) -> String {
    let (reviewed, code) = cli
        .human(&["maintenance", "media-v2", "promotion-plan"])
        .await;
    assert_eq!(code, 0, "{}", reviewed["error"]);
    let reviewed = &reviewed["result"];
    assert_eq!(reviewed["kind"], "generation_promotion_v2");
    assert!(
        reviewed["source"]["guard_revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
    let review_file = cli.data.join("mixed-enablement-review.json");
    std::fs::write(&review_file, serde_json::to_vec(reviewed).unwrap()).unwrap();
    let accept = [
        "maintenance",
        "media-v2",
        "accept",
        "--plan-file",
        review_file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        key,
        "--request-id",
        key,
    ];
    let (accepted, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    assert_eq!(accepted["result"]["enablement_id"], reviewed["id"]);
    assert!(accepted["receipt_id"].is_string());
    let (replayed, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    reviewed["id"].as_str().unwrap().to_owned()
}

async fn restore_unadopted_mixed(cli: &Cli, scope: &str, enablement: &str) {
    let (reviewed, code) = cli
        .human(&["maintenance", "media-v2", "restore", "plan", enablement])
        .await;
    assert_eq!(code, 0, "{}", reviewed["error"]);
    let review = &reviewed["result"];
    assert_eq!(review["kind"], "generation_promotion_restoration_v2");
    let file = cli.data.join("mixed-restoration-review.json");
    std::fs::write(&file, serde_json::to_vec(review).unwrap()).unwrap();
    let accept = [
        "maintenance",
        "media-v2",
        "restore",
        "accept",
        "--plan-file",
        file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "mixed-restore-owner",
        "--request-id",
        "mixed-restore-owner",
    ];
    let (accepted, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    assert_eq!(accepted["result"]["restoration_id"], review["id"]);
    let id = review["id"].as_str().unwrap();
    let (inspected, code) = cli
        .human(&["maintenance", "media-v2", "restore", "inspect", id])
        .await;
    assert_eq!(code, 0, "{}", inspected["error"]);
    assert_eq!(inspected["result"]["status"], "armed");
    assert_eq!(inspected["result"]["plan"], *review);
    let (replayed, code) = cli.human(&accept).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
}

async fn accepted_mixed_timeline(
    cli: &Cli,
    project: &str,
    sequence: &str,
    finite: &FiniteTimeline,
) {
    use nw_domain::media::MediaPlanV2;
    use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};

    let settings = [
        "timeline",
        "render",
        "--mixed",
        "--project",
        project,
        "--revision",
        "4",
        "--sequence",
        sequence,
        "--end",
        "2",
    ];
    let (before, code) = cli.human(&settings).await;
    assert_ne!(code, 0);
    assert_eq!(before["error"]["code"], "STORE_VERSION_UNSUPPORTED");

    let (issued, code) = cli
        .human(&["access", "replay-scope", "create", "--json"])
        .await;
    assert_eq!(code, 0);
    let scope = issued["result"]["replay_scope"].as_str().unwrap();
    let first = enable_mixed(cli, scope, "mixed-enablement-owner").await;
    restore_unadopted_mixed(cli, scope, &first).await;
    let (restored, code) = cli.human(&settings).await;
    assert_ne!(code, 0);
    assert_eq!(restored["error"]["code"], "STORE_VERSION_UNSUPPORTED");
    let finite_job = submit_media_after_restoration(cli, scope, finite).await;
    let second = enable_mixed(cli, scope, "mixed-enablement-successor").await;
    assert_ne!(second, first);
    let preserved = cli
        .query("jobs.inspect", json!({"id":finite_job["id"]}))
        .await;
    assert_eq!(preserved, finite_job);

    let (review, code) = cli.human(&settings).await;
    assert_eq!(code, 0, "{}", review["error"]);
    let mixed: MediaPlanV2 = serde_json::from_value(review["result"].clone()).unwrap();
    mixed.validate_hash().unwrap();
    assert_eq!(mixed.payload.sources.len(), 2);
    let mut bridge = cli.command();
    bridge.args(["bridge", "--native-owner"]);
    let sdk = ().serve(TokioChildProcess::new(bridge).unwrap()).await.unwrap();
    let response = sdk.call_tool(CallToolRequestParams::new("timeline.render_mixed").with_arguments(
        rmcp::object!({"params":{"contract_kind":"media_v2","sequence_id":sequence,"revision":"4",
            "range":{"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}},
            "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}}},
            "context":{"project":{"id":project}}}),
    )).await.unwrap();
    let response = serde_json::to_value(response).unwrap();
    let body = &response["structuredContent"];
    assert_eq!(body["ok"], true, "{}", body["error"]);
    assert_eq!(body["result"]["hash"], mixed.hash);
    assert_eq!(body["result"]["payload"], review["result"]["payload"]);
    sdk.cancel().await.unwrap();

    let raw = format!("\n{}\n", serde_json::to_string_pretty(&mixed).unwrap());
    let review_file = cli.data.join("mixed-render-review.json");
    std::fs::write(&review_file, &raw).unwrap();
    let submit = [
        "jobs",
        "submit-media",
        "--plan-file",
        review_file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "mixed-owner-job",
        "--request-id",
        "mixed-owner-job",
    ];
    let (accepted, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let (waited, code) = cli
        .human(&["jobs", "wait", id, "--timeout-seconds", "30"])
        .await;
    assert_eq!(code, 0, "{}", waited["error"]);
    let job = &waited["result"];
    assert_eq!(job["id"], id);
    assert_eq!(job["state"], "succeeded", "{}", job["error"]);
    assert_eq!(job["envelope_version"], 2);
    assert_eq!(job["payload_kind"], "media_job_v2");
    assert_eq!(
        job["payload_sha256"],
        nw_domain::projects::hash(raw.as_bytes())
    );
    let artifact = format!("media-{id}-output");
    let manifest = cli
        .query("artifacts.manifest", json!({"artifact_id":artifact}))
        .await;
    let actual = nw_platform::files::identity(
        &cli.data.join("exports").join(format!("media-{id}.mkv")),
        &tokio_util::sync::CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(manifest["sha256"], actual.sha256);
    assert_eq!(manifest["encoded_byte_count"], actual.bytes);
    let (replayed, code) = cli.human(&submit).await;
    assert_eq!(code, 0, "{}", replayed["error"]);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    assert_eq!(replayed["result"]["job_id"], id);
    let (refused, code) = cli
        .human(&["maintenance", "media-v2", "restore", "plan", &second])
        .await;
    assert_ne!(code, 0);
    assert_eq!(refused["error"]["code"], "RESTORATION_REFUSED");
}

async fn submit_media_after_restoration(cli: &Cli, scope: &str, finite: &FiniteTimeline) -> Value {
    let (review, code) = cli
        .human(&[
            "timeline",
            "render",
            "--project",
            &finite.project,
            "--revision",
            "4",
            "--sequence",
            &finite.sequence,
            "--end",
            "5/2",
        ])
        .await;
    assert_eq!(code, 0, "{}", review["error"]);
    assert_eq!(review["result"]["payload_kind"], "media_v1");
    let file = cli.data.join("finite-media-after-mixed-restoration.json");
    let raw = serde_json::to_vec(&review["result"]).unwrap();
    std::fs::write(&file, &raw).unwrap();
    let (accepted, code) = cli
        .human(&[
            "jobs",
            "submit-media",
            "--plan-file",
            file.to_str().unwrap(),
            "--replay-scope",
            scope,
            "--idempotency-key",
            "media-v1-after-mixed-restore",
            "--request-id",
            "media-v1-after-mixed-restore",
        ])
        .await;
    assert_eq!(code, 0, "{}", accepted["error"]);
    let job = cli
        .completed(accepted["result"]["job_id"].as_str().unwrap())
        .await;
    assert_eq!(job["state"], "succeeded", "{}", job["error"]);
    assert_eq!(job["payload_kind"], "media_job_v1");
    assert_eq!(job["payload_sha256"], nw_domain::projects::hash(&raw));
    job
}

pub async fn review(cli: &Cli, scope: &str) -> FiniteTimeline {
    let created = cli
        .mutation(
            scope,
            "finite-render-create",
            "projects.create",
            json!({"name":"Finite CPU render"}),
        )
        .await;
    assert_eq!(created["ok"], true);
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(
        cli,
        scope,
        project,
        "0",
        "finite-render-sequence",
        "sequences.create",
        json!({
            "name":"Red gap blue","settings":{"width":64,"height":48,
                "frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Video"}]
        }),
    )
    .await;
    assert_eq!(sequence["revision"], "1");
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let track = sequence["created"]["tracks"][0]["id"].as_str().unwrap();
    for (revision, key, rgba, start) in [
        (
            "1",
            "finite-render-red",
            [1, 0, 0, 1],
            json!({"num":"0","den":"1"}),
        ),
        (
            "2",
            "finite-render-blue",
            [0, 0, 1, 1],
            json!({"num":"3","den":"2"}),
        ),
    ] {
        let placed = edit(
            cli,
            scope,
            project,
            revision,
            key,
            "clips.place",
            json!({
                "sequence_id":sequence_id,"track_id":track,
                "source":{"kind":"solid_color","rgba":rgba,"duration":{"num":"1","den":"1"}},
                "source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"1"}},
                "sequence_start":start,"collision":"reject"
            }),
        )
        .await;
        assert_eq!(placed["base_revision"], revision);
    }
    let range = json!({"start":{"num":"0","den":"1"},"end":{"num":"5","den":"2"}});
    let mut request = Request::query(
        "timeline.render",
        json!({
            "sequence_id":sequence_id,"revision":"3","range":range,
            "output":{"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le",
                "audio":"silence","destination":{"kind":"download"}}
        }),
    );
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let response = cli.raw(&request).await;
    assert_eq!(
        response["ok"], true,
        "TIMELINE_RENDER_PUBLIC_COMPILER_MISSING code={}",
        response["error"]["code"]
    );
    assert_eq!(response["request_id"], request.request_id);
    assert!(response["receipt_id"].is_null());
    let plan = &response["result"];
    assert_eq!(plan["envelope_version"], 1);
    assert_eq!(plan["payload_kind"], "media_v1");
    assert_eq!(plan["payload"]["capture"]["project_id"], project);
    assert_eq!(plan["payload"]["capture"]["project_revision"], "3");
    assert_eq!(plan["payload"]["capture"]["sequence_id"], sequence_id);
    assert_eq!(plan["payload"]["capture"]["range"], range);
    assert_eq!(plan["payload"]["output"]["video_frames"], "10");
    assert_eq!(plan["payload"]["output"]["audio_samples"], "120000");
    let decoded: nw_domain::media::MediaPlanV1 = serde_json::from_value(plan.clone()).unwrap();
    decoded.validate_hash().unwrap();
    let encoded = serde_json::to_string(plan).unwrap();
    assert!(encoded.len() <= 128 * 1024);
    assert!(!encoded.contains(cli.data.to_string_lossy().as_ref()));
    assert!(!encoded.contains(cli.components.to_string_lossy().as_ref()));
    for private in ["signing_key", "replay_scope", "credential"] {
        assert!(!encoded.contains(private));
    }
    let mut changed = plan.clone();
    changed["payload"]["output"]["video_frames"] = json!("11");
    let changed: nw_domain::media::MediaPlanV1 = serde_json::from_value(changed).unwrap();
    assert!(
        changed.digest().is_err(),
        "Declared frame count must match the exact graph range"
    );
    let schema = nw_domain::commands::descriptor("timeline.render")
        .unwrap()
        .result_schema
        .unwrap();
    let expected: Vec<u16> = (1..=14).collect();
    let mut batch =
        super::project_topology::schema_validation::Batch::for_schemas(18, &expected, vec![schema]);
    batch.whole(1, 0, encoded, true);
    for id in 2..=14 {
        let mut copy = plan.clone();
        match id {
            2 => copy["envelope_version"] = json!(2),
            3 => copy["payload_kind"] = json!("cleanup"),
            4 => copy["extra"] = json!(true),
            5 => copy["hash"] = json!("0".repeat(63)),
            6 => copy["payload"]["capture"]["project_id"] = json!("../not-a-project"),
            7 => copy["payload"]["capture"]["project_revision"] = json!("01"),
            8 => copy["payload"]["output"]["video_frames"] = json!("01"),
            9 => copy["payload"]["output"]["audio_samples"] = json!("-1"),
            10 => {
                copy.as_object_mut().unwrap().remove("payload");
            }
            11 => copy["payload_kind"] = Value::Null,
            12 => copy["payload"]["output"] = json!("unsupported"),
            13 => copy["created_at"] = json!("01"),
            14 => {
                copy.as_object_mut().unwrap().remove("expires_at");
            }
            _ => unreachable!(),
        }
        batch.whole(id, 0, serde_json::to_string(&copy).unwrap(), false);
    }
    batch.finish().await;
    let (typed, exit) = cli
        .human(&[
            "timeline",
            "render",
            "--project",
            project,
            "--revision",
            "3",
            "--sequence",
            sequence_id,
            "--start",
            "0",
            "--end",
            "5/2",
        ])
        .await;
    assert_eq!(
        exit, 0,
        "Typed finite media review failed: {}",
        typed["error"]["code"]
    );
    assert_eq!(typed["ok"], true);
    assert_eq!(typed["result"]["hash"], plan["hash"]);
    assert!(typed["receipt_id"].is_null());
    for (field, value) in [("revision", json!("2")), ("extra", json!(true))] {
        let mut invalid = request.clone();
        invalid.params[field] = value;
        let failed = cli.raw(&invalid).await;
        assert_eq!(failed["ok"], false);
        assert_eq!(
            failed["error"]["code"],
            if field == "revision" {
                "STALE_REVISION"
            } else {
                "VALIDATION_ERROR"
            }
        );
        assert!(failed["receipt_id"].is_null());
        assert!(failed["result"].is_null());
    }
    physical_output(cli, &decoded).await;
    accepted_output(cli, scope, project, &decoded).await;
    FiniteTimeline {
        project: project.into(),
        sequence: sequence_id.into(),
    }
}

async fn accepted_output(
    cli: &Cli,
    scope: &str,
    project: &str,
    plan: &nw_domain::media::MediaPlanV1,
) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};

    let added_started = std::time::Instant::now();
    let raw = format!("\n{}\n", serde_json::to_string_pretty(plan).unwrap());
    let raw_sha = hex::encode(Sha256::digest(raw.as_bytes()));
    let review_file = cli.data.join("finite-media-review.json");
    std::fs::write(&review_file, &raw).unwrap();
    let arguments = [
        "jobs",
        "submit-media",
        "--plan-file",
        review_file.to_str().unwrap(),
        "--replay-scope",
        scope,
        "--idempotency-key",
        "finite-media-v1-accepted",
        "--request-id",
        "finite-media-v1-request",
    ];
    let (accepted, code) = cli.human(&arguments).await;
    assert_eq!(
        code, 0,
        "Actual MediaV1 submission failed: {}",
        accepted["error"]["code"]
    );
    assert_eq!(accepted["ok"], true);
    assert!(accepted["receipt_id"].is_string());
    let id = accepted["result"]["job_id"].as_str().unwrap();
    let job = cli.completed(id).await;
    assert_eq!(
        job["state"], "succeeded",
        "Actual MediaV1 execution failed: {}",
        job["error"]
    );
    assert_eq!(job["envelope_version"], 1);
    assert_eq!(job["payload_kind"], "media_job_v1");
    assert_eq!(job["plan_id"], plan.id);
    assert_eq!(job["plan_hash"], plan.hash);
    assert_eq!(job["payload_sha256"], raw_sha);
    assert_eq!(job["artifact"]["state"], "published");
    let stages = job["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 3);
    for (stage, name) in stages.iter().zip(["render", "verify", "publish"]) {
        assert_eq!(stage["id"], name);
        assert_eq!(stage["state"], "succeeded");
    }
    assert_eq!(stages[0]["invocations"].as_array().unwrap().len(), 1);
    assert_eq!(stages[1]["invocations"].as_array().unwrap().len(), 3);
    assert_eq!(
        stages[0]["invocations"][0]["executable_sha256"],
        plan.payload.tools.ffmpeg.sha256
    );
    for (call, sha) in stages[1]["invocations"].as_array().unwrap().iter().zip([
        &plan.payload.tools.ffprobe.sha256,
        &plan.payload.tools.ffmpeg.sha256,
        &plan.payload.tools.ffmpeg.sha256,
    ]) {
        assert_eq!(call["executable_sha256"], *sha);
    }
    let (waited, code) = cli
        .human(&["jobs", "wait", id, "--timeout-seconds", "5"])
        .await;
    assert_eq!(code, 0);
    assert_eq!(waited["result"]["id"], id);
    assert_eq!(waited["result"]["state"], "succeeded");
    let artifact = job["artifact"]["id"].as_str().unwrap();
    assert_eq!(artifact, format!("media-{id}-output"));
    let manifest = cli
        .query("artifacts.manifest", json!({"artifact_id":artifact}))
        .await;
    assert_eq!(manifest["artifact_id"], artifact);
    assert_eq!(manifest["job_id"], id);
    assert_eq!(manifest["plan_id"], plan.id);
    assert_eq!(manifest["availability"], "retained_published_object");
    let bytes: u64 = manifest["encoded_byte_count"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(bytes > 0 && bytes <= 1024 * 1024);
    assert_eq!(manifest["sha256"], job["artifact"]["sha256"]);
    let mut offset = 0u64;
    let mut hash = Sha256::new();
    while offset < bytes {
        let length = (bytes - offset).min(128 * 1024) as u32;
        let chunk = cli
            .query(
                "artifacts.read_chunk",
                json!({
                    "artifact_id":artifact,"expected_sha256":manifest["sha256"],
                    "offset":offset.to_string(),"length":length,
                }),
            )
            .await;
        let decoded = STANDARD
            .decode(chunk["data_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(decoded.len(), length as usize);
        assert_eq!(chunk["actual_length"], length);
        assert_eq!(chunk["offset"], offset.to_string());
        offset += u64::from(length);
        assert_eq!(chunk["eof"], offset == bytes);
        hash.update(decoded);
    }
    assert_eq!(hex::encode(hash.finalize()), manifest["sha256"]);
    let exported = cli.data.join("exports").join(format!("media-{id}.mkv"));
    let actual =
        nw_platform::files::identity(&exported, &tokio_util::sync::CancellationToken::new())
            .unwrap();
    assert_eq!(actual.sha256, manifest["sha256"]);
    assert_eq!(actual.bytes, manifest["encoded_byte_count"]);
    let inspected = serde_json::to_string(&job).unwrap();
    for private in [
        "owned_staging",
        "argv",
        "proof",
        "signing_key",
        "replay_scope",
    ] {
        assert!(!inspected.contains(private));
    }
    assert!(!inspected.contains(cli.data.to_string_lossy().as_ref()));
    // Real project drift cannot turn an accepted retry into a second acceptance.
    let changed = edit(
        cli,
        scope,
        project,
        "3",
        "finite-media-after-acceptance",
        "sequences.create",
        json!({
            "name":"After accepted media","settings":{"width":64,"height":48,
                "frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Video"}]
        }),
    )
    .await;
    assert_eq!(changed["revision"], "4");
    let (replayed, code) = cli.human(&arguments).await;
    assert_eq!(code, 0);
    assert_eq!(replayed["receipt_id"], accepted["receipt_id"]);
    assert_eq!(replayed["result"], accepted["result"]);
    let mut different = Request::query("jobs.submit", json!({"media_plan_json":format!("{raw} ")}));
    different.request_id = "finite-media-v1-request".into();
    different.replay_scope = Some(scope.into());
    different.idempotency_key = Some("finite-media-v1-accepted".into());
    let conflict = cli.raw(&different).await;
    assert_eq!(conflict["ok"], false);
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");
    assert!(conflict["receipt_id"].is_null());
    let mut stale = Request::query("jobs.submit", json!({"media_plan_json":raw}));
    stale.replay_scope = Some(scope.into());
    stale.idempotency_key = Some("finite-media-stale-unaccepted".into());
    let refused = cli.raw(&stale).await;
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "STALE_REVISION");
    assert!(refused["receipt_id"].is_null());
    if let Some(directory) = std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR") {
        let evidence = json!({
            "schema_version":1,"status":"passed","scope":"Real common MediaV1 job, full RGB/PCM verification, retained no-replace publication and authorized byte retrieval; not whole-v1 qualification",
            "source_commit":std::env::var("NW_SCHEMA_VALIDATOR_SOURCE").ok(),
            "target":std::env::var("NW_SCHEMA_VALIDATOR_TARGET").ok(),
            "plan_id":plan.id,"plan_hash":plan.hash,"exact_raw_payload_sha256":raw_sha,
            "job_id":id,"receipt_id":accepted["receipt_id"],"job":job,"manifest":manifest,
            "actual_bytes":actual.bytes,"actual_sha256":actual.sha256,
            "accepted_replay_after_project_drift":true,"changed_raw_bytes_conflict":true,
            "fresh_stale_acceptance_refused":true,
            "added_elapsed_ms":u64::try_from(added_started.elapsed().as_millis()).unwrap(),
        });
        let encoded = serde_json::to_vec_pretty(&evidence).unwrap();
        assert!(encoded.len() <= 16 * 1024);
        std::fs::write(
            std::path::PathBuf::from(directory).join("finite-media-job.json"),
            encoded,
        )
        .unwrap();
    }
}

async fn physical_output(cli: &Cli, plan: &nw_domain::media::MediaPlanV1) {
    use nw_domain::time::Rational;
    use nw_platform::{files, process};
    use sha2::{Digest, Sha256};
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    let added_started = std::time::Instant::now();
    plan.validate_hash().unwrap();
    let ffmpeg = cli.components.join("ffmpeg");
    let ffprobe = cli.components.join("ffprobe");
    let cancel = CancellationToken::new();
    let engine_identity = [
        files::identity(&ffmpeg, &cancel).unwrap(),
        files::identity(&ffprobe, &cancel).unwrap(),
    ];
    for (actual, reviewed) in engine_identity
        .iter()
        .zip([&plan.payload.tools.ffmpeg, &plan.payload.tools.ffprobe])
    {
        assert_eq!(actual.sha256, reviewed.sha256);
        assert_eq!(actual.bytes, reviewed.bytes);
    }
    let temporary = tempfile::tempdir().unwrap();
    let output = temporary.path().join("finite-compiled-output.mkv");
    let mut argv = plan.payload.argv_template.clone();
    assert_eq!(
        argv.iter()
            .filter(|arg| arg.as_str() == "@owned_staging@")
            .count(),
        1
    );
    assert_eq!(argv.last().map(String::as_str), Some("@owned_staging@"));
    *argv.last_mut().unwrap() = output.to_str().unwrap().into();
    process::run_with_output_limits(
        &ffmpeg,
        &argv,
        Duration::from_secs(5),
        4096,
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    let bytes = std::fs::metadata(&output).unwrap().len();
    assert!(
        bytes > 0 && bytes <= 1024 * 1024,
        "Finite compiler output exceeds its fixture byte budget"
    );
    let probe_args = [
        "-v",
        "error",
        "-show_streams",
        "-show_frames",
        "-show_format",
        "-of",
        "json",
        output.to_str().unwrap(),
    ]
    .map(String::from);
    let observed = process::run_with_output_limits(
        &ffprobe,
        &probe_args,
        Duration::from_secs(5),
        256 * 1024,
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    let probe: Value = serde_json::from_slice(&observed.stdout).unwrap();
    let streams = probe["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    let video = &streams[0];
    let audio = &streams[1];
    assert_eq!(video["index"], 0);
    assert_eq!(video["codec_name"], "ffv1");
    assert_eq!(video["width"], 64);
    assert_eq!(video["height"], 48);
    assert_eq!(video["pix_fmt"], "bgr0");
    assert_eq!(video["color_range"], "pc");
    assert_eq!(video["color_space"], "gbr");
    assert_eq!(video["color_primaries"], "bt709");
    assert_eq!(video["color_transfer"], "iec61966-2-1");
    assert_eq!(audio["index"], 1);
    assert_eq!(audio["codec_name"], "pcm_s16le");
    assert_eq!(audio["sample_rate"], "48000");
    assert_eq!(audio["channels"], 2);
    assert_eq!(audio["sample_fmt"], "s16");
    assert_eq!(probe["format"]["duration"], "2.500000");
    let frames = probe["frames"].as_array().unwrap();
    let video_frames: Vec<_> = frames
        .iter()
        .filter(|frame| frame["media_type"] == "video")
        .collect();
    assert_eq!(video_frames.len(), 10);
    let (num, den) = video["time_base"]
        .as_str()
        .unwrap()
        .split_once('/')
        .unwrap();
    let time_base = Rational::new(num.parse().unwrap(), den.parse().unwrap()).unwrap();
    let mut video_pts = Vec::new();
    for (index, frame) in video_frames.iter().enumerate() {
        let pts = frame["pts"].as_i64().unwrap();
        let timestamp = Rational::new(pts, 1)
            .unwrap()
            .checked_mul(time_base)
            .unwrap();
        assert_eq!(timestamp, Rational::new(index as i64, 4).unwrap());
        video_pts.push(timestamp);
    }
    let audio_frames: Vec<_> = frames
        .iter()
        .filter(|frame| frame["media_type"] == "audio")
        .collect();
    assert_eq!(audio_frames[0]["pts"], 0);
    let samples: u64 = audio_frames
        .iter()
        .map(|frame| frame["nb_samples"].as_u64().unwrap())
        .sum();
    assert_eq!(samples, 120000);
    let pixels_args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        output.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-c:v",
        "rawvideo",
        "-pix_fmt",
        "bgr0",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(String::from);
    let pixels = process::run_with_output_limits(
        &ffmpeg,
        &pixels_args,
        Duration::from_secs(5),
        512 * 1024,
        4096,
        cancel.clone(),
    )
    .await
    .unwrap()
    .stdout;
    let stride = 64 * 48 * 4;
    assert_eq!(pixels.len(), stride * 10);
    for (index, frame) in pixels.chunks_exact(stride).enumerate() {
        let expected = match index {
            0..=3 => [0, 0, 255],
            4..=5 => [0, 0, 0],
            6..=9 => [255, 0, 0],
            _ => unreachable!(),
        };
        for pixel in frame.as_chunks::<4>().0 {
            // bgr0's unused fourth byte has no signal meaning.
            assert_eq!(
                &pixel[..3],
                &expected,
                "Unexpected decoded color at frame{index}"
            );
        }
    }
    let pcm_args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-i",
        output.to_str().unwrap(),
        "-map",
        "0:a:0",
        "-c:a",
        "pcm_s16le",
        "-f",
        "s16le",
        "pipe:1",
    ]
    .map(String::from);
    let pcm = process::run_with_output_limits(
        &ffmpeg,
        &pcm_args,
        Duration::from_secs(5),
        512 * 1024,
        4096,
        cancel.clone(),
    )
    .await
    .unwrap()
    .stdout;
    assert_eq!(pcm.len(), 120000 * 2 * 2);
    assert!(pcm.iter().all(|sample_byte| *sample_byte == 0));
    for identity in &engine_identity {
        files::revalidate(identity, &cancel).unwrap();
    }
    let output_identity = files::identity(&output, &cancel).unwrap();
    let evidence = json!({"schema_version":1,"source":std::env::var("NW_SCHEMA_VALIDATOR_SOURCE").unwrap(),
        "target":std::env::var("NW_SCHEMA_VALIDATOR_TARGET").unwrap(),"plan_hash":plan.hash,
        "tools":plan.payload.tools,"output_sha256":output_identity.sha256,"output_bytes":bytes,
        "video_frames":video_frames.len(),"video_pts":video_pts,"decoded_bgr0_bytes":pixels.len(),
        "decoded_bgr0_sha256":format!("{:x}", Sha256::digest(&pixels)),"audio_samples":samples,
        "decoded_pcm_s16le_bytes":pcm.len(),"decoded_pcm_s16le_sha256":format!("{:x}", Sha256::digest(&pcm)),
        "added_elapsed_ms":u64::try_from(added_started.elapsed().as_millis()).unwrap(),
        "coverage":"Hosted finite compiler graph only; no durable media job, receipt or publication"});
    let encoded = serde_json::to_vec_pretty(&evidence).unwrap();
    assert!(encoded.len() <= 16 * 1024);
    let evidence_root =
        std::path::PathBuf::from(std::env::var_os("NW_SCHEMA_VALIDATOR_EVIDENCE_DIR").unwrap());
    std::fs::create_dir_all(&evidence_root).unwrap();
    std::fs::write(evidence_root.join("finite-compiler-media.json"), encoded).unwrap();
    println!(
        "FINITE_COMPILER_PHYSICAL_OUTPUT: videoFrames=10 exactQuarterSecondPTS red4black2blue4 allPixelsChecked audioSamples=120000 stereo48000 allPcmZero; outputBytes={bytes}"
    );
}
