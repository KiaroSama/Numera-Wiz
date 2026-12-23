//! Canonical request assertions for both timeline export modes and clip selection.
use super::*;
mod curves;

pub(super) fn cases() {
    bin_sort_uses_the_canonical_projection();
    selected_clips_drive_shared_edits();
    clip_gain_uses_the_held_audio_selection();
    mix_peak_keeps_the_held_scope();
    clip_rename_captures_one_committed_clip();
    timeline_export_modes_match_canonical_requests();
    program_save_keeps_the_selected_range();
    source_save_keeps_the_selected_streams_and_digest();
    #[cfg(not(target_arch = "wasm32"))]
    native_monitor_lease_discards_expired_pixels();
    picture_effect_controls_match_canonical_requests();
    channel_arithmetic_matches_canonical_requests();
    curves::exercise();
    paste_picture_effects_keeps_the_capture_and_destination_distinct();
    signal_scope_requests_match_the_captured_frame();
    signal_statistics_discard_an_older_frame();
}

fn mix_peak_keeps_the_held_scope() {
    use nw_domain::projects::{
        EntityId,
        mix_peak::{COMMAND, Input},
    };
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.view.range.end = Rational::new(1, 1).unwrap();
    let group = app.projects.group.clone().unwrap();
    let input = Input {
        sequence_id: EntityId::parse(group.view.sequence.as_deref().unwrap()).unwrap(),
        revision: Revision::parse(&group.key.revision).unwrap(),
        range: group.view.range,
        target_centidbfs: -602,
    };
    let response = json!({"project_id":PROJECT, "sequence_id":input.sequence_id,
        "revision":input.revision,"range":input.range,"target_centidbfs":-602,"sample_rate":48000,
        "samples_per_channel":48000,"original_peak":{"kind":"finite","micro_db":-14540175},
        "prediction":{"gain_centidb":852,"measured_peak":{"kind":"finite","micro_db":-6020070}}});
    let mut wrong = response.clone();
    wrong["samples_per_channel"] = json!(47999);
    app.submit_mix_peak(&group, &input, &ctx);
    let request = port.complete(wrong);
    app.receive(&ctx);
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.params, json!(input));
    assert!(request.project.unwrap().expected_revision.is_none());
    assert!(app.projects.mix_peak.review.is_none());
    app.submit_mix_peak(&group, &input, &ctx);
    port.complete(response);
    app.receive(&ctx);
    assert_eq!(
        app.projects
            .mix_peak
            .review
            .as_ref()
            .unwrap()
            .samples_per_channel,
        48000
    );
}

fn clip_gain_uses_the_held_audio_selection() {
    use nw_domain::projects::clip_gain::{COMMAND, Mode};

    let (mut app, port, ctx) = group_selection_ready(2);
    let ids = [selected_clip_id(0), selected_clip_id(1)];
    app.project_toggle_clip_seed(&ids[1]);
    app.project_toggle_clip_seed(&ids[0]);
    app.apply_project_clip_gain(Mode::Set, -1000, &ctx);
    assert!(
        port.empty(),
        "Known video targets cannot receive audio gain"
    );
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.track.as_mut().unwrap().kind = TrackKind::Audio;
    group.tracks.items[0].kind = TrackKind::Audio;
    group.clip.as_mut().unwrap().locked = true;
    app.apply_project_clip_gain(Mode::Set, -1000, &ctx);
    assert!(port.empty(), "A locked target blocks the whole selection");
    Arc::make_mut(app.projects.group.as_mut().unwrap())
        .clip
        .as_mut()
        .unwrap()
        .locked = false;
    app.projects.clip_selection.as_mut().unwrap().revision = "0".into();
    app.apply_project_clip_gain(Mode::Set, -1000, &ctx);
    assert!(
        port.empty(),
        "A stale selection cannot target the inspected clip"
    );
    app.projects.clip_selection.as_mut().unwrap().revision = "1".into();
    app.apply_project_clip_gain(Mode::Set, 2401, &ctx);
    assert!(port.empty(), "An invalid value cannot reach the owner");
    assert!(
        Arc::make_mut(app.projects.group.as_mut().unwrap())
            .viewport
            .items
            .pop()
            .is_some()
    );
    app.apply_project_clip_gain(Mode::Adjust, 250, &ctx);
    let (request, _) = port.pop();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(
        request.params,
        json!({"clip_ids":ids,"mode":"adjust","value_centidb":250})
    );
    let project = request.project.unwrap();
    assert_eq!(project.id, PROJECT);
    assert_eq!(project.expected_revision.as_deref(), Some("1"));
    assert_eq!(request.idempotency_key, Some(request.request_id));
    assert!(app.projects.stale && port.empty());
}

