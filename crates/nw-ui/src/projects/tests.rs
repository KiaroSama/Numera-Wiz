//! Plain cases within the original shared UI controller test; no actual GUI claims.
mod bin_rename;
mod cleanup_workflows;
mod clip_selection_requests;
mod editor_parity;
mod lane_gestures;
#[cfg(not(target_arch = "wasm32"))]
mod program_hd;
mod project_capture;
mod selection_recovery;
mod source_controls;
mod timeline_controls;
mod track_exchange;
use super::*;
use crate::client::DocumentReply;
use crate::{CommandClient, Preservation, Reply, Response, SaveReply};
use nw_domain::download::{InlineDocument, SaveControl};
use std::{collections::VecDeque, sync::Mutex};

const PROJECT: &str = "10000000-0000-4000-8000-000000000001";
const BIN: &str = "10000000-0000-4000-8000-000000000002";
const TICKET: &str = "10000000-0000-4000-8000-000000000003";

#[cfg(not(target_arch = "wasm32"))]
type NativeProgramCall = (
    Request,
    nw_domain::time::Rational,
    bool,
    crate::NativePictureMailbox,
);

type ProgramSaveCall = (Request, Arc<SaveControl>, DocumentReply);
type SourceSaveCall = (Request, String, Arc<SaveControl>, DocumentReply);

