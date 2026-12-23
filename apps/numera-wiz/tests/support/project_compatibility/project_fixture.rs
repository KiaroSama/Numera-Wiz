//! Create and replay the actual project and migration requests through retained owner transports.
use super::frozen_plans::inspect_plans;
use super::*;

pub(super) struct Project {
    pub(super) id: String,
    pub(super) bin: String,
    pub(super) sequence: String,
    pub(super) track: String,
    pub(super) source: String,
    pub(super) left: String,
    pub(super) right: String,
    pub(super) accepted: Vec<(Value, Value)>,
}
pub(super) fn retain_response(directory: &Path, response: &Value) -> Result<()> {
    let id = text(response, "request_id")?;
    ensure!(
        id.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "Fixture response filename is not bounded ASCII"
    );
    security::write_private(
        &directory.join(format!("{id}-response.json")),
        &serde_json::to_vec(response)?,
        false,
    )?;
    Ok(())
}
pub(super) fn retain_request(directory: &Path, request: &Value) -> Result<()> {
    let id = text(request, "request_id")?;
    ensure!(
        id.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "Fixture request filename is not bounded ASCII"
    );
    security::write_private(
        &directory.join(format!("{id}.json")),
        &serde_json::to_vec(request)?,
        false,
    )?;
    Ok(())
}
pub(super) async fn project_write(
    owner: &mut Owner,
    request: Value,
    expected: u64,
    directory: &Path,
    evidence: &Evidence,
    accepted: &mut Vec<(Value, Value)>,
) -> Result<Value> {
    retain_request(directory, &request)?;
    let response = owner.command(&request, evidence).await?;
    let expected_revision = expected.to_string();
    ensure!(
        response["result"]["revision"].as_str() == Some(expected_revision.as_str())
            && response["receipt_id"].is_string(),
        "Actual project mutation revision/receipt differs"
    );
    ensure!(
        accepted
            .iter()
            .all(|(_, prior)| prior["receipt_id"] != response["receipt_id"]),
        "Fresh project mutation reused an earlier receipt ID"
    );
    if expected > 0 {
        let expected_base_revision = (expected - 1).to_string();
        ensure!(
            response["result"]["base_revision"].as_str() == Some(expected_base_revision.as_str()),
            "Project mutation base revision differs"
        );
    }
    let replay = owner.command(&request, evidence).await?;
    same_receipt(&response, &replay)?;
    ensure!(
        response == replay,
        "Project replay changed the whole accepted Response"
    );
    retain_response(directory, &response)?;
    accepted.push((request, response.clone()));
    Ok(response["result"].clone())
}
pub(super) async fn create_project(
    owner: &mut Owner,
    scope: &str,
    directory: &Path,
    evidence: &Evidence,
) -> Result<Project> {
    let mut accepted = Vec::new();
    let create = project_write(
        owner,
        durable(
            scope,
            "compat-project-create",
            "projects.create",
            json!({"name":"Compatibility project"}),
            None,
        ),
        0,
        directory,
        evidence,
        &mut accepted,
    )
    .await?;
    let id = text(&create, "project_id")?;
    let bin = text(&create, "root_bin_id")?;
    let sequence = project_write(owner, durable(scope, "compat-sequence-create", "sequences.create", json!({"name":"Sequence","settings":{"width":64,"height":48,"frame_rate":{"num":"4","den":"1"},"sample_rate":48000,"audio_layout":"stereo"},"tracks":[{"kind":"video","name":"Video"}]}), Some((&id, 0))), 1, directory, evidence, &mut accepted).await?;
    let track = text(&sequence["created"]["tracks"][0], "id")?;
    let sequence = text(&sequence["created"], "sequence_id")?;
    let place = project_write(owner, durable(scope, "compat-clip-place", "clips.place", json!({"sequence_id":sequence,"track_id":track,"source":{"kind":"solid_color","rgba":[0,0,0,1],"duration":{"num":"4","den":"1"}},"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"4","den":"1"}},"sequence_start":{"num":"0","den":"1"},"collision":"reject"}), Some((&id, 1))), 2, directory, evidence, &mut accepted).await?;
    let source = text(&place["created"], "source_id")?;
    let left = place["created"]["clip_ids"][0]
        .as_str()
        .context("Placed clip ID")?
        .to_owned();
    let split = project_write(
        owner,
        durable(
            scope,
            "compat-clip-split",
            "clips.split",
            json!({"clip_id":left,"at_sequence":{"num":"2","den":"1"},"link_policy":"expand"}),
            Some((&id, 2)),
        ),
        3,
        directory,
        evidence,
        &mut accepted,
    )
    .await?;
    let right = split["created"]["clip_ids"][0]
        .as_str()
        .context("Split right clip ID")?
        .to_owned();
    ensure!(left != right, "Split must create a distinct right clip");
    for (command, key, before, after) in [
        ("history.undo", "compat-undo-split", 3, 4),
        ("history.redo", "compat-redo-split", 4, 5),
    ] {
        project_write(
            owner,
            durable(scope, key, command, json!({}), Some((&id, before))),
            after,
            directory,
            evidence,
            &mut accepted,
        )
        .await?;
    }
    evidence.record(json!({"phase":"actual-project-created","project_id":id,"root_bin_id":bin,"sequence_id":sequence,"track_id":track,"source_id":source,"clip_ids":[left,right],"revision":"5","registered_media":false}))?;
    Ok(Project {
        id,
        bin,
        sequence,
        track,
        source,
        left,
        right,
        accepted,
    })
}
async fn project_projection(
    owner: &mut Owner,
    project: &Project,
    command: &str,
    mut params: Value,
    replacement: &mut Option<String>,
    revision: u64,
    evidence: &Evidence,
) -> Result<Value> {
    if let Some(id) = replacement.take() {
        params["replace_snapshot"] = json!(id);
    }
    let mut request = query(command, params);
    request["project"] = json!({"id":project.id}); // expected_revision is deliberately absent, never null.
    let response = owner.command(&request, evidence).await?;
    let result = response["result"].clone();
    let expected_revision = revision.to_string();
    ensure!(
        result["project_revision"].as_str() == Some(expected_revision.as_str()),
        "Reopened project projection has wrong revision"
    );
    *replacement = Some(text(&result, "snapshot_id")?);
    Ok(result)
}
pub(super) async fn semantic_project(
    owner: &mut Owner,
    project: &Project,
    revision: u64,
    evidence: &Evidence,
) -> Result<Value> {
    let mut replacement = None;
    let summary = project_projection(
        owner,
        project,
        "projects.inspect",
        json!({"projection":"summary"}),
        &mut replacement,
        revision,
        evidence,
    )
    .await?;
    ensure!(
        summary["project_id"] == project.id
            && summary["root_bin_id"] == project.bin
            && summary["name"] == "Compatibility project"
            && summary["entity_count"] == 6
            && summary["sequence_count"] == 1
            && summary["history"]["can_undo"] == true
            && summary["history"]["can_redo"] == false,
        "Reopened project header/history differs"
    );
    let mut entities = BTreeMap::new();
    for (id, kind) in [
        (&project.bin, "bin"),
        (&project.sequence, "sequence"),
        (&project.track, "video"),
        (&project.source, "source_binding"),
        (&project.left, "clip"),
        (&project.right, "clip"),
    ] {
        let result = project_projection(
            owner,
            project,
            "projects.inspect",
            json!({"projection":"entity","entity_id":id}),
            &mut replacement,
            revision,
            evidence,
        )
        .await?;
        ensure!(
            result["entity"]["id"] == *id && result["entity"]["kind"] == kind,
            "Reopened entity identity/kind differs"
        );
        entities.insert(id.clone(), result["entity"].clone());
    }
    ensure!(
        entities[&project.track]["sequence_id"] == project.sequence,
        "Reopened track belongs to a different sequence"
    );
    let offset = if revision == 6 { 1 } else { 0 };
    ensure!(
        entities[&project.left]["sequence_start"] == json!({"num":offset.to_string(),"den":"1"})
            && entities[&project.right]["sequence_start"]
                == json!({"num":(2 + offset).to_string(),"den":"1"}),
        "Actual split/move positions differ"
    );
    for id in [&project.left, &project.right] {
        ensure!(
            entities[id]["duration"] == json!({"num":"2","den":"1"})
                && entities[id]["source_id"] == project.source,
            "Split source/duration differs"
        );
    }
    ensure!(
        entities[&project.left]["source_range"]
            == json!({"start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}})
            && entities[&project.right]["source_range"]
                == json!({"start":{"num":"2","den":"1"},"end":{"num":"4","den":"1"}}),
        "Split source ranges differ"
    );
    ensure!(
        entities[&project.source]["source_kind"] == "solid_color"
            && entities[&project.source]["duration"] == json!({"num":"4","den":"1"})
            && entities[&project.track]["grid"] == json!({"num":"4","den":"1"}),
        "Finite generator or explicit track grid differs"
    );
    let bins = project_projection(
        owner,
        project,
        "projects.inspect",
        json!({"projection":"bin_page","bin_id":project.bin,"limit":128}),
        &mut replacement,
        revision,
        evidence,
    )
    .await?;
    let tracks = project_projection(
        owner,
        project,
        "sequences.inspect",
        json!({"sequence_id":project.sequence,"projection":"track_page","limit":128}),
        &mut replacement,
        revision,
        evidence,
    )
    .await?;
    let viewport = project_projection(owner, project, "sequences.inspect", json!({"sequence_id":project.sequence,"projection":"viewport","track_ids":[project.track],"range":{"start":{"num":"0","den":"1"},"end":{"num":"6","den":"1"}},"limit":128}), &mut replacement, revision, evidence).await?;
    ensure!(
        bins["next_cursor"].is_null()
            && tracks["next_cursor"].is_null()
            && viewport["next_cursor"].is_null(),
        "Finite fixture unexpectedly requires more pages"
    );
    ensure!(
        bins["items"].as_array().is_some_and(|items| items
            .iter()
            .any(|item| item["id"] == project.sequence)
            && items.iter().any(|item| item["id"] == project.source)),
        "Project bin membership missing"
    );
    ensure!(
        tracks["items"]
            .as_array()
            .is_some_and(|items| items.len() == 1
                && items[0]["id"] == project.track
                && items[0]["clip_count"] == 2),
        "Track index projection differs"
    );
    ensure!(
        viewport["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2
                && items.iter().any(|item| item["id"] == project.left)
                && items.iter().any(|item| item["id"] == project.right)),
        "Clip range projection differs"
    );
    let stable = json!({"project_id":project.id,"root_bin_id":project.bin,"revision":revision.to_string(),"history":summary["history"],"entities":entities,"bin_items":bins["items"],"track_items":tracks["items"],"clip_items":viewport["items"]});
    evidence.record(json!({"phase":"semantic-project","binary":owner.binary.label,"project_id":project.id,"revision":revision.to_string(),"stable_projection_sha256":sha(&serde_json::to_vec(&stable)?)}))?;
    Ok(stable)
}
pub(super) async fn replay_project(
    owner: &mut Owner,
    project: &Project,
    evidence: &Evidence,
) -> Result<()> {
    for (request, response) in &project.accepted {
        same_receipt(response, &owner.command(request, evidence).await?)?;
    }
    Ok(())
}
pub(super) async fn legacy_reads(
    owner: &mut Owner,
    original: &Value,
    accepted: &Value,
    evidence: &Evidence,
) -> Result<()> {
    owner
        .command(&query("commands.list", json!({})), evidence)
        .await?;
    let profiles = owner
        .command(&query("access.profiles.list", json!({})), evidence)
        .await?;
    ensure!(
        profiles["result"].as_array().is_some_and(|items| items
            .iter()
            .filter(|profile| profile["name"] == "compat-legacy")
            .count()
            == 1),
        "Actual prior-born profile missing or duplicated"
    );
    inspect_plans(owner, evidence).await?;
    same_receipt(accepted, &owner.command(original, evidence).await?)
}
pub(super) async fn migration_cli(
    owner: &mut Owner,
    binary: &Binary,
    root: &Path,
    plan_file: &Path,
    scope: &str,
    evidence: &Evidence,
) -> Result<Value> {
    let args = [
        "maintenance",
        "migrate",
        "--plan-file",
        plan_file.to_str().context("Fixture plan path encoding")?,
        "--replay-scope",
        scope,
        "--idempotency-key",
        "compat-old-copy",
        "--request-id",
        "compat-old-copy",
    ];
    let (response, code, _) = cli(
        owner,
        binary,
        root,
        &args,
        evidence,
        "maintenance migrate [retained private plan/scope/identity]",
    )
    .await?;
    ensure!(
        code == 0 && response["ok"] == true && response["receipt_id"].is_string(),
        "Actual typed migration acceptance/replay failed"
    );
    Ok(response)
}