fn paste_picture_effects_keeps_the_capture_and_destination_distinct() {
    use nw_domain::projects::clipboard::{APPLY_PICTURE_ATTRIBUTES, COPY};
    let (mut app, port, ctx) = group_selection_ready(2);
    let source = selected_clip_id(0);
    let target = selected_clip_id(1);
    let effect = "9eeb903f-ff02-4f9d-9980-50e3f6c44c21";
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.clip_enabled = true;
    group.picture_effects = vec![serde_json::from_value(json!({"id":effect,"effect":{
        "capability_id":"nw.video.color.invert_channels","channels":"red","mix_basis_points":10000,"bypass":false
    }})).unwrap()];
    app.capture_project_clipboard(Some(&source), &ctx);
    let captured = json!({"schema_version":1,"project_id":PROJECT,"sequence_id":SELECT_SEQUENCE,
        "source_revision":"1","clip_ids":[source],"linked_clip_ids":[source],
        "timeline_span":{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"25"}},
        "clipboard_digest":"ab".repeat(32)});
    let copy = port.complete(captured.clone());
    assert_eq!(copy.command.id, COPY);
    assert_eq!(copy.params["clip_ids"], json!([source]));
    app.receive(&ctx);
    app.paste_clipboard_picture_effects(&ctx);
    assert!(port.empty(), "the clipboard cannot target its own source");
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.view.clip = Some(target.clone());
    group.key.revision = "2".into();
    app.paste_clipboard_picture_effects(&ctx);
    assert!(port.empty(), "the clipboard cannot cross revisions");
    Arc::make_mut(app.projects.group.as_mut().unwrap())
        .key
        .revision = "1".into();
    app.paste_clipboard_picture_effects(&ctx);
    let (request, _) = port.pop();
    assert_eq!(request.command.id, APPLY_PICTURE_ATTRIBUTES);
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
    assert_eq!(
        request.params,
        json!({"source":captured,"target_clip_id":target,"effect_ids":[effect]})
    );
    assert!(request.idempotency_key.is_some() && request.replay_scope.is_some());
}

fn clip_rename_captures_one_committed_clip() {
    use crate::projects::clip_rename::Draft;
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    assert_eq!(group.clip_name.as_deref(), Some("Clip"));
    let clip = group.view.clip.clone().unwrap();
    group.clip.as_mut().unwrap().locked = true;
    app.projects.forms.clip_rename = Some(Draft::new(group, &clip, "Édit — first take".into()));
    assert!(!app.project_rename_clip(&ctx));
    assert!(port.empty());
    Arc::make_mut(app.projects.group.as_mut().unwrap())
        .clip
        .as_mut()
        .unwrap()
        .locked = false;
    app.project_toggle_clip_seed(&selected_clip_id(1));
    assert!(app.project_rename_clip(&ctx));
    let (request, _) = port.pop();
    assert_eq!(
        request.command.id,
        nw_domain::projects::clip_rename::COMMAND
    );
    let project = request.project.as_ref().unwrap();
    assert_eq!(project.id, PROJECT);
    assert_eq!(project.expected_revision.as_deref(), Some("1"));
    assert_eq!(
        request.params,
        json!({"clip_id":clip,"name":"Édit — first take"})
    );
    assert!(request.idempotency_key.is_some() && request.replay_scope.is_some());
    assert!(
        super::super::clip_rename::accepted_name(
            &request,
            &json!({"created":{"clip_id":selected_clip_id(1)}})
        )
        .is_err()
    );
    assert_eq!(
        super::super::clip_rename::accepted_name(&request, &json!({"created":{"clip_id":clip}}))
            .unwrap(),
        "Édit — first take"
    );
}