#[derive(Default)]
struct MockJsonClient {
    requests: Mutex<VecDeque<(Request, Reply)>>,
    #[cfg(not(target_arch = "wasm32"))]
    native_programs: Mutex<Vec<NativeProgramCall>>,
    program_saves: Mutex<Vec<ProgramSaveCall>>,
    source_saves: Mutex<Vec<SourceSaveCall>>,
    inline_saves: Mutex<Vec<(InlineDocument, DocumentReply)>>,
    intake: Mutex<Option<Reply>>,
}
impl CommandClient for MockJsonClient {
    fn send(&self, request: Request, reply: Reply) {
        self.requests.lock().unwrap().push_back((request, reply));
    }
    fn choose_media(&self, reply: Reply) {
        assert!(self.intake.lock().unwrap().replace(reply).is_none());
    }
    fn save_artifact(
        &self,
        _: nw_domain::artifacts::ArtifactManifest,
        _: Option<String>,
        _: Arc<nw_domain::download::SaveControl>,
        _: SaveReply,
    ) {
        panic!("Controller fixture must not invoke artifact delivery");
    }
    fn save_inline_document(&self, document: InlineDocument, reply: DocumentReply) {
        self.inline_saves.lock().unwrap().push((document, reply));
    }
    fn save_source_preview(
        &self,
        request: Request,
        source_sha256: String,
        control: Arc<SaveControl>,
        reply: DocumentReply,
    ) {
        self.source_saves
            .lock()
            .unwrap()
            .push((request, source_sha256, control, reply));
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_retained_program(
        &self,
        request: Request,
        rate: nw_domain::time::Rational,
        audio: bool,
        mailbox: crate::NativePictureMailbox,
        _: egui::Context,
    ) {
        self.native_programs
            .lock()
            .unwrap()
            .push((request, rate, audio, mailbox));
    }
    fn save_program_preview(
        &self,
        request: Request,
        control: Arc<SaveControl>,
        reply: DocumentReply,
    ) {
        self.program_saves
            .lock()
            .unwrap()
            .push((request, control, reply));
    }
}
impl MockJsonClient {
    fn pop(&self) -> (Request, Reply) {
        self.requests
            .lock()
            .unwrap()
            .pop_front()
            .expect("Expected canonical request")
    }
    fn complete(&self, result: Value) -> Request {
        let (request, reply) = self.pop();
        reply(Ok(Response::success(&request.request_id, result)));
        request
    }
    fn empty(&self) -> bool {
        self.requests.lock().unwrap().is_empty()
    }
    fn accept(&self, result: Value) -> Request {
        let (request, reply) = self.pop();
        let mut response = Response::success(&request.request_id, result);
        response.receipt_id = Some("fixture-receipt".into());
        reply(Ok(response));
        request
    }
}
const ACCEPTED_JOB: &str = "70000000-0000-4000-8000-000000000057";
const JOB_RECEIPT: &str = "70000000-0000-4000-8000-000000000058";

fn job_acknowledgement(
    port: &MockJsonClient,
    result: Value,
    receipt: Option<&str>,
    contradictory_error: bool,
) -> Request {
    let (request, reply) = port.pop();
    let mut response = Response::success(&request.request_id, result);
    response.receipt_id = receipt.map(str::to_owned);
    if contradictory_error {
        response.error = Some(nw_domain::DomainError::new(
            "OWNER_BUSY",
            "Contradictory acknowledgement",
        ));
    }
    reply(Ok(response));
    request
}

fn inventory(projection: &str, items: Value) -> Value {
    let total = items.as_array().unwrap().len();
    json!({"schema_version":1,"project_revision":null,"snapshot_id":"catalog","snapshot_expires_at":"30",
        "projection":projection,"items":items,"next_cursor":null,"event_cursor":null,"total_count":total,"count_accuracy":"exact"})
}
fn catalog() -> Value {
    inventory(
        "projects.summary.v1",
        json!([{"id":PROJECT,"name":"Controller project","revision":"0","schema_major":1,"envelope_version":1,"compatibility":"supported"}]),
    )
}
fn summary(ticket: &str, revision: &str) -> Value {
    json!({"schema_version":1,"project_revision":revision,"snapshot_id":ticket,"snapshot_expires_at":"30","projection":"summary","event_cursor":null,
        "project_id":PROJECT,"root_bin_id":BIN,"name":"Controller project","entity_count":1,"sequence_count":0,
        "schema_major":1,"envelope_version":1,"compatibility":"supported","writer_status":"available","read_only":false,
        "history":{"can_undo":revision != "0","can_redo":false}})
}
fn bin(ticket: &str, revision: &str) -> Value {
    json!({"schema_version":1,"project_revision":revision,"snapshot_id":ticket,"snapshot_expires_at":"30","projection":"bin_page","event_cursor":null,
        "items":[],"next_cursor":null,"total_count":0,"count_accuracy":"exact"})
}
fn scope() -> String {
    format!("eyJpZCI6ImNvbnRyb2xsZXItZml4dHVyZSJ9.{}", "A".repeat(43))
}
fn boot() -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let ctx = egui::Context::default();
    let port = Arc::new(MockJsonClient::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "project-controller".into());
    port.complete(inventory("assets.summary.v1", json!([])));
    app.receive(&ctx);
    port.complete(inventory("jobs.summary.v1", json!([])));
    app.receive(&ctx);
    (app, port, ctx)
}
fn ready() -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = boot();
    app.enter_projects(&ctx);
    assert_eq!(port.complete(catalog()).command.id, "projects.list");
    app.receive(&ctx);
    app.project_navigate(Navigation::Open(Box::new(View::new(PROJECT.into()))), &ctx);
    assert_eq!(port.complete(catalog()).command.id, "projects.list");
    app.receive(&ctx);
    let request = port.complete(summary(TICKET, "0"));
    assert_eq!(request.command.id, "projects.inspect");
    assert_eq!(request.project.unwrap().id, PROJECT);
    app.receive(&ctx);
    assert!(
        app.projects.group.is_none(),
        "Summary alone is not a coherent group"
    );
    assert_eq!(
        app.projects.handles.len(),
        1,
        "First summary handle must be tracked immediately"
    );
    let request = port.complete(bin(TICKET, "0"));
    assert_eq!(request.params["revision"], "0");
    app.receive(&ctx);
    assert_eq!(app.projects.group.as_ref().unwrap().key.snapshot, TICKET);
    assert!(!app.projects.stale && port.empty());
    (app, port, ctx)
}

