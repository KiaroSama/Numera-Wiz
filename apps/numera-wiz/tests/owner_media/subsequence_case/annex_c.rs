//! Retain one source-bound observation of the real copy-only subsequence edit.
use super::*;
use nw_domain::{
    commands::{ProjectRef, Response},
    projects::{EntityId, subsequence::Input, views::ClipSummary},
    time::{Rational, TimeRange},
};
use std::io::Write as _;

const SOURCE: &str = "C:filmcraft:sequence.makeSubsequence";
const CSV_SHA256: &str = "8a232aec464c54a78e9a1aca4a68122b701e8ed798d3a6dc81dc67846483e44e";
const ROW_SHA256: &str = "6f20d838bd0a3e5a22d62b4d26e368169aa54f2816194d3cf79d7aebd29e3dd7";
const CORPUS: &str =
    include_str!("../../../../../docs/research-pack/research_v7/donor-commands-coverage-v7.csv");

pub(super) fn request(
    scope: &str,
    project: &str,
    revision: &str,
    sequence: &str,
    track: &str,
    route: &str,
) -> Request {
    let input = Input {
        sequence_id: EntityId::parse(sequence).unwrap(),
        track_ids: vec![EntityId::parse(track).unwrap()],
        range: TimeRange {
            start: time(1, 8),
            end: time(3, 8),
        },
        name: "Audio copy".into(),
        source_removal: false,
    };
    input.validate().unwrap();
    let mut request = Request::query(COMMAND, serde_json::to_value(input).unwrap());
    request.request_id = format!("annex-c-subsequence-{route}");
    request.project = Some(ProjectRef {
        id: project.into(),
        expected_revision: Some(revision.into()),
    });
    request.replay_scope = Some(scope.into());
    request.idempotency_key = Some(format!("subsequence-{route}"));
    request
}

pub(super) async fn call(peer: &RunningService<RoleClient, ()>, request: &Request) -> Value {
    let arguments = rmcp::object!({
        "params":request.params,
        "context":{
            "request_id":request.request_id,
            "project":request.project,
            "replay_scope":request.replay_scope,
            "idempotency_key":request.idempotency_key
        }
    });
    let request = CallToolRequestParams::new(COMMAND).with_arguments(arguments);
    let result = tokio::time::timeout(Duration::from_secs(15), peer.call_tool(request))
        .await
        .unwrap()
        .unwrap();
    serde_json::to_value(result).unwrap()["structuredContent"].take()
}

pub(super) struct Probes {
    pub(super) retry: Request,
    pub(super) conflict: Request,
    pub(super) refused: Request,
}

impl Probes {
    pub(super) fn new(request: &Request, next: &str) -> Self {
        let mut retry = request.clone();
        retry.request_id.push_str("-retry");
        let mut conflict = request.clone();
        conflict.request_id.push_str("-conflict");
        conflict.params["source_removal"] = json!(true);
        let mut refused = conflict.clone();
        refused.request_id = format!("{}-refused", request.request_id);
        refused
            .idempotency_key
            .as_mut()
            .unwrap()
            .push_str("-refused");
        refused.project.as_mut().unwrap().expected_revision = Some(next.into());
        Self {
            retry,
            conflict,
            refused,
        }
    }

    pub(super) fn verify(
        &self,
        accepted: &Value,
        retry: Value,
        conflict: Value,
        refused: Value,
    ) -> Value {
        let accepted_response: Response = serde_json::from_value(accepted.clone()).unwrap();
        let replay: Response = serde_json::from_value(retry.clone()).unwrap();
        assert!(accepted_response.ok && replay.ok);
        let id = accepted_response.receipt_id.as_ref().unwrap();
        assert_eq!(uuid::Uuid::parse_str(id).unwrap().to_string(), *id);
        assert_eq!(replay.receipt_id, accepted_response.receipt_id);
        assert_eq!(replay.result, accepted_response.result);
        assert_ne!(accepted_response.request_id, self.retry.request_id);
        assert_eq!(replay.request_id, self.retry.request_id);
        for (response, request, code) in [
            (&conflict, &self.conflict, "IDEMPOTENCY_CONFLICT"),
            (&refused, &self.refused, "VALIDATION_ERROR"),
        ] {
            let response: Response = serde_json::from_value(response.clone()).unwrap();
            assert_eq!(response.request_id, request.request_id);
            assert!(!response.ok && response.result.is_none() && response.receipt_id.is_none());
            assert_eq!(response.error.unwrap().code, code);
        }
        json!({"accepted":accepted,"same_binding_retry":retry,
            "changed_binding_conflict":conflict,"fresh_destructive_refusal":refused})
    }
}

