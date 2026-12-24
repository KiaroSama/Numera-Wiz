use super::*;
use nw_domain::records::{FileIdentity, MediaProbe};
use std::collections::VecDeque;
#[derive(Default)]
pub(super) struct Port {
    waiting: Mutex<VecDeque<(Request, Reply)>>,
    document: Mutex<Option<(client::InlineDocument, DocumentReply)>>,
}
impl CommandClient for Port {
    fn send(&self, request: Request, reply: Reply) {
        self.waiting.lock().unwrap().push_back((request, reply));
    }
    fn save_artifact(
        &self,
        _manifest: nw_domain::artifacts::ArtifactManifest,
        _destination: Option<String>,
        _control: Arc<nw_domain::download::SaveControl>,
        _reply: SaveReply,
    ) {
        panic!("This controller test does not invoke artifact delivery");
    }
    fn save_inline_document(&self, document: client::InlineDocument, reply: DocumentReply) {
        assert!(
            self.document
                .lock()
                .unwrap()
                .replace((document, reply))
                .is_none()
        );
    }
    fn choose_media(&self, _reply: Reply) {
        panic!("This controller test does not invoke the platform file picker");
    }
}
impl Port {
    fn pop(&self) -> (Request, Reply) {
        self.waiting
            .lock()
            .unwrap()
            .pop_front()
            .expect("Expected pending owner request")
    }
    pub(super) fn complete(&self, result: Value) -> Request {
        let (request, reply) = self.pop();
        reply(Ok(Response::success(&request.request_id, result)));
        request
    }
    pub(super) fn complete_with_receipt(&self, result: Value, receipt: &str) -> Request {
        let (request, reply) = self.pop();
        let mut response = Response::success(&request.request_id, result);
        response.receipt_id = Some(receipt.into());
        reply(Ok(response));
        request
    }
}
fn asset(id: &str) -> Arc<Asset> {
    Arc::new(Asset {
        source_object: None,
        id: id.into(),
        creator: "controller-unit".into(),
        display_name: id.into(),
        identity: FileIdentity {
            path: format!("/controller-unit/{id}.mkv"),
            bytes: "0".into(),
            sha256: "00".repeat(32),
        },
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: Default::default(),
            streams: vec![],
            format: "synthetic-controller-unit".into(),
            container_duration: None,
            global_tags: Default::default(),
            chapters: json!([]),
            verification_scope: "No actual media in this controller test".into(),
        },
    })
}
pub(super) fn exercise() {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "unit".into());
    app.studio_mode = super::filmcraft_dock::StudioMode::ImportTools;
    port.complete(json!({"schema_version":1,"project_revision":null,"snapshot_id":"assets","snapshot_expires_at":"30","projection":"assets.summary.v1","items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"}));
    app.receive(&ctx);
    port.complete(json!({"schema_version":1,"project_revision":null,"snapshot_id":"jobs","snapshot_expires_at":"30","projection":"jobs.summary.v1","items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"}));
    app.receive(&ctx);
    exercise_registration_reply(&mut app, &port, &ctx);
    let a = asset("a");
    let b = asset("b");
    app.assets = vec![
        AssetSummary::from(a.as_ref()),
        AssetSummary::from(b.as_ref()),
    ];
    app.select_asset(&a, &ctx);
    app.schedule_output(&ctx);
    app.select_asset(&b, &ctx);
    let first = port.complete(json!({"output":"/controller-unit/a-output.mkv"}));
    assert_eq!(first.params["id"], "a");
    app.receive(&ctx);
    assert!(app.output.is_empty());
    app.schedule_output(&ctx);
    let second = port.complete(json!({"output":"/controller-unit/b-output.mkv"}));
    assert_eq!(second.params["id"], "b");
    app.receive(&ctx);
    assert_eq!(app.output, "/controller-unit/b-output.mkv");
    let generation = app.generation;
    app.select_asset(&b, &ctx);
    assert_eq!(app.generation, generation);
    assert_eq!(app.output, "/controller-unit/b-output.mkv");
    let mut reprobed = b.as_ref().clone();
    reprobed.probe.verification_scope = "Updated probe observation".into();
    app.select_asset(&reprobed, &ctx);
    assert_ne!(app.generation, generation);
    assert!(app.output.is_empty());
    app.select_asset(&a, &ctx);
    app.schedule_output(&ctx);
    app.output = "/controller-unit/manually-selected.mkv".into();
    app.changed();
    port.complete(json!({"output":"/controller-unit/a-output.mkv"}));
    app.receive(&ctx);
    assert_eq!(app.output, "/controller-unit/manually-selected.mkv");
    assert!(app.plan.is_none());
    let inventory = json!({"asset_id":"a","source_sha256":a.identity.sha256,"chapters":[]});
    app.query(
        "chapters.inspect",
        json!({"id":"a"}),
        Action::ChapterExchange,
        &ctx,
    );
    assert_eq!(port.complete(inventory).command.id, "chapters.inspect");
    app.receive(&ctx);
    assert_eq!(
        app.chapter_exchange.inventory.as_ref().unwrap().asset_id,
        "a"
    );
    let bytes = ";FFMETADATA1\n";
    let hash = nw_domain::projects::hash(bytes.as_bytes());
    let export =
        json!({"asset_id":"a","source_sha256":a.identity.sha256,"ffmetadata":bytes,"sha256":hash});
    app.query(
        "chapters.export",
        json!({"asset_id":"a"}),
        Action::ChapterExchange,
        &ctx,
    );
    assert_eq!(port.complete(export.clone()).command.id, "chapters.export");
    app.receive(&ctx);
    assert_eq!(
        app.chapter_exchange
            .document
            .as_ref()
            .unwrap()
            .bytes
            .as_slice(),
        bytes.as_bytes()
    );
    exercise_chapter_saves(&mut app, &port, &ctx, &a, &b, bytes);
    app.select_asset(&b, &ctx);
    assert!(app.chapter_exchange.document.is_none());
    assert!(app.chapter_exchange.inventory.is_none());
    assert!(
        app.accept_chapter_exchange(
            &Request::query("chapters.export", json!({"asset_id":"a"})),
            export,
            None
        )
        .is_err()
    );
    crate::observations::exercise_stream_rows(&mut app, &port, &ctx, &a);
    crate::avc_export::exercise_exact_color_review(&mut app, &port, &ctx, &a);
    exercise_ale(&mut app, &port, &ctx, &a, &b);
    exercise_inventory_saves(&mut app, &port, &ctx, &a, &b);
    crate::track_append::exercise_avc_append_form(&mut app, &ctx, a.as_ref().clone());
    let request = port.complete(json!({}));
    assert_eq!(request.command.id, "streams.add");
    assert_eq!(
        request.params,
        json!({
            "target":a.id,"output":"/controller-unit/with-sound.mp4","conversion":"forbid",
            "additions":[{"asset_id":"registered-aac","selector":{"kind":"all"}}]
        })
    );
    crate::projects::tests::controller_cases();
    crate::command_workspace::controller_cases();
    crate::jobs::exercise();
}

