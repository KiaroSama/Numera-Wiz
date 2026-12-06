//! Exercise explicit cleanup replacement through the ordinary owner transports.
use super::intake_case::PreparedIntake;
use super::*;
use nw_domain::mux::CleanIntent;
use std::fs;

pub(super) async fn run(media: &fixture::Media, intake: &PreparedIntake) -> Value {
    let cli = &intake.cli;
    let asset = intake.assets[1]["id"].as_str().unwrap();
    let output = media.directory.path().join("reviewed-output.mkv");
    let intent_file = media.directory.path().join("reviewed-output-intent.json");
    let intent = CleanIntent::preserving_all();
    fs::write(&intent_file, serde_json::to_vec(&intent).unwrap()).unwrap();

    let predecessor = b"Known bytes in the reviewed destination";
    fs::write(&output, predecessor).unwrap();
    let default = [
        "streams",
        "clean",
        "--asset",
        asset,
        "--out",
        output.to_str().unwrap(),
        "--intent-file",
        intent_file.to_str().unwrap(),
    ];
    let (ordinary, exit) = cli.human(&default).await;
    assert_ne!(exit, 0, "{ordinary}");
    assert_eq!(ordinary["error"]["code"], "OUTPUT_COLLISION", "{ordinary}");
    assert_eq!(fs::read(&output).unwrap(), predecessor);

    let review_args = [default.as_slice(), &["--replace-reviewed"]].concat();
    let (review, exit) = cli.human(&review_args).await;
    assert_eq!(exit, 0, "{review}");
    let frozen = &review["result"];
    assert_eq!(frozen["output_collision_policy"], "replace_reviewed");
    assert_eq!(
        frozen["required_rights"]["output_create"]["reviewed_replacement"]["identity"]["sha256"],
        nw_domain::projects::hash(predecessor)
    );
    let stdio = &intake.stdio;
    let sdk_review = call!(
        stdio,
        "streams.clean",
        json!({
            "asset_id":intake.sdk_assets[1]["id"], "output":output,
            "intent":intent, "overwrite":"replace_reviewed",
        }),
        json!({})
    );
    assert_eq!(sdk_review["output_collision_policy"], "replace_reviewed");
    assert_eq!(sdk_review["hash"], frozen["hash"]);

    let saved = output.with_extension("first-reviewed-predecessor");
    fs::rename(&output, &saved).unwrap();
    fs::write(&output, predecessor).unwrap();
    assert!(!nw_platform::files::same_object(&output, &saved).unwrap());
    let stale = submit(cli, &intake.scope, "stale-reviewed-output", frozen).await;
    assert_eq!(stale["error"]["code"], "TARGET_CHANGED", "{stale}");
    assert_eq!(fs::read(&output).unwrap(), predecessor);
    assert_eq!(fs::read(&saved).unwrap(), predecessor);

    let (revised, exit) = cli.human(&review_args).await;
    assert_eq!(exit, 0, "{revised}");
    assert_ne!(revised["result"]["hash"], frozen["hash"]);
    let accepted = submit(
        cli,
        &intake.scope,
        "replace-reviewed-output",
        &revised["result"],
    )
    .await;
    assert_eq!(accepted["ok"], true, "{accepted}");
    let job_id = accepted["result"]["job_id"].as_str().unwrap();
    let completed = cli.completed(job_id).await;
    assert_eq!(completed["state"], "succeeded", "{completed}");
    assert_eq!(
        fs::read(&output).unwrap(),
        fs::read(&intake.second).unwrap()
    );
    assert_eq!(fs::read(&saved).unwrap(), predecessor);
    assert_eq!(
        completed["artifact"]["sha256"],
        nw_domain::projects::hash(&fs::read(&output).unwrap())
    );
    json!({
        "job_id":job_id,
        "default_preserved_existing_output":true,
        "distinct_same_bytes_target_refused":true,
        "typed_cli_and_stdio_plan_hash_match":true,
        "published_bytes_match_source":true,
    })
}

async fn submit(cli: &Cli, scope: &str, key: &str, plan: &Value) -> Value {
    cli.mutation(
        scope,
        key,
        "jobs.submit",
        json!({"plan_id":plan["id"],"plan_hash":plan["hash"]}),
    )
    .await
}