pub(super) fn original(view: &Value, revision: &str, track: &str) -> ClipSummary {
    assert_eq!(view["project_revision"], revision);
    assert_eq!(view["projection"], "viewport");
    assert!(view["next_cursor"].is_null());
    let items = view["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let clip: ClipSummary = serde_json::from_value(items[0].clone()).unwrap();
    assert_eq!(clip.track_id.as_str(), track);
    assert_eq!(clip.sequence_start, time(0, 1));
    assert_eq!(clip.duration, time(1, 2));
    clip
}

pub(super) struct Original {
    pub(super) viewport: Value,
    pub(super) detail: Value,
}

impl Original {
    pub(super) fn compare(
        &self,
        after: &Self,
        (base, next): (&str, &str),
        (sequence, track): (&str, &str),
    ) -> Value {
        let prior = original(&self.viewport, base, track);
        let current = original(&after.viewport, next, track);
        let clip_id = prior.id.as_str();
        assert_eq!(current.id, prior.id);
        assert_eq!(self.detail["project_revision"], base);
        assert_eq!(after.detail["project_revision"], next);
        let entity = &self.detail["entity"];
        assert_eq!(entity["id"], clip_id);
        assert_eq!(entity["sequence_id"], sequence);
        assert_eq!(entity["track_id"], track);
        assert_eq!(entity["gain_centidb"], -1700);
        assert_eq!(
            entity["source_range"],
            json!({"start":time(1,4),"end":time(3,4)})
        );
        assert_eq!(
            entity, &after.detail["entity"],
            "The original occurrence changed on extraction"
        );
        json!({"base_revision":base,"verified_revision":next,"entity":entity})
    }
}

pub(super) fn retain(
    route: &str,
    request: &Request,
    responses: Value,
    original: Value,
    verified_copy: &Value,
) {
    let Some(provenance) = std::env::var_os("NW_HOSTED_FIXTURE_RECEIPT") else {
        return;
    };
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(
        std::env::var("GITHUB_JOB").as_deref(),
        Ok("owner-transports")
    );
    let (surface, session) = match route {
        "cli" => ("cli", "standalone-executable"),
        "stdio" => ("stdio-mcp", "official-initialize"),
        "http-0" => ("http-mcp", "official-initialize"),
        "http-1" => ("http-mcp", "official-discover"),
        _ => panic!("Unexpected frozen subsequence route"),
    };
    let source_commit = std::env::var("NW_SOURCE_SHA")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .unwrap();
    assert!(source_commit.len() == 40 && source_commit.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(nw_domain::projects::hash(CORPUS.as_bytes()), CSV_SHA256);
    let row = CORPUS.lines().nth(629).unwrap();
    assert_eq!(nw_domain::projects::hash(row.as_bytes()), ROW_SHA256);
    assert!(row.starts_with(
        "filmcraft,d643a886650bfbf16f24762274054575aa1e8f20,sequence.makeSubsequence,"
    ));
    assert!(row.contains("source_removal=false") && row.contains(COMMAND));
    let csv_url = row.split(',').nth(6).unwrap();
    assert!(csv_url.contains("d643a886650bfbf16f24762274054575aa1e8f20/"));
    assert_eq!(request.params["source_removal"], false);
    let canonical = json!({"api_version":request.api_version,"command":request.command,
        "project":request.project,"params":request.params});
    let mut report = serde_json::to_vec_pretty(&json!({
        "schema_version":1,
        "evidence":"observed_annex_c_subsequence_machine",
        "provenance":{
            "repository":std::env::var("GITHUB_REPOSITORY").unwrap(),
            "source":source_commit,
            "run_id":runner_id("GITHUB_RUN_ID"),
            "run_attempt":runner_id("GITHUB_RUN_ATTEMPT"),
            "job":"owner-transports",
            "os":std::env::consts::OS,"architecture":std::env::consts::ARCH
        },
        "source_row":{
            "id":SOURCE,"domain":"CD24","command":COMMAND,"assignment":"source_removal=false",
            "csv_sha256":CSV_SHA256,"csv_line":630,"line_sha256_excluding_eol":ROW_SHA256,"source_url":csv_url
        },
        "route":route,"surface":surface,"session":session,
        "canonical_request":canonical,"canonical_request_sha256":request.structural_digest(),
        "same_binding_receipts":responses,
        "original_selected_track_clip":original,"verified_copy":verified_copy,
        "source_gate_credit":false,"release_qualified":false
    })).unwrap();
    report.push(b'\n');
    assert!(report.len() <= 16 * 1024);
    let path = Path::new(&provenance).parent().unwrap();
    std::fs::create_dir_all(path).unwrap();
    let mut file = tempfile::NamedTempFile::new_in(path).unwrap();
    file.write_all(&report).unwrap();
    file.as_file().sync_all().unwrap();
    file.persist_noclobber(path.join(format!("annex-c-subsequence-{route}.v1.json")))
        .unwrap();
}

fn time(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn runner_id(name: &str) -> u64 {
    let value = std::env::var(name).unwrap().parse().unwrap();
    assert!(value > 0);
    value
}