fn bin_sort_uses_the_canonical_projection() {
    let mut view = View::new(PROJECT.into());
    view.bin = Some(SELECT_SEQUENCE.into());
    assert_eq!(view.bin_page_request().0, "projects.inspect");
    view.asset_sort = asset_query::Sort::NameDesc;
    let (command, params) = view.bin_page_request();
    assert_eq!(command, asset_query::COMMAND);
    assert_eq!(params["bin_id"], SELECT_SEQUENCE);
    assert_eq!(params["sort"], "name_desc");
    assert!(params["filter"].is_null());
    view.asset_preset = Some(nw_domain::projects::EntityId::parse(SELECT_SEQUENCE).unwrap());
    let (command, params) = view.bin_page_request();
    assert_eq!(command, asset_query::COMMAND);
    assert_eq!(params["preset_id"], SELECT_SEQUENCE);
    assert!(params.get("sort").is_none());
    assert!(params.get("filter").is_none());
    view.clear_asset_view_options();
    assert_eq!(view.bin_page_request().0, "projects.inspect");
}

fn signal_scope_requests_match_the_captured_frame() {
    use crate::projects::signal_scopes::ScopeMode;
    use nw_domain::scopes::{COMMAND, ScopeKind, ScopeRequest};
    let (mut app, port, ctx) = group_selection_ready(1);
    let at = Rational::new(1, 25).unwrap();
    app.projects.forms.preview_at = forms::ExactForm::new("1", "25");
    app.request_timeline_scope(ScopeMode::Raster(ScopeKind::LumaHistogram), &ctx)
        .unwrap();
    let (request, _) = port.pop();
    let expected: ScopeRequest = serde_json::from_value(request.params.clone()).unwrap();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.project.as_ref().unwrap().id, PROJECT);
    assert_eq!(expected.sequence_id.as_str(), SELECT_SEQUENCE);
    assert_eq!(expected.at, at);
    let pixels = vec![0; expected.kind.rgba_bytes()];
    let result = json!({
        "project_id":PROJECT,"selection":expected,
        "interval":{"start":at,"end":Rational::new(2,25).unwrap()},
        "origin":{"kind":"gap"},"original_source_pts":null,"signal_profile":"monitor_rgb8_to_bt709_limited",
        "component_sha256":"a".repeat(64),"graph_sha256":"b".repeat(64),"monitor_rgba_sha256":"c".repeat(64),
        "rgba_sha256":nw_domain::projects::hash(&pixels),"width":256,"height":128,"rgba_base64":STANDARD.encode(pixels),
    });
    app.accept_timeline_scope(&request, result.clone(), &ctx)
        .unwrap();
    assert!(app.projects.scope_image.is_some());
    app.projects.scope_generation += 1;
    assert!(
        app.accept_timeline_scope(&request, result.clone(), &ctx)
            .is_err()
    );
    let document = nw_domain::download::inline_document(COMMAND, &result)
        .unwrap()
        .unwrap();
    assert!(document.bytes.starts_with(b"P7\nWIDTH 256\nHEIGHT 128\n"));
}