fn exercise_registration_reply(app: &mut WizApp, port: &Port, ctx: &egui::Context) {
    const RECEIPT: &str = "70000000-0000-4000-8000-000000000059";
    let registered = asset("registration-retry");
    let previous = asset("registration-previous");
    app.select_asset(&previous, ctx);
    app.assets = vec![AssetSummary::from(previous.as_ref())];
    let generation = app.generation;
    let scope = app.scope.replace(format!("c2NvcGU.{}", "A".repeat(43)));
    assert!(app.dispatch_mutation(
        Request::query(
            "assets.register",
            json!({"path":registered.identity.path.as_str()}),
        ),
        Action::Register,
        ctx,
    ));
    let (first, mut reply) = port.pop();
    assert_eq!(
        first.idempotency_key.as_deref(),
        Some(first.request_id.as_str())
    );
    let original = serde_json::to_vec(&first).unwrap();
    let complete = json!(registered.as_ref());
    for (result, receipt) in [
        (json!({"id":registered.id}), Some(RECEIPT)),
        (complete.clone(), None),
        (complete.clone(), Some("fixture-receipt")),
        (complete, Some("A0000000-0000-4000-8000-000000000059")),
    ] {
        let mut unconfirmed = Response::success(&first.request_id, result);
        unconfirmed.receipt_id = receipt.map(str::to_owned);
        reply(Ok(unconfirmed));
        app.receive(ctx);
        assert!(!app.request_idle());
        assert!(app.status.contains("Registration is unconfirmed"));
        assert_eq!(app.selected_asset().unwrap().id, previous.id);
        assert_eq!(app.assets.len(), 1);
        assert_eq!(app.assets[0].id, previous.id);
        assert_eq!(app.generation, generation);

        app.retry_pending(ctx);
        let (retry, next_reply) = port.pop();
        assert_eq!(serde_json::to_vec(&retry).unwrap(), original);
        reply = next_reply;
    }
    let mut accepted = Response::success(&first.request_id, registered.as_ref());
    accepted.receipt_id = Some(RECEIPT.into());
    reply(Ok(accepted));
    app.receive(ctx);
    assert!(app.request_idle());
    assert_eq!(app.selected_asset().unwrap().id, registered.id);
    assert!(app.assets.iter().any(|asset| asset.id == registered.id));
    app.scope = scope;
}