pub(crate) fn controller_cases() {
    use cleanup_workflows::{
        cleanup_guards, focused_button_actions, focused_folder_scan,
        folder_batch_review_and_submit, malformed_submit_retries_the_exact_plan,
        standalone_disposition_review,
    };
    use clip_selection_requests::clip_group_selection_and_requests;
    use project_capture::{
        bounded_handle_tracking, captured_scope_and_retry, changed_ticket_is_tracked,
        coherent_load_and_retirement, creation_and_terminal_denial, expired_staged_publication,
        filtered_bin_pages_keep_the_captured_query, full_projection_and_exact_forms,
        malformed_scope_retains_intent,
    };
    use selection_recovery::{
        later_page_selection_keeps_exact_target, selection_recovery_rejects_other_failures,
        sequence_history_and_external_removal_recover,
    };
    use source_controls::{
        availability_accepts_only_the_explicit_source_order,
        explicit_labels_capture_exact_project_targets,
        marker_csv_retains_verified_bytes_for_the_captured_sequence,
        original_timecode_rejects_another_physical_stream, reverse_match_preserves_source_marks,
    };
    use timeline_controls::structured_shortcuts_use_the_cli_request;

    track_exchange::saves_only_verified_documents_for_the_current_track();
    creation_and_terminal_denial();
    captured_scope_and_retry();
    malformed_scope_retains_intent();
    coherent_load_and_retirement();
    filtered_bin_pages_keep_the_captured_query();
    bin_rename::exercise();
    changed_ticket_is_tracked();
    expired_staged_publication();
    cleanup_guards();
    standalone_disposition_review();
    focused_button_actions();
    malformed_submit_retries_the_exact_plan();
    malformed_export_retries_the_exact_plan();
    focused_folder_scan();
    folder_batch_review_and_submit();
    bounded_handle_tracking();
    full_projection_and_exact_forms();
    later_page_selection_keeps_exact_target();
    sequence_history_and_external_removal_recover();
    selection_recovery_rejects_other_failures();
    clip_group_selection_and_requests();
    editor_parity::cases();
    lane_gestures::cases();
    structured_shortcuts_use_the_cli_request();
    reverse_match_preserves_source_marks();
    source_controls::forward_match_uses_one_current_original();
    explicit_labels_capture_exact_project_targets();
    original_timecode_rejects_another_physical_stream();
    marker_csv_retains_verified_bytes_for_the_captured_sequence();
    availability_accepts_only_the_explicit_source_order();
}

fn widget_frame(ctx: &egui::Context, events: Vec<egui::Event>, draw: impl FnMut(&mut egui::Ui)) {
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 861.0),
            )),
            focused: true,
            events,
            ..Default::default()
        },
        draw,
    )
    .drop_without_applying_deltas();
}

fn key_events(key: egui::Key) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
        .collect()
}

fn text_frame(ctx: &egui::Context, text: &mut String, events: Vec<egui::Event>, focus: bool) {
    widget_frame(ctx, events, |ui| {
        let response = ui
            .add(egui::TextEdit::singleline(text).id(egui::Id::unique("project-regression-text")));
        if focus {
            response.request_focus();
        }
    });
}

fn fixture_asset() -> Asset {
    serde_json::from_value(json!({"id":"registered-fixture","creator":"fixture-principal","display_name":"Registered source",
        "identity":{"path":"/fixture/source.mkv","bytes":"0","sha256":"00"},
        "probe":{"streams":[{"index":7,"kind":"video","codec":"fixture","tags":{},"dispositions":[]}],
        "format":"controller-only","global_tags":{},"chapters":[],"verification_scope":"No media execution"}})).unwrap()
}

fn projection(ticket: &str, revision: &str, kind: &str, body: Value) -> Value {
    let mut value = json!({"schema_version":1,"project_revision":revision,"snapshot_id":ticket,"snapshot_expires_at":"30","projection":kind,"event_cursor":null});
    value
        .as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    value
}

const SELECT_SEQUENCE: &str = "70000000-0000-4000-8000-000000000001";

const SELECT_TRACK: &str = "70000000-0000-4000-8000-000000000002";

const SELECT_SOURCE: &str = "70000000-0000-4000-8000-000000000003";