fn signal_statistics_discard_an_older_frame() {
    use crate::projects::signal_scopes::ScopeMode;
    use nw_domain::scopes::{STATISTICS_COMMAND, StatisticsRequest};
    let (mut app, port, ctx) = group_selection_ready(1);
    app.projects.forms.preview_at = forms::ExactForm::new("1", "25");
    app.request_timeline_scope(ScopeMode::Statistics, &ctx)
        .unwrap();
    let (request, _) = port.pop();
    assert_eq!(request.command.id, STATISTICS_COMMAND);
    assert_eq!(request.project.as_ref().unwrap().id, PROJECT);
    let selected: StatisticsRequest = serde_json::from_value(request.params.clone()).unwrap();
    let result = json!({
        "project_id":PROJECT, "selection":selected,
        "interval":{"start":selected.at,"end":Rational::new(2,25).unwrap()},
        "origin":{"kind":"gap"}, "original_source_pts":null,"signal_profile":"monitor_rgb8_to_bt709_limited",
        "component_sha256":"a".repeat(64), "graph_sha256":"b".repeat(64),"monitor_rgba_sha256":"c".repeat(64),
        "statistics":{
            "y":{"min":16,"p10":16,"mean":16.0,"p90":16,"max":16},
            "cb":{"min":128,"p10":128,"mean":128.0,"p90":128,"max":128},
            "cr":{"min":128,"p10":128,"mean":128.0,"p90":128,"max":128},
        },
    });
    app.accept_signal_statistics(&request, result.clone())
        .unwrap();
    assert!(app.projects.scope_statistics.is_some());
    app.projects.forms.preview_at = forms::ExactForm::new("2", "25");
    assert!(
        app.accept_signal_statistics(&request, result.clone())
            .is_err()
    );
    app.projects.forms.preview_at = forms::ExactForm::new("1", "25");
    app.projects.scope_generation += 1;
    assert!(app.accept_signal_statistics(&request, result).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
fn native_monitor_lease_discards_expired_pixels() {
    use crate::{NativePictureFrame, NativePictureMailbox};
    use std::time::Instant;

    let frame = || NativePictureFrame {
        width: 1,
        height: 1,
        at: Rational::ZERO,
        rgba: vec![0, 0, 0, 255],
    };
    let mailbox = NativePictureMailbox::default();
    mailbox.publish(frame());
    assert!(mailbox.display_allowed() && mailbox.take().0.is_some());
    mailbox.publish(frame());
    mailbox.set_display_deadline(Instant::now());
    assert!(!mailbox.display_allowed() && mailbox.take().0.is_none());
    mailbox.publish(frame());
    assert!(!mailbox.display_allowed() && mailbox.take().0.is_none());
}

fn program_save_keeps_the_selected_range() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.view.range = TimeRange {
        start: Rational::new(2, 5).unwrap(),
        end: Rational::new(6, 5).unwrap(),
    };
    app.start_project_program_save(&ctx);
    app.start_project_program_save(&ctx);
    let (request, control, reply) = {
        let mut saves = port.program_saves.lock().unwrap();
        assert_eq!(saves.len(), 1);
        saves.pop().unwrap()
    };
    assert_eq!(request.command.id, "previews.program_playback");
    assert_eq!(
        request.params,
        json!({
            "sequence_id":SELECT_SEQUENCE,
            "revision":"1",
            "range":{"start":{"num":"2","den":"5"},"end":{"num":"6","den":"5"}}
        })
    );
    let project = request.project.unwrap();
    assert_eq!(project.id, PROJECT);
    assert!(project.expected_revision.is_none());
    assert!(request.idempotency_key.is_none() && port.empty());
    drop(nw_domain::download::SaveSession(control));
    reply(Ok("program-preview.mp4".into()));
    app.projects.program_save.receive();
    app.set_program_resolution(nw_domain::preview::ProgramPreviewResolution::Hd720p);
    app.start_project_program_save(&ctx);
    let (high, control, reply) = port.program_saves.lock().unwrap().pop().unwrap();
    assert_eq!(high.params["resolution"], "hd720p");
    assert_eq!(high.params["range"], request.params["range"]);
    drop(nw_domain::download::SaveSession(control));
    reply(Ok("program-preview-720p.mp4".into()));
    app.projects.program_save.receive();
    app.mark_project_command_stale(PROJECT);
    app.start_project_program_save(&ctx);
    assert!(app.projects.stale && port.program_saves.lock().unwrap().is_empty());
}

fn source_save_keeps_the_selected_streams_and_digest() {
    let (mut app, port, ctx) = boot();
    let mut asset = fixture_asset();
    asset.identity.sha256 = "19".repeat(32);
    asset.probe.streams.push(nw_domain::mux::Stream {
        index: 11,
        kind: nw_domain::mux::StreamKind::Audio,
        codec: "flac".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    });
    asset
        .probe
        .stream_details
        .insert(11, json!({"sample_rate":"48000","channel_layout":"stereo"}));
    app.start_source_preview_save(&asset, 7, Some(11), &ctx);
    app.start_source_preview_save(&asset, 8, None, &ctx);
    let (request, source_sha256, control, reply) = {
        let mut saves = port.source_saves.lock().unwrap();
        assert_eq!(saves.len(), 1);
        saves.pop().unwrap()
    };
    assert_eq!(request.command.id, "previews.source_segment");
    assert_eq!(
        request.params,
        json!({"asset_id":asset.id,"video_stream":7,"audio_stream":11})
    );
    assert_eq!(source_sha256, asset.identity.sha256);
    assert!(request.project.is_none() && request.idempotency_key.is_none() && port.empty());
    app.source_preview = Default::default();
    assert!(control.is_cancelling());
    reply(Err("Source selection changed".into()));
    app.source_preview.save.receive();
    assert!(!app.source_preview.save.active());
}

fn picture_effect_controls_match_canonical_requests() {
    use crate::projects::widgets::effects::EffectEdit;
    use nw_domain::projects::{
        EntityId,
        effects::{ClipEffect, EnableKeyframe, InvertChannels, PictureEffect},
    };
    let id = EntityId::parse("36f09254-96be-4da5-9ccb-9c1525e35919").unwrap();
    let effect = PictureEffect::Invert {
        channels: InvertChannels::Blue,
        mix_basis_points: 5000,
        bypass: false,
        enable_keys: vec![EnableKeyframe {
            id: EntityId::parse("b15b891e-7a8e-42cd-8cf8-7c60c38a2197").unwrap(),
            source_time: Rational::new(1, 4).unwrap(),
            enabled: false,
        }],
    };
    let clip = selected_clip_id(0);
    let item = ClipEffect {
        id: id.clone(),
        effect: effect.clone(),
    };
    for (action, command, expected) in [
        (
            EffectEdit::Add,
            "effects.add",
            json!({
                "clip_id":clip,
                "effect":{"capability_id":"nw.video.color.invert_channels","channels":"rgb","mix_basis_points":10000,"bypass":false}
            }),
        ),
        (
            EffectEdit::AddBrightnessContrast,
            "effects.add",
            json!({
                "clip_id":clip,
                "effect":{
                    "capability_id":"nw.video.color.brightness_contrast","signal_domain":"rgb8",
                    "brightness_steps":0,"contrast_basis_points":10000,"bypass":false
                }
            }),
        ),
        (
            EffectEdit::AddHorizontalFlip,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.geometry.flip_horizontal","bypass":false}}),
        ),
        (
            EffectEdit::AddVerticalFlip,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.geometry.flip_vertical","bypass":false}}),
        ),
        (
            EffectEdit::AddTransform,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.geometry.transform","bypass":false,
                "placement":{"rotation":"none","horizontal_basis_points":0,"vertical_basis_points":0}}}),
        ),
        (
            EffectEdit::AddMonochrome,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.monochrome",
                "method":"luminance_matrix","signal_domain":"srgb8","bypass":false}}),
        ),
        (
            EffectEdit::AddLumaRange,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.luma_range_visualizer",
                "signal_domain":"srgb8","bypass":false,
                "settings":{"low_luma":0,"high_luma":255,"softness_basis_points":0,"invert":false}}}),
        ),
        (
            EffectEdit::AddPosterize,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.posterize",
                "signal_domain":"rgb8","levels":7,"bypass":false}}),
        ),
        (
            EffectEdit::AddGamma,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.gamma",
                "signal_domain":"rgb8","exponent_tenths":10,"bypass":false}}),
        ),
        (
            EffectEdit::AddLevels,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.levels",
                "signal_domain":"rgb8","bypass":false,
                "settings":{"input_black":0,"input_white":255,"output_black":0,
                    "output_white":255,"gamma_hundredths":100}}}),
        ),
        (
            EffectEdit::AddTint,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.two_color_tint",
                "bypass":false,"settings":{"black_rgb":[0,0,0],"white_rgb":[255,255,255],
                    "amount_basis_points":10000}}}),
        ),
        (
            EffectEdit::AddChannelMix,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.color.channel_matrix",
                "signal_domain":"rgb8","bypass":false,
                "settings":{"red":[10000,0,0,0],"green":[0,10000,0,0],
                    "blue":[0,0,10000,0],"monochrome":false}}}),
        ),
        (
            EffectEdit::AddCrop,
            "effects.add",
            json!({"clip_id":clip,"effect":{"capability_id":"nw.video.mask.crop","bypass":false,
                "margins":{"left_basis_points":0,"top_basis_points":0,"right_basis_points":0,"bottom_basis_points":0}}}),
        ),
        (
            EffectEdit::Update {
                item: item.clone(),
                index: Some(1),
            },
            "effects.update",
            json!({"clip_id":clip,"effect_id":id,"effect":effect,"index":1}),
        ),
        (
            EffectEdit::Remove(id.clone()),
            "effects.remove",
            json!({"clip_id":clip,"effect_id":id}),
        ),
    ] {
        let (mut app, port, ctx) = group_selection_ready(2);
        let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
        let second = ClipEffect {
            id: EntityId::parse("b73515ba-a093-4828-a5cf-3b53da6c93f8").unwrap(),
            effect: effect.clone(),
        };
        let stack = vec![item.clone(), second];
        group.picture_effects = stack.clone();
        app.project_edit_effect(action, &ctx);
        let (request, _) = port.pop();
        assert_eq!(request.command.id, command);
        assert_eq!(request.params, expected);
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert_eq!(project.expected_revision.as_deref(), Some("1"));
        assert_eq!(request.idempotency_key, Some(request.request_id));
        assert!(app.projects.stale);
        assert_eq!(app.projects.group.as_ref().unwrap().picture_effects, stack);
        assert!(port.empty());
    }

    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.clip.as_mut().unwrap().locked = true;
    app.project_edit_effect(EffectEdit::Add, &ctx);
    assert!(port.empty());
}