fn exercise_chapter_saves(
    app: &mut WizApp,
    port: &Port,
    ctx: &egui::Context,
    source: &Asset,
    other: &Asset,
    original: &str,
) {
    use nw_domain::time::{Rational, TimeRange};

    app.save_chapter_document(ctx);
    app.save_chapter_document(ctx);
    let (document, reply) = port.document.lock().unwrap().take().unwrap();
    assert_eq!(document.filename, "chapters.ffmetadata");
    assert_eq!(document.bytes.as_slice(), original.as_bytes());
    assert_eq!(
        document.sha256,
        nw_domain::projects::hash(original.as_bytes())
    );
    reply(Err("Save cancelled".into()));
    app.receive_chapter_save();
    assert_eq!(app.chapter_exchange.save_notice(), Some("Save cancelled"));

    let keep = [TimeRange {
        start: Rational::new(1, 2).unwrap(),
        end: Rational::new(1, 1).unwrap(),
    }];
    app.request_chapter_export(source, Some(keep.to_vec()), ctx);
    assert!(app.chapter_exchange.document.is_none());
    app.save_chapter_document(ctx);
    assert!(port.document.lock().unwrap().is_none());
    let retimed = ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=بخش\n";
    let sha256 = nw_domain::projects::hash(retimed.as_bytes());
    let request = port.complete(json!({
        "asset_id":source.id,"source_sha256":source.identity.sha256,
        "ffmetadata":retimed,"sha256":sha256
    }));
    assert_eq!(request.command.id, "chapters.export");
    assert_eq!(request.params["keep_ranges"], json!(keep));
    assert_eq!(request.params["include_global_metadata"], false);
    app.receive(ctx);
    app.save_chapter_document(ctx);
    let (document, reply) = port.document.lock().unwrap().take().unwrap();
    assert_eq!(document.filename, "chapters.ffmetadata");
    assert_eq!(document.bytes.as_slice(), retimed.as_bytes());
    assert_eq!(document.sha256, sha256);
    app.select_asset(other, ctx);
    assert!(app.chapter_exchange.document.is_none());
    reply(Ok("retimed.ffmetadata".into()));
    app.receive_chapter_save();
    assert_eq!(
        app.chapter_exchange.save_notice(),
        Some("Saved FFmetadata to retimed.ffmetadata")
    );
}

fn exercise_ale(app: &mut WizApp, port: &Port, ctx: &egui::Context, a: &Asset, b: &Asset) {
    use nw_domain::interchange::ale::Rate;

    app.select_asset(a, ctx);
    let bytes = "Heading\r\nFIELD_DELIM\tTABS\r\nData\r\nفیلم\r\n";
    let sha256 = nw_domain::projects::hash(bytes.as_bytes());
    let params = json!({"asset_ids":["a"],"frame_rate":"24"});
    let mut result = json!({
        "asset_ids":["a"],"frame_rate":"24","document":bytes,"document_sha256":sha256
    });
    app.prepare_ale(ctx);
    let request = port.complete(result.clone());
    assert_eq!(request.command.id, "interchange.ale.export");
    assert_eq!(request.params, params);
    app.receive(ctx);
    assert_eq!(app.ale_export.copy_text(), Some(bytes));
    app.save_ale(ctx);
    app.save_ale(ctx);
    let (saved, reply) = port.document.lock().unwrap().take().unwrap();
    assert_eq!(saved.filename, "media.ale");
    assert_eq!(saved.bytes.as_slice(), bytes.as_bytes());
    assert_eq!(saved.sha256, sha256);
    reply(Ok("media.ale".into()));
    app.receive_ale_save();
    assert_eq!(app.ale_export.notice(), Some("Saved ALE to media.ale"));
    app.save_ale(ctx);
    let (_, reply) = port.document.lock().unwrap().take().unwrap();
    reply(Err("Save cancelled".into()));
    app.receive_ale_save();
    assert_eq!(app.ale_export.notice(), Some("Save cancelled"));

    app.ale_export.set_rate(Rate::Fps25);
    assert!(app.ale_export.copy_text().is_none());
    assert!(app.accept_ale(&request, result.clone(), None).is_err());
    app.ale_export.set_rate(Rate::Fps24);
    assert!(
        app.accept_ale(&request, result.clone(), Some("receipt"))
            .is_err()
    );
    result["frame_rate"] = json!("25");
    assert!(app.accept_ale(&request, result.clone(), None).is_err());
    result["frame_rate"] = json!("24");
    let mut unknown_field = result.clone();
    unknown_field["filename"] = json!("owner-selected.ale");
    assert!(app.accept_ale(&request, unknown_field, None).is_err());
    result["document"] = json!("Digest must catch this change");
    assert!(app.accept_ale(&request, result.clone(), None).is_err());
    assert!(app.ale_export.copy_text().is_none());
    app.select_asset(b, ctx);
    result["document"] = json!(bytes);
    assert!(app.accept_ale(&request, result, None).is_err());
    assert!(app.ale_export.copy_text().is_none());
}