const SELECT_TICKET: &str = "80000000-0000-4000-8000-000000000001";

const RELOAD_TICKET: &str = "80000000-0000-4000-8000-000000000002";

fn selected_clip_id(index: usize) -> String {
    format!("70000000-0000-4000-8000-{:012}", index + 100)
}

fn selected_summary(ticket: &str, revision: &str, sequences: &[&str], can_redo: bool) -> Value {
    let mut value = summary(ticket, revision);
    value["sequence_count"] = json!(sequences.len());
    value["entity_count"] = json!(1 + sequences.len() * 2);
    value["history"]["can_redo"] = json!(can_redo);
    value
}

fn selected_prefix(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    ticket: &str,
    revision: &str,
    sequences: &[&str],
    can_redo: bool,
) -> Request {
    assert_eq!(port.complete(catalog()).command.id, "projects.list");
    app.receive(ctx);
    let request = port.complete(selected_summary(ticket, revision, sequences, can_redo));
    assert_eq!(request.params["projection"], "summary");
    app.receive(ctx);
    let rows: Vec<_> = sequences
        .iter()
        .map(|id| json!({"id":id,"kind":"sequence","name":"Fixture sequence"}))
        .collect();
    port.complete(projection(ticket, revision, "bin_page", json!({"items":rows,"next_cursor":null,"total_count":sequences.len(),"count_accuracy":"exact"})));
    app.receive(ctx);
    request
}

fn selected_tracks(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    ticket: &str,
    revision: &str,
    clips: usize,
) {
    let settings = app.projects.forms.sequence().unwrap()["settings"].clone();
    let request = port.complete(projection(ticket, revision, "entity", json!({"entity":{"id":SELECT_SEQUENCE,"kind":"sequence","settings":settings,"track_count":1,"locked":false}})));
    assert_eq!(request.params["sequence_id"], SELECT_SEQUENCE);
    app.receive(ctx);
    port.complete(projection(ticket, revision, "track_page", json!({"items":[{"id":SELECT_TRACK,"kind":"video","name":"Video","order":0,"clip_count":clips}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(ctx);
    let request = port.complete(projection(ticket, revision, "entity", json!({"entity":{"id":SELECT_TRACK,"kind":"video","sequence_id":SELECT_SEQUENCE,"order":0,"grid":{"num":"25","den":"1"},"clip_count":clips,"locked":false}})));
    assert_eq!(request.params["entity_id"], SELECT_TRACK);
    app.receive(ctx);
}

fn selected_page(
    ticket: &str,
    revision: &str,
    start: usize,
    count: usize,
    next: Option<&str>,
) -> Value {
    let rows: Vec<_> = (start..start + count).map(|index| json!({"id":selected_clip_id(index),"track_id":SELECT_TRACK,"source_id":SELECT_SOURCE,"sequence_start":Rational::new(index as i64,25).unwrap(),"duration":{"num":"1","den":"25"}})).collect();
    projection(
        ticket,
        revision,
        "viewport",
        json!({"items":rows,"next_cursor":next,"total_count":start+count,"count_accuracy":if next.is_some(){"lower_bound"}else{"exact"}}),
    )
}

fn selected_clip(ticket: &str, revision: &str, index: usize) -> Value {
    projection(
        ticket,
        revision,
        "entity",
        json!({"entity":{"id":selected_clip_id(index),"kind":"clip","name":"Clip","sequence_id":SELECT_SEQUENCE,"track_id":SELECT_TRACK,"source_id":SELECT_SOURCE,"occurrence_id":selected_clip_id(index),"source_range":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"25"}},"sequence_start":Rational::new(index as i64,25).unwrap(),"duration":{"num":"1","den":"25"},"rate":{"num":"1","den":"1"},"link_group_id":null,"locked":false}}),
    )
}

fn selected_detail(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    ticket: &str,
    revision: &str,
    index: usize,
) {
    let request = port.complete(selected_clip(ticket, revision, index));
    assert_eq!(request.params["entity_id"], selected_clip_id(index));
    app.receive(ctx);
    let request = port.complete(projection(ticket, revision, "entity", json!({"entity":{"id":SELECT_SOURCE,"kind":"source_binding","source_kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":{"num":"4","den":"1"}}})));
    assert_eq!(request.params["entity_id"], SELECT_SOURCE);
    app.receive(ctx);
    assert!(app.project_ready() && port.empty());
}

fn selected_failure(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    code: &str,
) -> Request {
    let (request, reply) = port.pop();
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new(code, "Canonical selection fixture"),
    )));
    app.receive(ctx);
    request
}