fn channel_arithmetic_matches_canonical_requests() {
    use crate::projects::widgets::effects::EffectEdit;
    use nw_domain::projects::{
        EntityId,
        effects::{
            ArithmeticOperation, ArithmeticOverflow, ClipEffect, EnableKeyframe, PictureEffect,
            SignalDomain,
        },
    };

    let clip = selected_clip_id(0);
    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_edit_effect(EffectEdit::AddArithmetic, &ctx);
    let (add, _) = port.pop();
    assert_eq!(add.command.id, "effects.add");
    assert_eq!(
        add.params,
        json!({"clip_id":clip,"effect":{
            "capability_id":"nw.video.channels.arithmetic","signal_domain":"rgb8",
            "operation":"add","operands_rgb":[0,0,0],"overflow":"clip","bypass":false
        }})
    );
    assert_eq!(add.project.unwrap().expected_revision.as_deref(), Some("1"));
    assert!(app.projects.stale && port.empty());

    let operations = [
        (ArithmeticOperation::And, "and"),
        (ArithmeticOperation::Or, "or"),
        (ArithmeticOperation::Xor, "xor"),
        (ArithmeticOperation::Add, "add"),
        (ArithmeticOperation::Subtract, "subtract"),
        (ArithmeticOperation::Difference, "difference"),
        (ArithmeticOperation::Min, "min"),
        (ArithmeticOperation::Max, "max"),
        (ArithmeticOperation::BlockAbove, "block_above"),
        (ArithmeticOperation::BlockBelow, "block_below"),
        (ArithmeticOperation::Slice, "slice"),
        (ArithmeticOperation::Multiply, "multiply"),
        (ArithmeticOperation::Screen, "screen"),
    ];
    assert_eq!(ArithmeticOperation::ALL.len(), operations.len());
    let id = EntityId::parse("36f09254-96be-4da5-9ccb-9c1525e35919").unwrap();
    let hold = EnableKeyframe {
        id: EntityId::parse("b15b891e-7a8e-42cd-8cf8-7c60c38a2197").unwrap(),
        source_time: Rational::new(1, 4).unwrap(),
        enabled: false,
    };
    let original = ClipEffect {
        id: id.clone(),
        effect: serde_json::from_value(add.params["effect"].clone()).unwrap(),
    };
    for (operation, wire) in operations {
        assert!(ArithmeticOperation::ALL.contains(&operation));
        let (mut app, port, ctx) = group_selection_ready(2);
        app.project_toggle_clip_seed(&selected_clip_id(1));
        Arc::make_mut(app.projects.group.as_mut().unwrap()).picture_effects =
            vec![original.clone()];
        let effect = PictureEffect::Arithmetic {
            signal_domain: SignalDomain::Rgb8,
            operation,
            operands_rgb: [0, 127, 255],
            overflow: ArithmeticOverflow::Clip,
            bypass: true,
            enable_keys: vec![hold.clone()],
        };
        app.project_edit_effect(
            EffectEdit::Update {
                item: ClipEffect {
                    id: id.clone(),
                    effect,
                },
                index: None,
            },
            &ctx,
        );
        let (request, _) = port.pop();
        assert_eq!(request.command.id, "effects.update");
        assert_eq!(
            request.params,
            json!({"clip_id":clip,"effect_id":id,"effect":{
                "capability_id":"nw.video.channels.arithmetic","signal_domain":"rgb8",
                "operation":wire,"operands_rgb":[0,127,255],"overflow":"clip","bypass":true,
                "enable_keys":[{"id":hold.id,"source_time":{"num":"1","den":"4"},"enabled":false}]
            }})
        );
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert_eq!(project.expected_revision.as_deref(), Some("1"));
        assert_eq!(request.idempotency_key, Some(request.request_id));
        assert!(app.projects.stale && port.empty());
        assert_eq!(
            app.projects
                .group
                .as_ref()
                .unwrap()
                .picture_effects
                .as_slice(),
            std::slice::from_ref(&original)
        );
    }
}

