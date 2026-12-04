//! Resolve timeline, project and editor commands.
use super::*;
use nw_domain::media::{InterchangeGrid, capture_interchange_track};

impl Service {
    pub(in crate::runtime) fn project_commands(
        self: &Arc<Self>,
        input: DispatchInput<'_>,
    ) -> Result<Response> {
        let DispatchInput {
            context,
            request,
            cancellation,
            guard,
            policy,
            now,
            runtime,
            params,
        } = input;
        let result = match request.command.id.as_str() {
            "timeline.render" => return self.media_review(&context, &request, &cancellation),
            nw_domain::projects::mix_peak::COMMAND => {
                drop(guard);
                value(&self.project_mix_peak(
                    &context,
                    &request,
                    &commands::parse(params)?,
                    &cancellation,
                )?)?
            }
            "timeline.render_mixed" => {
                drop(guard);
                let (plan, _) = self.prepare_mixed_review(
                    &context,
                    &request,
                    &commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, plan).bounded());
            }
            "interchange.edl.export"
            | "interchange.otio.export"
            | "interchange.fcp7.export"
            | "interchange.fcpxml.export"
            | "interchange.aaf.export"
            | "interchange.omf.export" => {
                let input: nw_domain::interchange::EdlInput = commands::parse(params)?;
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Interchange export requires a project context",
                    )
                })?;
                let read = self.read_project(&context, &project.id, ObjectAction::Read)?;
                let grid = if matches!(
                    request.command.id.as_str(),
                    "interchange.otio.export"
                        | "interchange.fcp7.export"
                        | "interchange.fcpxml.export"
                ) {
                    InterchangeGrid::SelectedPicture
                } else {
                    InterchangeGrid::Mixed
                };
                let capture = capture_interchange_track(
                    &read,
                    &input.sequence_id,
                    input.revision,
                    input.range,
                    &input.track_id,
                    grid,
                )?;
                drop(read);
                match request.command.id.as_str() {
                    "interchange.edl.export" => value(&nw_domain::interchange::export_cmx3600(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.fcp7.export" => value(&nw_domain::interchange::fcp7::export(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.fcpxml.export" => value(&nw_domain::interchange::fcpxml::export(
                        &capture,
                        &input.track_id,
                    )?)?,
                    "interchange.aaf.export" | "interchange.omf.export" => {
                        let format = if request.command.id == "interchange.aaf.export" {
                            binary_interchange::Format::Aaf
                        } else {
                            binary_interchange::Format::Omf
                        };
                        value(&self.export_binary_track(
                            &context,
                            &request.command.id,
                            format,
                            &capture,
                            &input.track_id,
                            &cancellation,
                        )?)?
                    }
                    _ => value(&nw_domain::interchange::export_otio(
                        &capture,
                        &input.track_id,
                    )?)?,
                }
            }
            "timeline.preview_frame" => {
                drop(guard);
                let frame = self.timeline_frame(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::preview::FRAME_EXPORT_COMMAND => {
                drop(guard);
                let frame = self.export_timeline_frame(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::gif_export::COMMAND => {
                drop(guard);
                let gif = self.export_timeline_gif(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&gif)?).bounded());
            }
            nw_domain::scopes::COMMAND => {
                drop(guard);
                let frame = self.timeline_scope(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::scopes::STATISTICS_COMMAND => {
                drop(guard);
                let result = self.timeline_signal_statistics(
                    &context,
                    &request,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&result)?).bounded());
            }
            nw_domain::preview::PROGRAM_SEGMENT_COMMAND => {
                drop(guard);
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Program preview requires a project context",
                    )
                })?;
                let segment = self.prepare_browser_program_segment(
                    &context,
                    &project.id,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&segment)?).bounded());
            }
            nw_domain::preview::PROGRAM_PLAYBACK_COMMAND => {
                let project = request.project.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "VALIDATION_ERROR",
                        "Program playback requires a project context",
                    )
                })?;
                value(&self.browser_playback_manifest(
                    &context,
                    &project.id,
                    commands::parse(params)?,
                )?)?
            }
            nw_domain::projects::source_availability::COMMAND => {
                drop(guard);
                let report = self.scan_project_source_availability(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::projects::source_timecode::COMMAND => value(
                &self.project_source_timecode(&context, &request, commands::parse(params)?)?,
            )?,
            nw_domain::projects::frame_match::COMMAND => {
                drop(guard);
                let found = self.project_match_frame(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&found)?).bounded());
            }
            nw_domain::projects::reverse_match::COMMAND => {
                drop(guard);
                let found = self.project_reverse_match(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&found)?).bounded());
            }
            nw_domain::projects::through_edits::COMMAND => {
                drop(guard);
                return self.project_through_edits(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                );
            }
            nw_domain::projects::marker_csv::COMMAND => {
                let export =
                    self.export_project_markers(&context, &request, commands::parse(params)?)?;
                return Ok(Response::success(&request.request_id, value(&export)?).bounded());
            }
            nw_domain::projects::marker_navigation::COMMAND => {
                use nw_domain::projects::marker_navigation::{Input, Neighbor};
                let input: Input = commands::parse(params)?;
                let project = request.project.as_ref().ok_or_else(|| {
                    nw_domain::projects::invalid("Marker navigation requires a project context")
                })?;
                let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command(&request.command.id))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Marker navigation permission changed",
                    ));
                }
                let read = self.read_project(&context, &project.id, ObjectAction::Read)?;
                if read.header().revision != input.revision {
                    return Err(DomainError::new(
                        "STALE_REVISION",
                        "The marker navigation project revision changed",
                    ));
                }
                let (frame_rate, marker) =
                    read.neighboring_marker(&input.sequence_id, input.at, input.direction)?;
                let found = Neighbor {
                    project_id: read.header().id.clone(),
                    selection: input,
                    frame_rate,
                    marker,
                };
                return Ok(Response::success(&request.request_id, value(&found)?).bounded());
            }
            nw_domain::projects::gap_navigation::COMMAND => {
                drop(guard);
                let found = self.navigate_project_gap(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&found)?).bounded());
            }
            "markers.wave_projection" => {
                drop(guard);
                return self.wave_marker_projection(
                    &context,
                    &request,
                    commands::parse(params)?,
                    &cancellation,
                );
            }
            nw_domain::viewport::OPEN
            | nw_domain::viewport::INSPECT
            | nw_domain::viewport::ATTACH
            | nw_domain::viewport::DETACH
            | nw_domain::viewport::PAGE
            | nw_domain::viewport::TRACK_HEIGHTS => {
                let _mutation = self.mutation.lock().map_err(|_| lock_error())?;
                return self.viewport_command(&context, &request, params, &cancellation);
            }
            nw_domain::projects::asset_presets::LIST => {
                let _: Empty = commands::parse(params)?;
                value(&self.read_asset_presets(&context)?)?
            }
            nw_domain::projects::asset_presets::SAVE
            | nw_domain::projects::asset_presets::RENAME
            | nw_domain::projects::asset_presets::REMOVE => {
                return self.change_asset_preset(&context, &request, params);
            }
            nw_domain::shortcuts::INSPECT | nw_domain::shortcuts::UPDATE => {
                use nw_domain::{projects::Revision, shortcuts};
                let key = named("shortcut-map", &context.principal)?;
                let (revision, current): (Revision, shortcuts::Keymap) = self
                    .store
                    .get(&key)?
                    .unwrap_or((Revision(0), shortcuts::Keymap::default()));
                if request.command.id == shortcuts::INSPECT {
                    let _: Empty = commands::parse(params)?;
                    value(&shortcuts::View::new(revision, current))?
                } else {
                    let input: shortcuts::Update = commands::parse(params)?;
                    if input.expected_revision != revision {
                        return Err(DomainError::new(
                            "STALE_REVISION",
                            "Shortcut settings changed; reload before saving",
                        ));
                    }
                    input.keymap.validate()?;
                    let next = if input.keymap == current {
                        revision
                    } else {
                        revision.next()?
                    };
                    let result = shortcuts::View::new(next, input.keymap);
                    return self.store.commit_with_clock(
                        &context.principal,
                        &request,
                        || self.clock.now(),
                        value(&result)?,
                        &[(key, value(&(next, &result.keymap))?)],
                    );
                }
            }
            nw_domain::events::LIST => value(&self.list_presentation_events(
                &context,
                commands::parse(params)?,
                policy.as_ref(),
            )?)?,
            nw_domain::events::CLEAR => {
                let _mutation = self.mutation.lock().map_err(|_| lock_error())?;
                let current = self.policy(&context)?;
                if current
                    .as_ref()
                    .is_some_and(|policy| !policy.allows_command(nw_domain::events::CLEAR))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The current profile does not admit clearing events",
                    ));
                }
                value(&self.clear_presentation_events(
                    &context,
                    commands::parse(params)?,
                    current.as_ref(),
                )?)?
            }
            "projects.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Projects,
                &cancellation,
            )?,
            nw_domain::projects::package_plan::COMMAND => value(&self.project_package_preview(
                &context,
                &request,
                commands::parse(params)?,
                &cancellation,
            )?)?,
            nw_domain::projects::captions::EXPORT | nw_domain::projects::captions::EXPORT_VTT => {
                value(&self.project_captions(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::notes::GET => {
                value(&self.project_note(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::asset_log::INSPECT => {
                value(&self.project_asset_log(&context, &request, commands::parse(params)?)?)?
            }
            nw_domain::projects::clipboard::COPY => {
                let project = request.project.as_ref().ok_or_else(|| {
                    nw_domain::projects::invalid("Clipboard query requires a project")
                })?;
                let read = self.read_project(&context, &project.id, ObjectAction::Read)?;
                value(&nw_domain::projects::edit::capture_clipboard(
                    &read,
                    commands::parse(params)?,
                )?)?
            }
            nw_domain::projects::relink::REVIEW => value(&self.project_relink_review(
                &context,
                &request,
                commands::parse(params)?,
                &cancellation,
            )?)?,
            "projects.create"
            | "projects.inspect"
            | nw_domain::projects::asset_query::COMMAND
            | "sequences.create"
            | nw_domain::projects::subsequence::COMMAND
            | "bins.add"
            | nw_domain::projects::BIN_UPDATE
            | nw_domain::projects::clip_rename::COMMAND
            | "sequences.inspect"
            | "clips.place"
            | "clips.place_patched"
            | nw_domain::projects::import_place::COMMAND
            | "clips.move"
            | nw_domain::projects::clipboard::DUPLICATE
            | "clips.link"
            | "clips.unlink"
            | "clips.split"
            | nw_domain::projects::add_edit::COMMAND
            | "clips.join_through_edit"
            | nw_domain::projects::through_edits::JOIN
            | "clips.trim"
            | "clips.slip"
            | "clips.roll"
            | "clips.slide"
            | "clips.set_locked"
            | nw_domain::projects::clip_participation::COMMAND
            | "clips.remove"
            | "tracks.set_enabled"
            | "tracks.set_locked"
            | nw_domain::projects::track_remove::COMMAND
            | "markers.place"
            | nw_domain::projects::MARKER_UPDATE
            | "markers.remove"
            | nw_domain::projects::notes::UPDATE
            | nw_domain::projects::asset_log::UPDATE
            | nw_domain::projects::asset_labels::UPDATE
            | nw_domain::projects::source_timecode::UPDATE
            | nw_domain::projects::relink::APPLY
            | nw_domain::projects::captions::UPDATE
            | nw_domain::projects::captions::SPLIT
            | nw_domain::projects::captions::RETIME
            | nw_domain::projects::captions::MERGE
            | nw_domain::projects::captions::REMOVE
            | nw_domain::projects::captions::ADD
            | nw_domain::projects::captions::MOVE
            | nw_domain::scene_analysis::APPLY_COMMAND
            | nw_domain::scene_analysis::PLACE_COMMAND
            | "timeline.remove_gap"
            | "mixer.set_track_gain"
            | nw_domain::projects::clip_gain::COMMAND
            | nw_domain::projects::clipboard::APPLY_PICTURE_ATTRIBUTES
            | "effects.add"
            | "effects.update"
            | "effects.remove"
            | nw_domain::projects::transitions::ADD
            | nw_domain::projects::transitions::REMOVE
            | "interchange.edl.import"
            | "interchange.otio.import"
            | "interchange.fcp7.import"
            | "interchange.fcpxml.import"
            | "interchange.aaf.import"
            | "interchange.omf.import"
            | "history.undo"
            | "history.redo" => {
                drop(guard);
                return self.project_command(&context, &request, &cancellation);
            }
            _ => {
                return self.session_tools(DispatchInput {
                    context,
                    request,
                    cancellation,
                    guard,
                    policy,
                    now,
                    runtime,
                    params,
                });
            }
        };
        Ok(Response::success(&request.request_id, result))
    }
}
