//! Route one revisioned project write through reviewed admission and acceptance.
use super::*;

impl Service {
    pub(in crate::runtime) fn project_command(
        self: &Arc<Self>,
        context: &Context,
        request: &Request,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        if matches!(
            request.command.id.as_str(),
            "projects.inspect" | "sequences.inspect" | asset_query::COMMAND
        ) {
            return self.project_query(context, request, cancel);
        }
        // Dispatch released its acceptance mutex. Every attempt checks replay again before IDs/preflight.
        let initial_guard = self.mutation.lock().map_err(|_| lock_error())?;
        if let Some(replay) = self.refresh_acceptance(context, request, cancel, &initial_guard)? {
            return Ok(replay);
        }
        if request.command.id == "projects.create" {
            let input: CreateInput = commands::parse(request.params.clone())?;
            label(&input.name)?;
            let project = ProjectId::parse(Uuid::new_v4().to_string())?;
            let root = EntityId::parse(Uuid::new_v4().to_string())?;
            let lease = nw_platform::project_lease::ProjectWriterLease::acquire(&project)?;
            let header = ProjectHeader {
                envelope_version: 1,
                schema_major: 1,
                id: project.clone(),
                creator: context.principal.clone(),
                name: input.name,
                revision: Revision(0),
                root_bin_id: root.clone(),
                entity_count: 0,
                sequence_count: 0,
                history_root: format!("project-history/{project}"),
                materialized_revision: Revision(0),
                change_digest: String::new(),
                compatibility: "supported".into(),
                extensions: BTreeMap::new(),
            };
            let root_entity = EntityEnvelope::new(
                &project,
                root.clone(),
                "bin",
                None,
                "Root".into(),
                &Bin {
                    member_count: 0,
                    locked: false,
                },
            )?;
            let prepared = ProjectCommit {
                header,
                expected_header: None,
                patch: ProjectPatch {
                    changes: vec![EntityChange {
                        id: root,
                        before: None,
                        after: Some(root_entity.bytes()?),
                    }],
                },
                operation_id: OperationId::parse(Uuid::new_v4().to_string())?,
                history_action: HistoryAction::Normal,
                created: json!({}),
                expected_records: Vec::new(),
            };
            self.project_snapshot_pressure(MAX_PATCH_BYTES)?;
            if cancel.is_cancelled() {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Project creation cancelled before acceptance",
                ));
            }
            self.advance_program_project_generation(&initial_guard)?;
            let response = self.store.commit_project_with_clock(
                &context.principal,
                request,
                prepared,
                || self.clock.now(),
            )?;
            self.project_writers
                .lock()
                .map_err(|_| lock_error())?
                .insert(project.to_string(), lease);
            tracing::info!(target: crate::runtime::projects::LOG_TARGET, event="project.created", request_id=%request.request_id, project_id=%project, revision="0", receipt_id=?response.receipt_id, "Project creation committed");
            return Ok(response);
        }
        let reference = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Project context required"))?;
        let read = self.read_project(context, &reference.id, ObjectAction::Edit)?;
        if request.command.id == domain::clipboard::APPLY_PICTURE_ATTRIBUTES {
            self.read_project(context, &reference.id, ObjectAction::Read)?;
        }
        let expected = Revision::parse(
            reference
                .expected_revision
                .as_deref()
                .ok_or_else(|| domain::invalid("Expected revision required"))?,
        )?;
        if read.header().revision != expected {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Expected revision differs from committed project",
            ));
        }
        read.header().writable()?;
        let fresh_lease = if self
            .project_writers
            .lock()
            .map_err(|_| lock_error())?
            .contains_key(&reference.id)
        {
            None
        } else {
            Some(nw_platform::project_lease::ProjectWriterLease::acquire(
                &read.header().id,
            )?)
        };
        drop(read);
        drop(initial_guard);
        // Expensive source reads own held file handles, never a long-lived database transaction.
        // Preserve preparation errors until replay is rechecked under the acceptance mutex.
        let preparation = (|| -> Result<_> {
            let mut held = Vec::new();
            let mut imported = None;
            let source_permit = if matches!(
                request.command.id.as_str(),
                "clips.place"
                    | domain::relink::APPLY
                    | domain::import_place::COMMAND
                    | "clips.place_patched"
                    | "clips.slip"
                    | "clips.roll"
                    | "clips.slide"
                    | nw_domain::scene_analysis::APPLY_COMMAND
                    | nw_domain::scene_analysis::PLACE_COMMAND
                    | "interchange.edl.import"
                    | "interchange.otio.import"
                    | "interchange.fcp7.import"
                    | "interchange.fcpxml.import"
                    | "interchange.aaf.import"
                    | "interchange.omf.import"
            ) {
                Some(
                    self.batch_preflights
                        .clone()
                        .try_acquire_owned()
                        .map_err(|_| {
                            domain::limit("Source preflight capacity is busy; retry this request")
                        })?,
                )
            } else {
                None
            };
            let history_command =
                ["history.undo", "history.redo"].contains(&request.command.id.as_str());
            let intent = if history_command {
                let _: Empty = commands::parse(request.params.clone())?;
                None
            } else {
                Some(match request.command.id.as_str() {
                    "bins.add" => {
                        ProjectEditIntent::CreateBin(commands::parse(request.params.clone())?)
                    }
                    domain::BIN_UPDATE => {
                        ProjectEditIntent::RenameBin(commands::parse(request.params.clone())?)
                    }
                    domain::clip_rename::COMMAND => {
                        ProjectEditIntent::RenameClip(commands::parse(request.params.clone())?)
                    }
                    captions::UPDATE => {
                        ProjectEditIntent::UpdateCaptions(commands::parse(request.params.clone())?)
                    }
                    captions::SPLIT => {
                        ProjectEditIntent::SplitCaption(commands::parse(request.params.clone())?)
                    }
                    captions::RETIME => {
                        ProjectEditIntent::RetimeCaption(commands::parse(request.params.clone())?)
                    }
                    captions::MERGE => {
                        ProjectEditIntent::MergeCaptions(commands::parse(request.params.clone())?)
                    }
                    captions::REMOVE => {
                        ProjectEditIntent::RemoveCaptions(commands::parse(request.params.clone())?)
                    }
                    captions::ADD => {
                        ProjectEditIntent::AddCaption(commands::parse(request.params.clone())?)
                    }
                    captions::MOVE => {
                        ProjectEditIntent::MoveCaptions(commands::parse(request.params.clone())?)
                    }
                    notes::UPDATE => {
                        ProjectEditIntent::UpdateNotes(commands::parse(request.params.clone())?)
                    }
                    domain::source_timecode::UPDATE => ProjectEditIntent::UpdateSourceTimecode(
                        commands::parse(request.params.clone())?,
                    ),
                    asset_labels::UPDATE => ProjectEditIntent::UpdateAssetLabels(commands::parse(
                        request.params.clone(),
                    )?),
                    asset_log::UPDATE => {
                        ProjectEditIntent::UpdateAssetLog(commands::parse(request.params.clone())?)
                    }
                    domain::relink::APPLY => {
                        let input: domain::relink::ApplyInput =
                            commands::parse(request.params.clone())?;
                        input.validate()?;
                        let review = domain::relink::ReviewInput {
                            source_id: input.source_id.clone(),
                            candidate_asset_id: input.candidate_asset_id.clone(),
                            revision: expected,
                        };
                        let (binding, source) = self.relink_candidate(
                            context,
                            &reference.id,
                            ObjectAction::Edit,
                            &review,
                            cancel,
                        )?;
                        let record_hash = source.record_hash.clone();
                        held.push(source);
                        ProjectEditIntent::Relink(input, binding, record_hash)
                    }
                    "sequences.create" => {
                        ProjectEditIntent::Sequence(commands::parse(request.params.clone())?)
                    }
                    domain::subsequence::COMMAND => ProjectEditIntent::ExtractSubsequence(
                        commands::parse(request.params.clone())?,
                    ),
                    "clips.place" => {
                        let input: PlaceInput = commands::parse(request.params.clone())?;
                        let mut source = match &input.source {
                            PlaceSource::SolidColor { rgba, duration } => {
                                SourceBinding::SolidColor {
                                    rgba: *rgba,
                                    duration: *duration,
                                }
                            }
                            PlaceSource::Registered {
                                asset_id,
                                stream_index,
                            } => {
                                let (source, source_held) = self.registered_project_source(
                                    context,
                                    asset_id,
                                    *stream_index,
                                    cancel,
                                )?;
                                held.push(source_held);
                                source
                            }
                        };
                        if let Some(held_source) = held.last() {
                            validate_declared_source_extent(
                                &held_source.asset,
                                &input.source_range,
                                &input.source,
                                input.source_clock,
                            )?;
                            record_placement_clock(
                                &mut source,
                                &held_source.asset,
                                &input.source_range,
                                input.source_clock,
                            )?;
                        } else if input.source_clock.is_some() {
                            return Err(domain::invalid(
                                "An asset-relative source clock requires registered media",
                            ));
                        }
                        ProjectEditIntent::Place(Box::new(input), source)
                    }
                    domain::import_place::COMMAND => {
                        let (intent, media) = self.prepare_project_import(
                            context,
                            commands::parse(request.params.clone())?,
                            cancel,
                        )?;
                        imported = Some(media);
                        intent
                    }
                    "clips.place_patched" => {
                        let input: PlacePatchedInput = commands::parse(request.params.clone())?;
                        input.validate()?;
                        let (first, source) = self.registered_project_source(
                            context,
                            &input.asset_id,
                            input.patches[0].stream_index,
                            cancel,
                        )?;
                        let mut bindings = Vec::with_capacity(input.patches.len());
                        for (index, patch) in input.patches.iter().enumerate() {
                            if cancel.is_cancelled() {
                                return Err(DomainError::new(
                                    "CANCELLED",
                                    "Source patch preparation cancelled",
                                ));
                            }
                            validate_asset_relative_place_window(
                                &source.asset,
                                patch.stream_index,
                                &patch.source_range,
                            )?;
                            let mut binding = if index == 0 {
                                first.clone()
                            } else {
                                registered_binding(&source.asset, patch.stream_index)?
                            };
                            record_placement_clock(
                                &mut binding,
                                &source.asset,
                                &patch.source_range,
                                Some(PlaceSourceClock::AssetRelative),
                            )?;
                            bindings.push(binding);
                        }
                        held.push(source);
                        ProjectEditIntent::PlacePatched(input, bindings)
                    }
                    "interchange.edl.import"
                    | "interchange.otio.import"
                    | "interchange.fcp7.import"
                    | "interchange.fcpxml.import"
                    | "interchange.aaf.import"
                    | "interchange.omf.import" => {
                        use nw_domain::interchange::{self, BinaryTrackImport, CutTrack};
                        let params = request.params.clone();
                        let command = request.command.id.as_str();
                        let (target, document_sha256, cuts) = if command == "interchange.edl.import"
                        {
                            let import = interchange::parse_cmx3600(commands::parse(params)?)?;
                            (
                                CutTrack::Edl(import.frames_per_second),
                                import.document_sha256,
                                import.cuts,
                            )
                        } else {
                            let (import, mismatch) = match command {
                                "interchange.fcp7.import" => (
                                    interchange::fcp7::import(commands::parse(params)?)?,
                                    "FCP7_TRACK_MISMATCH",
                                ),
                                "interchange.fcpxml.import" => (
                                    interchange::fcpxml::import(commands::parse(params)?)?,
                                    "FCPXML_TRACK_MISMATCH",
                                ),
                                "interchange.aaf.import" | "interchange.omf.import" => {
                                    let (format, mismatch) = if command == "interchange.aaf.import"
                                    {
                                        (binary_interchange::Format::Aaf, "AAF_TRACK_MISMATCH")
                                    } else {
                                        (binary_interchange::Format::Omf, "OMF_TRACK_MISMATCH")
                                    };
                                    let input: BinaryTrackImport = commands::parse(params)?;
                                    let bytes = interchange::decode_binary_document(
                                        &input.document_base64,
                                        interchange::MAX_BINARY_IMPORT_BYTES,
                                    )?;
                                    let import = binary_interchange::import(
                                        format,
                                        &bytes,
                                        &input.sequence_id,
                                        &input.track_id,
                                        input.start,
                                        &input.sources,
                                    )?;
                                    (import, mismatch)
                                }
                                _ => (
                                    interchange::parse_otio(commands::parse(params)?)?,
                                    "OTIO_TRACK_MISMATCH",
                                ),
                            };
                            (
                                CutTrack::Exact {
                                    kind: import.kind,
                                    range: import.range,
                                    mismatch,
                                },
                                import.document_sha256,
                                import.cuts,
                            )
                        };
                        let mut bindings = BTreeMap::new();
                        let mut placements = Vec::with_capacity(cuts.len());
                        for (input, expected_sha256) in cuts {
                            let source = match &input.source {
                                PlaceSource::SolidColor { rgba, duration } => {
                                    SourceBinding::SolidColor {
                                        rgba: *rgba,
                                        duration: *duration,
                                    }
                                }
                                PlaceSource::Registered {
                                    asset_id,
                                    stream_index,
                                } => {
                                    let key = (asset_id.as_str(), *stream_index);
                                    let (binding, held_index) =
                                        match bindings.entry((key.0.to_owned(), key.1)) {
                                            std::collections::btree_map::Entry::Occupied(entry) => {
                                                entry.into_mut()
                                            }
                                            std::collections::btree_map::Entry::Vacant(entry) => {
                                                let (binding, source) = self
                                                    .registered_project_source(
                                                        context, key.0, key.1, cancel,
                                                    )?;
                                                let index = held.len();
                                                held.push(source);
                                                entry.insert((binding, index))
                                            }
                                        };
                                    let asset = &held[*held_index].asset;
                                    if expected_sha256.as_deref()
                                        != Some(asset.identity.sha256.as_str())
                                    {
                                        return Err(DomainError::new(
                                            "SOURCE_CHANGED",
                                            "Interchange source digest differs from the registered media",
                                        ));
                                    }
                                    validate_declared_source_extent(
                                        asset,
                                        &input.source_range,
                                        &input.source,
                                        input.source_clock,
                                    )?;
                                    let mut binding = binding.clone();
                                    record_placement_clock(
                                        &mut binding,
                                        asset,
                                        &input.source_range,
                                        input.source_clock,
                                    )?;
                                    binding
                                }
                            };
                            placements.push((input, source));
                        }
                        ProjectEditIntent::ImportCuts {
                            target,
                            document_sha256,
                            placements,
                        }
                    }
                    "clips.move" => {
                        ProjectEditIntent::Move(commands::parse(request.params.clone())?)
                    }
                    domain::clipboard::DUPLICATE => {
                        ProjectEditIntent::Duplicate(commands::parse(request.params.clone())?)
                    }
                    "markers.place" => {
                        ProjectEditIntent::Marker(commands::parse(request.params.clone())?)
                    }
                    MARKER_UPDATE => {
                        ProjectEditIntent::UpdateMarker(commands::parse(request.params.clone())?)
                    }
                    "markers.remove" => {
                        ProjectEditIntent::RemoveMarker(commands::parse(request.params.clone())?)
                    }
                    "clips.link" => {
                        ProjectEditIntent::Link(commands::parse(request.params.clone())?)
                    }
                    "clips.unlink" => {
                        ProjectEditIntent::Unlink(commands::parse(request.params.clone())?)
                    }
                    "clips.split" => {
                        ProjectEditIntent::Split(commands::parse(request.params.clone())?)
                    }
                    domain::add_edit::COMMAND => {
                        ProjectEditIntent::AddEdit(commands::parse(request.params.clone())?)
                    }
                    nw_domain::scene_analysis::APPLY_COMMAND => {
                        let (intent, source) = self.prepare_scene_edit(
                            context,
                            reference,
                            expected,
                            commands::parse(request.params.clone())?,
                            cancel,
                        )?;
                        held.push(source);
                        intent
                    }
                    nw_domain::scene_analysis::PLACE_COMMAND => {
                        let input = commands::parse(request.params.clone())?;
                        held.push(
                            self.prepare_scene_subclip(
                                context, reference, expected, &input, cancel,
                            )?,
                        );
                        ProjectEditIntent::PlaceSceneSubclip(input)
                    }
                    "clips.join_through_edit" => {
                        ProjectEditIntent::JoinThroughEdit(commands::parse(request.params.clone())?)
                    }
                    domain::through_edits::JOIN => ProjectEditIntent::JoinThroughEdits(
                        commands::parse(request.params.clone())?,
                    ),
                    "clips.trim" => {
                        ProjectEditIntent::Trim(commands::parse(request.params.clone())?)
                    }
                    "clips.slip" => {
                        ProjectEditIntent::Slip(commands::parse(request.params.clone())?)
                    }
                    "clips.roll" => {
                        ProjectEditIntent::Roll(commands::parse(request.params.clone())?)
                    }
                    "clips.slide" => {
                        ProjectEditIntent::Slide(commands::parse(request.params.clone())?)
                    }
                    domain::clip_participation::COMMAND => {
                        ProjectEditIntent::UpdateClip(commands::parse(request.params.clone())?)
                    }
                    "clips.set_locked" => {
                        ProjectEditIntent::SetClipLocked(commands::parse(request.params.clone())?)
                    }
                    "timeline.remove_gap" => {
                        ProjectEditIntent::RemoveGap(commands::parse(request.params.clone())?)
                    }
                    "mixer.set_track_gain" => {
                        ProjectEditIntent::SetTrackGain(commands::parse(request.params.clone())?)
                    }
                    domain::clip_gain::COMMAND => {
                        ProjectEditIntent::SetClipGain(commands::parse(request.params.clone())?)
                    }
                    domain::clipboard::APPLY_PICTURE_ATTRIBUTES => {
                        ProjectEditIntent::ApplyPictureAttributes(commands::parse(
                            request.params.clone(),
                        )?)
                    }
                    "effects.add" => {
                        ProjectEditIntent::AddEffect(commands::parse(request.params.clone())?)
                    }
                    "effects.update" => {
                        ProjectEditIntent::UpdateEffect(commands::parse(request.params.clone())?)
                    }
                    "effects.remove" => {
                        ProjectEditIntent::RemoveEffect(commands::parse(request.params.clone())?)
                    }
                    nw_domain::projects::transitions::ADD => {
                        ProjectEditIntent::AddDip(commands::parse(request.params.clone())?)
                    }
                    nw_domain::projects::transitions::REMOVE => {
                        ProjectEditIntent::RemoveDip(commands::parse(request.params.clone())?)
                    }
                    domain::track_remove::COMMAND => {
                        ProjectEditIntent::RemoveTrack(commands::parse(request.params.clone())?)
                    }
                    "tracks.set_locked" => {
                        ProjectEditIntent::SetTrackLocked(commands::parse(request.params.clone())?)
                    }
                    "tracks.set_enabled" => {
                        ProjectEditIntent::SetTrackEnabled(commands::parse(request.params.clone())?)
                    }
                    "clips.remove" => {
                        ProjectEditIntent::Remove(commands::parse(request.params.clone())?)
                    }
                    _ => {
                        return Err(DomainError::new(
                            "UNKNOWN_COMMAND",
                            "No project edit handler",
                        ));
                    }
                })
            };
            let read = self.read_project(context, &reference.id, ObjectAction::Edit)?;
            if read.header().revision != expected {
                return Err(DomainError::new(
                    "STALE_REVISION",
                    "Project changed during source preparation",
                ));
            }
            let (patch, mut created, history_action) = if let Some(intent) = intent {
                let id_budget = match &intent {
                    ProjectEditIntent::Unlink(_)
                    | ProjectEditIntent::UpdateNotes(_)
                    | ProjectEditIntent::UpdateCaptions(_)
                    | ProjectEditIntent::SplitCaption(_)
                    | ProjectEditIntent::RetimeCaption(_)
                    | ProjectEditIntent::MergeCaptions(_)
                    | ProjectEditIntent::RemoveCaptions(_)
                    | ProjectEditIntent::AddCaption(_)
                    | ProjectEditIntent::MoveCaptions(_)
                    | ProjectEditIntent::UpdateAssetLog(_)
                    | ProjectEditIntent::UpdateAssetLabels(_)
                    | ProjectEditIntent::UpdateSourceTimecode(_)
                    | ProjectEditIntent::Relink(..)
                    | ProjectEditIntent::SetClipLocked(_)
                    | ProjectEditIntent::UpdateClip(_)
                    | ProjectEditIntent::Trim(_)
                    | ProjectEditIntent::JoinThroughEdit(_)
                    | ProjectEditIntent::JoinThroughEdits(_)
                    | ProjectEditIntent::Slip(_)
                    | ProjectEditIntent::Roll(_)
                    | ProjectEditIntent::Slide(_)
                    | ProjectEditIntent::RemoveGap(_)
                    | ProjectEditIntent::SetTrackGain(_)
                    | ProjectEditIntent::SetClipGain(_)
                    | ProjectEditIntent::UpdateEffect(_)
                    | ProjectEditIntent::RemoveEffect(_)
                    | ProjectEditIntent::RemoveDip(_)
                    | ProjectEditIntent::SetTrackEnabled(_)
                    | ProjectEditIntent::RemoveTrack(_)
                    | ProjectEditIntent::SetTrackLocked(_) => 0,
                    ProjectEditIntent::Link(_)
                    | ProjectEditIntent::CreateBin(_)
                    | ProjectEditIntent::AddEffect(_)
                    | ProjectEditIntent::AddDip(_) => 1,
                    ProjectEditIntent::ApplyPictureAttributes(input) => {
                        input.effect_ids.len().min(domain::effects::MAX_EFFECTS)
                    }
                    ProjectEditIntent::ImportCuts { placements, .. } => placements.len() * 3,
                    ProjectEditIntent::PlaceSceneSubclip(_) => 2,
                    ProjectEditIntent::Place(..) => 3,
                    _ => MAX_CHANGES * 2,
                };
                let ids = (0..id_budget)
                    .map(|_| EntityId::parse(Uuid::new_v4().to_string()))
                    .collect::<Result<VecDeque<_>>>()?;
                let resolved = resolve_edit(&read, intent, AllocatedIds(ids))?;
                (resolved.forward, resolved.created, HistoryAction::Normal)
            } else {
                let history = read.history()?;
                let undo = request.command.id == "history.undo";
                let entry = if undo {
                    history.undo.last()
                } else {
                    history.redo.last()
                }
                .ok_or_else(|| {
                    DomainError::new(
                        if undo {
                            "NOTHING_TO_UNDO"
                        } else {
                            "NOTHING_TO_REDO"
                        },
                        "No retained operation on this history stack",
                    )
                })?;
                let stored = read.patch(&entry.id)?;
                let patch = if undo { stored.inverse } else { stored.forward };
                patch.validate()?;
                check_compatibility(&read, &patch)?;
                validate_patch_clips(&read, &patch)?;
                (
                    patch,
                    json!({}),
                    if undo {
                        HistoryAction::Undo(entry.id.clone())
                    } else {
                        HistoryAction::Redo(entry.id.clone())
                    },
                )
            };
            let header = read.header().clone();
            let expected_header = Some(read.header_raw().to_owned());
            let source_checks = if matches!(
                request.command.id.as_str(),
                "clips.slip" | "clips.roll" | "clips.slide"
            ) {
                source_window_checks(&read, &patch)?
            } else {
                Vec::new()
            };
            drop(read);
            if !source_checks.is_empty() {
                held = self.prepare_window_sources(context, source_checks, cancel)?;
            }
            if let Some(media) = &imported {
                created["asset_id"] = json!(media.asset.id);
            }
            let prepared = ProjectCommit {
                header,
                expected_header,
                patch,
                operation_id: OperationId::parse(Uuid::new_v4().to_string())?,
                history_action,
                created,
                expected_records: held
                    .iter()
                    .map(|source| {
                        (
                            format!("asset/{}", source.asset.id),
                            source.record_hash.clone(),
                        )
                    })
                    .collect(),
            };
            Ok((prepared, held, source_permit, imported))
        })();
        let guard = self.mutation.lock().map_err(|_| lock_error())?;
        if let Some(replay) = self.refresh_acceptance(context, request, cancel, &guard)? {
            return Ok(replay);
        }
        let (mut prepared, held, _source_permit, imported) = preparation?;
        let current = self.read_project(context, &reference.id, ObjectAction::Edit)?;
        if request.command.id == domain::clipboard::APPLY_PICTURE_ATTRIBUTES {
            self.read_project(context, &reference.id, ObjectAction::Read)?;
        }
        if current.header().revision != expected {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project changed during preparation",
            ));
        }
        if request.command.id == domain::source_timecode::UPDATE {
            let input = commands::parse(request.params.clone())?;
            prepared
                .expected_records
                .push(self.authorize_timecode_update(context, &current, &input)?);
        }
        drop(current);
        if let Some(media) = &imported {
            self.revalidate_project_import(context, media)?;
        }
        if request.command.id == asset_log::UPDATE {
            let input: asset_log::UpdateInput = commands::parse(request.params.clone())?;
            prepared
                .expected_records
                .push(self.authorized_logging_asset(context, &input.asset_id)?);
        }
        for source in &held {
            self.object(context, &source.asset.id, &source.asset.creator)?;
            self.root_authority(context, Path::new(&source.asset.identity.path), false)?;
            if self.path(context, Path::new(&source.asset.identity.path), false)?
                != Path::new(&source.asset.identity.path)
            {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source path changed during preparation",
                ));
            }
            source.stamp.revalidate()?;
        }
        self.project_snapshot_pressure(
            serde_json::to_vec(&prepared.patch)
                .map_err(|e| domain::invalid(e.to_string()))?
                .len(),
        )?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Project edit cancelled before acceptance",
            ));
        }
        self.advance_program_project_generation(&guard)?;
        let response = if let Some(media) = imported {
            self.store.commit_import_and_place_with_clock(
                &context.principal,
                request,
                prepared,
                media.asset,
                || self.clock.now(),
            )?
        } else {
            self.store
                .commit_project_with_clock(&context.principal, request, prepared, || {
                    self.clock.now()
                })?
        };
        if let Some(lease) = fresh_lease {
            self.project_writers
                .lock()
                .map_err(|_| lock_error())?
                .insert(reference.id.clone(), lease);
        }
        if let Some(result) = &response.result {
            let canonical_subsequence_sha256 = (request.command.id == domain::subsequence::COMMAND)
                .then(|| request.structural_digest());
            tracing::info!(target: crate::runtime::projects::LOG_TARGET, event="project.edit.accepted", request_id=%request.request_id, project_id=%reference.id, command=%request.command.id, base_revision=%result["base_revision"].as_str().unwrap_or(""), revision=%result["revision"].as_str().unwrap_or(""), operation_id=%result["operation_id"].as_str().unwrap_or(""), receipt_id=?response.receipt_id, canonical_subsequence_sha256=canonical_subsequence_sha256.as_deref(), "Project edit committed");
        }
        Ok(response)
    }
}
