//! Exercise Program selection and generation on the native controller.
use super::*;
use nw_domain::preview::ProgramPreviewResolution;

pub(super) fn previews() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let mut group = app.projects.group.as_deref().unwrap().clone();
    let start = Rational::new(2, 25).unwrap();
    app.set_program_resolution(ProgramPreviewResolution::Hd720p);
    group.view.range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(3, 1).unwrap(),
    };
    let too_long = app
        .prepare_raw_native_picture(&group, SELECT_SEQUENCE, true)
        .unwrap_err();
    assert!(too_long.contains("at most two seconds"));
    group.view.range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(2, 1).unwrap(),
    };
    let (high, _) = app
        .prepare_raw_native_picture(&group, SELECT_SEQUENCE, true)
        .unwrap();
    assert_eq!((high.width, high.height), (1280, 720));
    assert_eq!(high.range, group.view.range);
    app.start_retained_native_picture(&group, SELECT_SEQUENCE, &ctx);
    let (prepared, rate, audio, retired) = port.native_programs.lock().unwrap().pop().unwrap();
    assert_eq!(prepared.params["resolution"], "hd720p");
    assert_eq!(prepared.params["range"], json!(group.view.range));
    assert_eq!(rate, group.sequence.as_ref().unwrap().settings.frame_rate);
    assert!(audio);
    app.set_project_playhead(start);
    assert!(retired.cancelled());
    retired.publish(crate::NativePictureFrame {
        width: 1280,
        height: 720,
        at: Rational::ZERO,
        rgba: vec![7; 1280 * 720 * 4],
    });
    assert!(retired.take().0.is_none());

    app.set_program_resolution(ProgramPreviewResolution::Compact);
    app.start_retained_native_picture(&group, SELECT_SEQUENCE, &ctx);
    let (compact, _, _, current) = port.native_programs.lock().unwrap().pop().unwrap();
    assert!(compact.params.get("resolution").is_none());
    assert_ne!(current.generation(), retired.generation());
    let high_rate = Rational::new(60, 1).unwrap();
    group.sequence.as_mut().unwrap().settings.frame_rate = high_rate;
    app.set_program_resolution(ProgramPreviewResolution::Hd720p);
    assert!(current.cancelled());
    let rejected = app
        .prepare_program_selection(&group, SELECT_SEQUENCE, group.view.range)
        .unwrap_err();
    assert!(rejected.contains("30 fps"));
    assert!(port.native_programs.lock().unwrap().is_empty());
    retire_prepared_browser_responses();
}

fn retire_prepared_browser_responses() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let dispatch = |app: &mut WizApp| {
        let group = app.projects.group.as_ref().unwrap();
        let selection = app
            .prepare_program_selection(group, SELECT_SEQUENCE, group.view.range)
            .unwrap();
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        let request = app
            .new_request(
                nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                json!(selection),
                Some(project),
            )
            .unwrap();
        let action = app.project_action(Phase::ProgramSegment(app.projects.program_generation));
        app.dispatch(request, action, &ctx);
        port.pop()
    };
    for kind in 0..4 {
        let (request, reply) = dispatch(&mut app);
        app.stop_project_playback();
        assert!(app.waiting && app.pending.is_some());
        let status = app.status.clone();
        let response = match kind {
            0 => Err("Program transport failed".into()),
            1 => Ok(Response::error(
                &request.request_id,
                nw_domain::DomainError::new("RESOURCE_LIMIT", "Program range failed"),
            )),
            2 => Ok(Response::success("different-response", Value::Null)),
            _ => Ok(Response::success(&request.request_id, Value::Null)),
        };
        reply(response);
        app.receive(&ctx);
        assert!(app.request_idle() && app.error.is_none() && !app.projects.stale);
        assert_eq!(app.status, status);
    }

    let (request, reply) = dispatch(&mut app);
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new("RESOURCE_LIMIT", "Program range failed"),
    )));
    app.receive(&ctx);
    assert!(app.request_idle() && !app.projects.stale);
    assert_eq!(
        app.error.as_deref(),
        Some("RESOURCE_LIMIT: Program range failed")
    );

    let (_, reply) = dispatch(&mut app);
    reply(Err("Program transport failed".into()));
    app.receive(&ctx);
    assert!(!app.waiting && app.pending.is_some());
    assert_eq!(app.error.as_deref(), Some("Program transport failed"));
    app.set_program_resolution(ProgramPreviewResolution::Hd720p);
    assert!(app.request_idle() && app.error.is_none());
}
