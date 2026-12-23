//! Exercise sequence marker edits and verified CSV delivery.
use super::{Cli, ProjectRef, Request, Value, edit, json};

pub(super) async fn sequence_markers(cli: &Cli, project: &str, sequence: &str) {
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
    verify_marker_navigation(cli, project, sequence, id).await;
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

async fn verify_marker_navigation(cli: &Cli, project: &str, sequence: &str, marker: &Value) {
    let (typed, code) = cli
        .human(&[
            "markers",
            "navigate",
            "--project",
            project,
            "--sequence",
            sequence,
            "--revision",
            "5",
            "--at",
            "1/8",
            "--direction",
            "next",
        ])
        .await;
    assert_eq!(code, 0, "{}", typed["error"]);
    assert!(typed["receipt_id"].is_null());
    let selection = json!({
        "sequence_id":sequence,"revision":"5","at":{"num":"1","den":"8"},"direction":"next",
    });
    let mut request = Request::query("markers.navigate", selection.clone());
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: None,
    });
    let raw = cli.raw(&request).await;
    assert_eq!(raw["ok"], true, "{}", raw["error"]);
    assert_eq!(raw["result"], typed["result"]);
    assert_eq!(
        raw["result"],
        json!({
            "project_id":project,"selection":selection,"frame_rate":{"num":"4","den":"1"},
            "marker":{"id":marker,"at":{"num":"1","den":"4"}},
        })
    );
    request.params["at"] = json!({"num":"1","den":"4"});
    let equal = cli.raw(&request).await;
    assert_eq!(equal["ok"], true, "{}", equal["error"]);
    assert!(equal["result"]["marker"].is_null());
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