fn selected_clips_drive_shared_edits() {
    let ids = [selected_clip_id(0), selected_clip_id(1)];
    for (edit, command, fields) in [
        (
            ClipEdit::Move(Rational::new(1, 25).unwrap()),
            "clips.move",
            json!({"delta":{"num":"1","den":"25"},"collision":"reject"}),
        ),
        (
            ClipEdit::Trim {
                head: Rational::ZERO,
                tail: Rational::new(1, 25).unwrap(),
            },
            "clips.trim",
            json!({"head":{"num":"0","den":"1"},"tail":{"num":"1","den":"25"}}),
        ),
        (ClipEdit::Lift, "clips.remove", json!({"mode":"lift"})),
        (
            ClipEdit::SetLocked(true),
            "clips.set_locked",
            json!({"locked":true}),
        ),
        (
            ClipEdit::SetLocked(false),
            "clips.set_locked",
            json!({"locked":false}),
        ),
        (
            ClipEdit::UpdateEnabled(nw_domain::projects::clip_participation::Enabled::Toggle(
                nw_domain::projects::clip_participation::Toggle::ToggleEach,
            )),
            nw_domain::projects::clip_participation::COMMAND,
            json!({"enabled":"toggle_each"}),
        ),
    ] {
        let (mut app, port, ctx) = group_selection_with_tracks(2, Some(true));
        app.project_toggle_clip_seed(&ids[1]);
        app.project_toggle_clip_seed(&ids[0]);
        open_unrelated_group_track(&mut app, &port, &ctx, 2);
        app.project_edit_clips(edit, &ctx);
        let (request, _) = port.pop();
        let mut expected = fields;
        expected["clip_ids"] = json!(ids);
        expected["link_policy"] = json!("expand");
        assert_eq!(request.command.id, command);
        assert_eq!(request.params, expected);
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert_eq!(project.expected_revision.as_deref(), Some("1"));
        assert_eq!(request.idempotency_key, Some(request.request_id));
        assert!(app.projects.stale && port.empty());
    }

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&ids[1]);
    app.projects.clip_selection.as_mut().unwrap().revision = "0".into();
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    assert!(
        port.empty(),
        "Stale seeds cannot fall back to an inspected clip"
    );
    app.projects.clip_selection = None;
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    assert_eq!(
        port.pop().0.params,
        json!({"clip_ids":[ids[0]],"mode":"lift","link_policy":"expand"})
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&ids[1]);
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    port.accept(json!({"project_id":PROJECT,"revision":"2","created":{},"changed_ids":[ids[1],SELECT_TRACK]}));
    app.receive(&ctx);
    assert!(matches!(
        &app.projects.navigation,
        Some(Navigation::Open(view)) if view.clip.as_deref() == Some(ids[0].as_str())
    ));
    assert!(app.projects.clip_selection.is_none());
}