fn exercise_inventory_saves(
    app: &mut WizApp,
    port: &Port,
    ctx: &egui::Context,
    asset: &Asset,
    other: &Asset,
) {
    use nw_domain::reports::registered_inventory::{COMMAND, Format, render};

    let mut replaced = asset.clone();
    replaced.identity.sha256 = "ab".repeat(32);
    app.select_asset(asset, ctx);
    for (format, other) in [
        (Format::Html, other),
        (Format::Text, other),
        (Format::Json, &replaced),
    ] {
        app.set_inventory_format(format);
        app.prepare_inventory_report(asset, ctx);
        app.save_inventory_report(ctx);
        assert!(port.document.lock().unwrap().is_none());
        let report = render(asset, format).unwrap();
        let request = port.complete(json!(report));
        assert_eq!(request.command.id, COMMAND);
        assert_eq!(request.params["asset_id"], asset.id);
        assert_eq!(request.params.get("format"), json!(report).get("format"));
        app.receive(ctx);
        app.save_inventory_report(ctx);
        app.save_inventory_report(ctx);
        let (document, reply) = port.document.lock().unwrap().take().unwrap();
        assert_eq!(document.filename, format.filename());
        assert_eq!(document.bytes, report.document.as_bytes());
        assert_eq!(document.sha256, report.document_sha256);
        app.select_asset(other, ctx);
        app.save_inventory_report(ctx);
        assert!(port.document.lock().unwrap().is_none());
        assert!(
            app.accept_inventory_report(&request, json!(report), None)
                .is_err()
        );

        app.select_asset(asset, ctx);
        app.select_asset(other, ctx);
        app.prepare_inventory_report(other, ctx);
        let other_report = render(other, Format::Html).unwrap();
        port.complete(json!(other_report));
        app.receive(ctx);
        assert_eq!(
            app.inventory_report.prepared_sha256(),
            Some(other_report.document_sha256.as_str())
        );
        app.save_inventory_report(ctx);
        assert!(port.document.lock().unwrap().is_none());

        reply(Ok(document.filename));
        app.receive_inventory_save();
        assert!(app.inventory_report.save_notice().is_none());
        assert_eq!(
            app.inventory_report.prepared_sha256(),
            Some(other_report.document_sha256.as_str())
        );
        app.save_inventory_report(ctx);
        let (next, reply) = port.document.lock().unwrap().take().unwrap();
        assert_eq!(next.sha256, other_report.document_sha256);
        reply(Err("Save cancelled".into()));
        app.receive_inventory_save();
        assert_eq!(app.inventory_report.save_notice(), Some("Save cancelled"));
        app.select_asset(asset, ctx);
        assert!(app.inventory_report.save_notice().is_none());
        if format != Format::Html {
            assert!(
                app.accept_inventory_report(&request, json!(report), None)
                    .is_err()
            );
        }
    }
    let mut large = asset.clone();
    large
        .probe
        .global_tags
        .insert("oversized".into(), "<".repeat(32 * 1024));
    for format in [Format::Text, Format::Json] {
        assert_eq!(render(&large, format).unwrap_err().code, "RESOURCE_LIMIT");
    }
}