const GROUP_OTHER_TRACK: &str = "70000000-0000-4000-8000-000000000005";

fn group_selection_ready(count: usize) -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    group_selection_with_tracks(count, (count > PAGE).then_some(false))
}

fn group_selection_with_tracks(
    count: usize,
    other_locked: Option<bool>,
) -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = ready();
    app.scope = Some(scope());
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        SELECT_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    );
    if let Some(locked) = other_locked {
        selected_group_tracks(
            &mut app,
            &port,
            &ctx,
            SELECT_TICKET,
            count,
            SELECT_TRACK,
            locked,
        );
    } else {
        selected_tracks(&mut app, &port, &ctx, SELECT_TICKET, "1", count);
    }
    port.complete(selected_page(
        SELECT_TICKET,
        "1",
        0,
        count.min(PAGE),
        (count > PAGE).then_some("selection-next-page"),
    ));
    app.receive(&ctx);
    selected_detail(&mut app, &port, &ctx, SELECT_TICKET, "1", 0);
    (app, port, ctx)
}

fn selected_group_tracks(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    ticket: &str,
    count: usize,
    active_track: &str,
    other_locked: bool,
) {
    let settings = app.projects.forms.sequence().unwrap()["settings"].clone();
    let request = port.complete(projection(ticket, "1", "entity", json!({"entity":{"id":SELECT_SEQUENCE,"kind":"sequence","settings":settings,"track_count":2,"locked":false}})));
    assert_eq!(request.params["sequence_id"], SELECT_SEQUENCE);
    app.receive(ctx);
    port.complete(projection(ticket, "1", "track_page", json!({"items":[{"id":SELECT_TRACK,"kind":"video","name":"Video","order":0,"clip_count":count},{"id":GROUP_OTHER_TRACK,"kind":"video","name":"Other video","order":1,"clip_count":0,"locked":other_locked}],"next_cursor":null,"total_count":2,"count_accuracy":"exact"})));
    app.receive(ctx);
    let other = active_track == GROUP_OTHER_TRACK;
    let request = port.complete(projection(ticket, "1", "entity", json!({"entity":{"id":active_track,"kind":"video","sequence_id":SELECT_SEQUENCE,"order":usize::from(other),"grid":{"num":"25","den":"1"},"clip_count":if other {0} else {count},"locked":other && other_locked}})));
    assert_eq!(request.params["entity_id"], active_track);
    app.receive(ctx);
}