fn timeline_export_modes_match_canonical_requests() {
    for (mode, command, contract_fields) in [
        (
            TimelineExportMode::Mixed,
            "timeline.render_mixed",
            json!({"contract_kind":"media_v2"}),
        ),
        (
            TimelineExportMode::MixedWithCaptions,
            "timeline.render_mixed",
            json!({"contract_kind":"media_v2"}),
        ),
        (TimelineExportMode::Finite, "timeline.render", json!({})),
    ] {
        let (mut app, port, ctx) = group_selection_ready(2);
        assert_eq!(app.projects.export_mode, TimelineExportMode::Mixed);
        app.projects.export_mode = mode;
        let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
        group.view.range = TimeRange {
            start: Rational::new(2, 5).unwrap(),
            end: Rational::new(6, 5).unwrap(),
        };
        app.review_timeline_export(&ctx);
        let (request, _) = port.pop();
        let mut expected = contract_fields;
        expected["sequence_id"] = json!(SELECT_SEQUENCE);
        expected["revision"] = json!("1");
        expected["range"] = json!({"start":{"num":"2","den":"5"},"end":{"num":"6","den":"5"}});
        expected["output"] = json!({"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}});
        if mode == TimelineExportMode::Finite {
            expected["output"]["audio"] = json!("silence");
        }
        if mode == TimelineExportMode::MixedWithCaptions {
            expected["output"]["captions"] = json!("subrip");
        }
        assert_eq!(request.command.id, command);
        assert_eq!(request.params, expected);
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert!(project.expected_revision.is_none());
        assert!(request.idempotency_key.is_none() && port.empty());
    }

    let (mut app, port, ctx) = group_selection_ready(2);
    app.mark_project_command_stale(BIN);
    assert!(app.project_ready());
    app.mark_project_command_stale(PROJECT);
    app.review_timeline_export(&ctx);
    assert!(app.projects.stale && port.empty());
}
