//! Keep a fractional picture range and the registered stereo source on both playback surfaces.
use super::{
    CHROME_CONTINUOUS, Context, Path, ProjectRef, Value, driver, json, native_decode, project_edit,
    t,
};
use crate::server::browser::tests::Fixture;
use nw_domain::{
    commands::Request,
    preview::{PROGRAM_PLAYBACK_COMMAND, program_delivery::from_manifest},
};

pub(super) async fn run(
    client: &reqwest::Client,
    driver_address: (&str, &str),
    fixture: &Fixture,
    session: (&Context, &str, &str),
    asset: &Value,
    components: &Path,
) -> Value {
    let service = &fixture.owner.service;
    let (context, scope, bearer) = session;
    let project = project_edit(
        service,
        context,
        scope,
        "browser-fractional-project",
        "projects.create",
        None,
        json!({"name":"Fractional Program playback"}),
    )
    .await;
    let project = project["project_id"].as_str().unwrap();
    let edit = |revision: &str| {
        Some(ProjectRef {
            id: project.into(),
            expected_revision: Some(revision.into()),
        })
    };
    let sequence = project_edit(
        service,
        context,
        scope,
        "browser-fractional-sequence",
        "sequences.create",
        edit("0"),
        json!({"name":"NTSC 30 kHz project",
            "settings":{"width":640,"height":360,"frame_rate":t(30000,1001),
                "sample_rate":30000,"audio_layout":"stereo"},
            "tracks":[{"kind":"video","name":"Picture"},{"kind":"audio","name":"Audio"}]}),
    )
    .await;
    let sequence_id = &sequence["created"]["sequence_id"];
    let tracks = &sequence["created"]["tracks"];
    project_edit(
        service,
        context,
        scope,
        "browser-fractional-picture",
        "clips.place",
        edit("1"),
        json!({"sequence_id":sequence_id,"track_id":tracks[0]["id"],
            "source":{"kind":"solid_color","rgba":[0.82,0.0,0.0,1.0],"duration":t(40040,30000)},
            "source_range":{"start":t(0,1),"end":t(40040,30000)},"sequence_start":t(0,1),
            "collision":"reject"}),
    )
    .await;
    project_edit(
        service,
        context,
        scope,
        "browser-fractional-audio",
        "clips.place",
        edit("2"),
        json!({"sequence_id":sequence_id,"track_id":tracks[1]["id"],
            "source":{"kind":"registered","asset_id":asset,"stream_index":1},
            "source_range":{"start":t(0,1),"end":t(1,1)},"sequence_start":t(1001,10000),
            "collision":"reject"}),
    )
    .await;

    let range = json!({"start":t(1001,30000),"end":t(38038,30000)});
    let mut request = Request::query(
        PROGRAM_PLAYBACK_COMMAND,
        json!({"sequence_id":sequence_id,"revision":"3","range":range}),
    );
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let response = service.dispatch(context.clone(), request.clone()).await;
    assert!(
        response.ok,
        "Fractional Program manifest: {:?}",
        response.error
    );
    let accepted = from_manifest(&request, &response.result.unwrap()).unwrap();
    let input = serde_json::to_value(&accepted).unwrap();
    let url = format!("{}/api/v1/previews/program", fixture.endpoint);
    let encoded = client
        .post(&url)
        .bearer_auth(bearer)
        .json(&input)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let (base, route) = driver_address;
    let browser = driver(
        client,
        base,
        reqwest::Method::POST,
        &format!("{route}/execute/async"),
        json!({"script":CHROME_CONTINUOUS,"args":[bearer,input,0.5]}),
    )
    .await;
    assert_eq!(
        browser["ok"], true,
        "Chrome fractional Program playback: {browser}"
    );
    let pixel = browser["pixel"].as_array().unwrap();
    assert!(
        pixel[0].as_u64().unwrap() > 140
            && pixel[1].as_u64().unwrap() < 30
            && pixel[2].as_u64().unwrap() < 30
    );
    let observed_duration = browser["duration"].as_f64().unwrap();
    let picture_duration = 37.0 * 1001.0 / 30000.0;
    let one_aac_packet = 1024.0 / 48000.0;
    assert!(
        (observed_duration - picture_duration).abs() <= one_aac_packet,
        "{browser}"
    );
    let native =
        native_decode::exercise_fractional(components, &encoded, accepted.selection.range).await;
    json!({"range":range,"project_sample_rate":30000,"frame_rate":t(30000,1001),
        "browser":browser,"native":native,"stream_sha256":nw_domain::projects::hash(&encoded)})
}