fn open_unrelated_group_track(
    app: &mut WizApp,
    port: &MockJsonClient,
    ctx: &egui::Context,
    count: usize,
) {
    const TICKET: &str = "80000000-0000-4000-8000-000000000032";
    let mut view = app.projects.group.as_ref().unwrap().view.clone();
    view.track = Some(GROUP_OTHER_TRACK.into());
    view.clip = None;
    app.project_reselect(view, ctx);
    selected_prefix(app, port, ctx, TICKET, "1", &[SELECT_SEQUENCE], false);
    selected_group_tracks(app, port, ctx, TICKET, count, GROUP_OTHER_TRACK, true);
    let request = port.complete(selected_page(TICKET, "1", 0, 0, None));
    assert_eq!(request.params["track_ids"], json!([GROUP_OTHER_TRACK]));
    app.receive(ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert!(app.project_ready() && port.empty());
    assert_eq!(group.view.track.as_deref(), Some(GROUP_OTHER_TRACK));
    assert!(group.clip.is_none());
    assert!(
        group
            .track
            .as_ref()
            .is_some_and(|track| track.order == 1 && track.locked)
    );
}

fn malformed_export_retries_the_exact_plan() {
    use nw_domain::{
        media::{
            self, AudioLayout, Capture, ComponentIdentity, MediaSettings, MediaTools, RawFact,
            RenderInput,
        },
        projects::ProjectId,
    };

    let (mut app, port, ctx) = group_selection_ready(2);
    app.projects.export_mode = TimelineExportMode::Finite;
    Arc::make_mut(app.projects.group.as_mut().unwrap())
        .view
        .range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(1, 1).unwrap(),
    };
    app.review_timeline_export(&ctx);
    let (review, reply) = port.pop();
    assert_eq!(review.command.id, "timeline.render");
    let input: RenderInput = serde_json::from_value(review.params.clone()).unwrap();
    let digest = "ab".repeat(32);
    let component = ComponentIdentity {
        sha256: digest.clone(),
        bytes: "1".into(),
    };
    let plan = media::compile(
        Capture {
            project_id: ProjectId::parse(PROJECT).unwrap(),
            project_revision: input.revision,
            sequence_id: input.sequence_id.clone(),
            range: input.range,
            settings: MediaSettings {
                width: 64,
                height: 48,
                frame_rate: Rational::new(20, 1).unwrap(),
                sample_rate: 48000,
                audio_layout: AudioLayout::Mono,
            },
            header_sha256: digest.clone(),
            header_bytes: 1,
            facts: vec![RawFact {
                id: input.sequence_id,
                sha256: digest.clone(),
                bytes: 1,
            }],
            clips: vec![],
            output: input.output,
        },
        MediaTools {
            ffmpeg: component.clone(),
            ffprobe: component,
            filters: media::FILTERS.iter().map(|value| (*value).into()).collect(),
            encoders: media::ENCODERS
                .iter()
                .map(|value| (*value).into())
                .collect(),
            muxers: media::MUXERS.iter().map(|value| (*value).into()).collect(),
        },
        PROJECT,
        "fixture-principal",
        &digest,
        TICKET,
        0,
    )
    .unwrap();
    let raw = serde_json::to_string(&plan).unwrap();
    reply(Ok(Response::success(&review.request_id, json!(plan))));
    app.receive(&ctx);
    assert!(app.projects.export_review.is_some());
    app.queue_timeline_export(&ctx);
    let accepted = json!({"job_id":ACCEPTED_JOB,"state":"queued"});
    let mut intent = None;
    for (result, receipt) in [
        (json!({"state":"queued"}), Some(JOB_RECEIPT)),
        (
            json!({"job_id":"legacy-key","state":"queued"}),
            Some(JOB_RECEIPT),
        ),
        (accepted.clone(), None),
    ] {
        let request = job_acknowledgement(&port, result, receipt, false);
        assert_eq!(request.command.id, "jobs.submit");
        assert_eq!(request.params, json!({"media_plan_json":raw}));
        let captured = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            intent.get_or_insert_with(|| captured.clone()).as_slice(),
            captured.as_slice()
        );
        app.receive(&ctx);
        assert!(app.projects.export_review.is_some() && !app.projects.stale);
        assert!(!app.waiting && app.status.contains("Job acceptance is unconfirmed"));
        assert_eq!(
            serde_json::to_vec(&app.pending.as_ref().unwrap().request).unwrap(),
            captured
        );
        app.queue_timeline_export(&ctx);
        assert!(
            port.empty(),
            "Only the exact captured export can be retried"
        );
        app.retry_pending(&ctx);
    }
    let request = job_acknowledgement(&port, accepted, Some(JOB_RECEIPT), false);
    assert_eq!(serde_json::to_vec(&request).unwrap(), intent.unwrap());
    app.receive(&ctx);
    assert!(app.projects.export_review.is_none() && app.error.is_none());
    assert_eq!(app.status, format!("Export queued: {ACCEPTED_JOB}"));
    app.queue_timeline_export(&ctx);
    assert!(app.request_idle() && port.empty());
}
