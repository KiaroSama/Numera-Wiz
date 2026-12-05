//! Prove still cadence in a short visible run of a long authored clip.
use super::*;

pub(super) async fn verify(cli: &Cli, scope: &str, media: &super::super::fixture::Media) {
    let directory = media.directory.path();
    let input = directory.join("long-still.bgra");
    let original = directory.join("long-still.mkv");
    const PIXELS: usize = 32 * 24;
    let raw: Vec<u8> = (0..601 * 4)
        .flat_map(|frame| [0x22, 0x55, (frame % 256) as u8, 255].repeat(PIXELS))
        .collect();
    std::fs::write(&input, raw).unwrap();
    let tool = media.bin.join("ffmpeg");
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-f",
        "rawvideo",
        "-pixel_format",
        "bgra",
        "-video_size",
        "32x24",
        "-framerate",
        "4",
        "-i",
        input.to_str().unwrap(),
        "-threads:v",
        "1",
        "-c:v",
        "ffv1",
        "-pix_fmt",
        "bgra",
        original.to_str().unwrap(),
    ]
    .map(String::from);
    nw_platform::process::run(
        &tool,
        &args,
        std::time::Duration::from_secs(10),
        4096,
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let registered = cli
        .mutation(
            scope,
            "long-still-registered",
            "assets.register",
            json!({"path":original}),
        )
        .await;
    assert_eq!(registered["ok"], true, "{registered}");
    let asset = registered["result"]["id"].as_str().unwrap();
    let created = cli
        .mutation(
            scope,
            "long-still-project",
            "projects.create",
            json!({"name":"Long clip, short visible span"}),
        )
        .await;
    assert_eq!(created["ok"], true, "{created}");
    let project = created["result"]["project_id"].as_str().unwrap();
    let sequence = edit(
        cli, scope, project, "0", "long-still-sequence", "sequences.create",
        json!({
            "name":"8 fps timeline","settings":{"width":32,"height":24,"frame_rate":{"num":"8","den":"1"},
                "sample_rate":48000,"audio_layout":"mono"},
            "tracks":[{"kind":"video","name":"Registered"},{"kind":"video","name":"Cuts"}],
        }),
    ).await;
    let sequence_id = sequence["created"]["sequence_id"].as_str().unwrap();
    let tracks = &sequence["created"]["tracks"];
    let time = |num: u32, den: u32| json!({"num":num.to_string(),"den":den.to_string()});
    let mut disabled = None;
    for (revision, track, source, duration, start) in [
        (
            "1",
            &tracks[0],
            json!({"kind":"registered","asset_id":asset,"stream_index":0}),
            time(601, 1),
            time(0, 1),
        ),
        (
            "2",
            &tracks[1],
            json!({"kind":"solid_color","rgba":[0,0,0,1],"duration":time(1,2)}),
            time(1, 2),
            time(0, 1),
        ),
        (
            "3",
            &tracks[1],
            json!({"kind":"solid_color","rgba":[1,0,0,1],"duration":time(1,8)}),
            time(1, 8),
            time(1, 2),
        ),
        (
            "4",
            &tracks[1],
            json!({"kind":"solid_color","rgba":[0,0,0,1],"duration":time(1,2)}),
            time(1, 2),
            time(3, 2),
        ),
    ] {
        let placed = edit(
            cli,
            scope,
            project,
            revision,
            &format!("long-still-clip-{revision}"),
            "clips.place",
            json!({
                "sequence_id":sequence_id,"track_id":track["id"],"source":source,
                "source_range":{"start":time(0,1),"end":duration},
                "sequence_start":start,"collision":"reject",
            }),
        )
        .await;
        if revision == "3" {
            disabled = Some(placed["created"]["clip_ids"][0].clone());
        }
    }
    edit(
        cli,
        scope,
        project,
        "5",
        "long-still-disable-cut",
        "clips.update",
        json!({
            "clip_ids":[disabled.unwrap()],"enabled":false,"link_policy":"expand",
        }),
    )
    .await;
    let poster = directory.join("long-still.png");
    let (result, status) = cli
        .human(&[
            "timeline",
            "export-frame",
            "--project",
            project,
            "--sequence",
            sequence_id,
            "--revision",
            "6",
            "--at",
            "9/8",
            "--out",
            poster.to_str().unwrap(),
        ])
        .await;
    assert_eq!(status, 0, "{result}");
    let metadata = &result["result"]["metadata"];
    assert_eq!(metadata["timeline"]["origin"]["asset_id"], asset);
    assert_eq!(metadata["timeline"]["mapped_source_pts"], time(9, 8));
    // An 8 fps tick at 9/8 duplicates source frame four. Treating the
    // disabled upper clip as a cut would restart cadence at 5/8.
    assert_eq!(
        super::decoded_picture(&tool, &poster, None, PIXELS * 4).await,
        [4, 0x55, 0x22, 255].repeat(PIXELS),
    );
}
