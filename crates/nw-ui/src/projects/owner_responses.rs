//! Apply the owner’s correlated project responses to the captured view.
use super::*;

impl WizApp {
    pub(crate) fn receive_project(
        &mut self,
        action: ProjectAction,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if action.generation != self.projects.generation {
            return Err("Stale project workflow response ignored".into());
        }
        if matches!(
            action.phase,
            Phase::Summary
                | Phase::RevalidateSelection
                | Phase::Bin
                | Phase::Sequence
                | Phase::Tracks
                | Phase::Track
                | Phase::Viewport
                | Phase::Markers
                | Phase::Clip
                | Phase::Source
                | Phase::NextBin
                | Phase::NextTracks
                | Phase::NextViewport
        ) {
            let project = &request
                .project
                .as_ref()
                .ok_or("Projection request has no captured project")?
                .id;
            // A non-cursor query at the still-current revision may legally allocate
            // a new ticket after expiry/policy changes. Reject mixed panes below,
            // but retain that acknowledged handle for explicit retirement too.
            self.projects
                .remember_ticket(&text(&result, "snapshot_id", 128)?, project)?;
        }
        let bytes = result_bytes(&result)?;
        match action.phase {
            Phase::Catalog => {
                let page: SnapshotPage<ProjectSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.schema_version != 1
                    || page.projection != "projects.summary.v1"
                    || page.project_revision.is_some()
                    || page.items.len() > 64
                    || page.total_count != page.items.len()
                    || page.count_accuracy != "exact"
                    || page.next_cursor.is_some()
                {
                    return Err("Catalog is not a complete bounded header projection".into());
                }
                if let Some(id) = request.params["replace_snapshot"].as_str() {
                    self.projects.handles.retain(|handle| handle.id != id);
                }
                self.projects.catalog = page.items;
                if !self.projects.handles.is_empty() {
                    self.project_catalog_request(ctx);
                    return Ok(());
                }
                let target = self
                    .projects
                    .navigation
                    .take()
                    .ok_or("Catalog navigation target is missing")?;
                match target {
                    Navigation::Cleanup => {
                        self.projects.restoration = None;
                        self.projects.active = false;
                        self.projects.group = None;
                        self.status="Cleanup. Previous captured project handles were acknowledged by the catalog.".into();
                    }
                    Navigation::Catalog => {
                        self.projects.restoration = None;
                        self.projects.group = None;
                        self.projects.stale = false;
                        self.projects.focus_catalog = true;
                        self.status = "Readable projects loaded.".into();
                    }
                    Navigation::Open(view) => {
                        if !self
                            .projects
                            .catalog
                            .iter()
                            .any(|item| item.id.as_str() == view.project)
                        {
                            return Err(
                                "The selected project is no longer in the readable catalog".into(),
                            );
                        }
                        self.projects.staging = Some(Staging {
                            view: *view,
                            group: None,
                            phase: Phase::Summary,
                        });
                        self.project_query(
                            Phase::Summary,
                            "projects.inspect",
                            json!({"projection":"summary","limit":PAGE}),
                            ctx,
                        )?;
                    }
                }
                return Ok(());
            }
            Phase::Create | Phase::Mutation => {
                let project = identifier(&result, "project_id")?;
                let revision = text(&result, "revision", 20)?;
                Revision::parse(&revision).map_err(|error| error.message)?;
                if request
                    .project
                    .as_ref()
                    .is_some_and(|reference| reference.id != project)
                {
                    return Err("Accepted project identity differs from the captured intent".into());
                }
                let receipt = receipt
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                    .ok_or("Accepted project mutation has no bounded receipt")?;
                let acceptance = if request.command.id == nw_domain::projects::BIN_UPDATE {
                    let name = bin_rename::accepted_name(request, &result)?;
                    format!("Bin name {name} · revision {revision} · receipt {receipt}")
                } else if request.command.id == nw_domain::projects::clip_rename::COMMAND {
                    let name = clip_rename::accepted_name(request, &result)?;
                    format!("Clip name {name} · revision {revision} · receipt {receipt}")
                } else {
                    format!("Accepted revision {revision} · receipt {receipt}")
                };
                self.projects.acceptance = Some(acceptance);
                let mut view = if action.phase == Phase::Create {
                    View::new(project.clone())
                } else {
                    self.projects
                        .group
                        .as_ref()
                        .map(|group| {
                            if matches!(
                                request.command.id.as_str(),
                                "history.undo" | "history.redo"
                            ) {
                                self.projects.restored_view(group)
                            } else {
                                group.view.clone()
                            }
                        })
                        .unwrap_or_else(|| View::new(project.clone()))
                };
                view.project = project;
                view.revision = Some(revision);
                track_removal::clear_removed_track(request, &mut view);
                if let Some(sequence) = result["created"]["sequence_id"].as_str() {
                    nw_domain::projects::validate_id(sequence).map_err(|e| e.message)?;
                    view.sequence = Some(sequence.into());
                    view.track = None;
                    view.clip = None;
                }
                // Topology results list expanded members, which may be on a
                // different track. Keep primary inspection separate from seeds.
                if !matches!(
                    request.command.id.as_str(),
                    "clips.link" | "clips.unlink" | nw_domain::projects::add_edit::COMMAND
                ) && let Some(clip) = result["created"]["clip_ids"]
                    .as_array()
                    .and_then(|items| items.first())
                    .and_then(Value::as_str)
                {
                    nw_domain::projects::validate_id(clip).map_err(|e| e.message)?;
                    view.clip = Some(clip.into());
                }
                if request.command.id == "clips.remove"
                    && let Some(clip) = view.clip.as_deref()
                    && [&result["changed_ids"], &request.params["clip_ids"]]
                        .iter()
                        .filter_map(|ids| ids.as_array())
                        .flatten()
                        .any(|id| id.as_str() == Some(clip))
                {
                    view.clip = None;
                }
                if request.command.id == "sequences.create" {
                    self.projects.sequence_form = false;
                }
                if request.command.id == nw_domain::projects::subsequence::COMMAND {
                    let input: nw_domain::projects::subsequence::Input =
                        serde_json::from_value(request.params.clone())
                            .map_err(|error| error.to_string())?;
                    let end = input
                        .range
                        .end
                        .checked_sub(input.range.start)
                        .map_err(|error| error.message)?;
                    view.range = TimeRange {
                        start: Rational::ZERO,
                        end,
                    };
                    self.projects.forms.viewport_start = source_marks::time_field(Rational::ZERO);
                    self.projects.forms.viewport_end = source_marks::time_field(end);
                    self.set_project_playhead(Rational::ZERO);
                }
                if matches!(
                    request.command.id.as_str(),
                    "clips.place"
                        | nw_domain::scene_analysis::PLACE_COMMAND
                        | nw_domain::projects::import_place::COMMAND
                ) {
                    view.track = Some(identifier(&request.params, "track_id")?);
                    self.projects.source_form = false;
                }
                if request.command.id == "clips.place_patched" {
                    view.track = Some(identifier(&request.params["patches"][0], "track_id")?);
                    self.projects.source_form = false;
                }
                if request.command.id == nw_domain::projects::clipboard::DUPLICATE {
                    view.track = Some(identifier(&result["created"], "primary_track_id")?);
                }
                if request.command.id == "clips.move"
                    && request.params["target_track_id"].is_string()
                {
                    let clip = request.params["clip_ids"][0]
                        .as_str()
                        .ok_or("Accepted relocation has no primary clip")?;
                    nw_domain::projects::validate_id(clip).map_err(|error| error.message)?;
                    view.track = Some(identifier(&request.params, "target_track_id")?);
                    view.clip = Some(clip.into());
                }
                self.project_navigate(Navigation::Open(Box::new(view)), ctx);
                return Ok(());
            }
            Phase::CopyClips => return self.accept_project_clipboard(result, request, receipt),
            Phase::Assets => {
                let page: SnapshotPage<AssetSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.schema_version != 1
                    || page.projection != "assets.summary.v1"
                    || page.project_revision.is_some()
                    || page.items.len() > PAGE
                    || page.snapshot_id.is_empty()
                    || page.snapshot_id.len() > 128
                    || page
                        .next_cursor
                        .as_ref()
                        .is_some_and(|cursor| cursor.is_empty() || cursor.len() > 256)
                    || !["exact", "lower_bound"].contains(&page.count_accuracy.as_str())
                {
                    return Err("Invalid source inventory page".into());
                }
                self.projects.assets = page.items;
                self.projects.assets_cursor = page.next_cursor;
                self.projects.assets_snapshot = Some(page.snapshot_id);
                return Ok(());
            }
            Phase::Asset => {
                let asset: Asset =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if request.params["id"] != asset.id {
                    return Err("Inspected source identity changed".into());
                }
                self.projects.stream = asset
                    .probe
                    .streams
                    .iter()
                    .find(|stream| {
                        matches!(
                            stream.kind,
                            nw_domain::mux::StreamKind::Video | nw_domain::mux::StreamKind::Audio
                        ) && !stream.attached_picture()
                    })
                    .map(|stream| stream.index);
                self.projects.asset = Some(Arc::new(asset));
                return Ok(());
            }
            Phase::PreviewFrame => {
                let frame: nw_domain::preview::TimelineFrame =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed project for this preview")?;
                if frame.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(frame.sequence_id.as_str())
                    || frame.revision.to_string() != group.key.revision
                    || request.params["at"] != json!(frame.at)
                    || frame.width != nw_domain::preview::WIDTH
                    || frame.height != nw_domain::preview::HEIGHT
                    || frame.rgba_base64.len() != nw_domain::preview::RGBA_BYTES.div_ceil(3) * 4
                {
                    return Err("Timeline preview differs from the displayed project, sequence or selected time".into());
                }
                let rgba = STANDARD
                    .decode(&frame.rgba_base64)
                    .map_err(|_| "Invalid frame pixel encoding")?;
                if rgba.len() != nw_domain::preview::RGBA_BYTES {
                    return Err("Invalid timeline preview pixel count".into());
                }
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &rgba);
                let texture = ctx.load_texture(
                    "timeline-preview-frame",
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.projects.preview_frame = Some((frame.at, texture));
                return Ok(());
            }
            Phase::RelinkReview => return self.accept_project_relink(result, request, receipt),
            Phase::ScopeImage => return self.accept_timeline_scope(request, result, ctx),
            Phase::FrameExport => return self.accept_project_frame_export(request, result),
            Phase::GifExport => return self.accept_project_gif_export(request, result),
            Phase::ScopeStatistics => return self.accept_signal_statistics(request, result),
            #[cfg(target_arch = "wasm32")]
            Phase::ProgramSegment => {
                use nw_domain::preview::{ProgramSegment, ProgramSegmentInput};
                let expected: ProgramSegmentInput = serde_json::from_value(request.params.clone())
                    .map_err(|error| error.to_string())?;
                let segment: ProgramSegment =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed project for playback")?;
                if segment.selection != expected
                    || segment.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref()
                        != Some(segment.selection.sequence_id.as_str())
                    || segment.selection.revision.to_string() != group.key.revision
                    || self.projects.forms.preview_at.value().ok() != Some(expected.range.start)
                {
                    return Err(
                        "Playback capture differs from the displayed project or timeline time"
                            .into(),
                    );
                }
                self.client
                    .open_browser_playback(segment.playback, "Timeline preview");
                return Ok(());
            }
            Phase::PackagePlan => return self.accept_collection_preview(result, request, receipt),
            Phase::MixPeak => return self.accept_mix_peak(result, request, receipt),
            Phase::EdlExport => {
                let edl: nw_domain::interchange::EdlExport =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for the EDL export")?;
                if edl.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(edl.sequence_id.as_str())
                    || group.view.track.as_deref() != Some(edl.track_id.as_str())
                    || edl.revision.to_string() != group.key.revision
                    || edl.range != group.view.range
                    || nw_domain::projects::hash(edl.document.as_bytes()) != edl.document_sha256
                {
                    return Err(
                        "EDL differs from the displayed revision, track, range or accepted digest"
                            .into(),
                    );
                }
                self.projects.edl = Some(edl);
                return Ok(());
            }
            Phase::TrackExport(format) => {
                use nw_domain::interchange::{
                    BinaryTrackExport, MAX_BINARY_BYTES, OtioExport, decode_binary_document,
                };
                let (project, sequence, track, revision, range, digest, expected, document) =
                    if format.is_binary() {
                        let result: BinaryTrackExport =
                            serde_json::from_value(result).map_err(|error| error.to_string())?;
                        let raw = decode_binary_document(&result.document_base64, MAX_BINARY_BYTES)
                            .map_err(|error| error.message)?;
                        (
                            result.project_id,
                            result.sequence_id,
                            result.track_id,
                            result.revision,
                            result.range,
                            nw_domain::projects::hash(&raw),
                            result.document_sha256,
                            TrackDocument {
                                document: result.document_base64,
                                sources: result.sources,
                            },
                        )
                    } else {
                        let result: OtioExport =
                            serde_json::from_value(result).map_err(|error| error.to_string())?;
                        (
                            result.project_id,
                            result.sequence_id,
                            result.track_id,
                            result.revision,
                            result.range,
                            nw_domain::projects::hash(result.document.as_bytes()),
                            result.document_sha256,
                            TrackDocument {
                                document: result.document,
                                sources: result.sources,
                            },
                        )
                    };
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for the track export")?;
                if project.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(sequence.as_str())
                    || group.view.track.as_deref() != Some(track.as_str())
                    || revision.to_string() != group.key.revision
                    || range != group.view.range
                    || digest != expected
                {
                    return Err(
                        "Track document differs from the displayed revision, track, range or accepted digest"
                            .into(),
                    );
                }
                self.projects.track_documents.insert(format, document);
                return Ok(());
            }
            Phase::ExportReview => return self.accept_timeline_export(result, request),
            Phase::SourceAvailability => {
                return self.accept_project_availability(result, request, receipt);
            }
            Phase::SourceTimecode => {
                return self.accept_project_source_timecode(result, request, receipt);
            }
            Phase::MatchFrame | Phase::MatchFrameAsset | Phase::MatchFramePreview => {
                return self.accept_match_frame_phase(action.phase, request, result, receipt, ctx);
            }
            Phase::ReverseMatch => {
                return self.accept_project_reverse_match(result, request, receipt, ctx);
            }
            Phase::SourceMark(mark) => {
                return self.accept_project_source_mark(mark, result, request);
            }
            Phase::ExportSubmit => {
                let id = result["job_id"]
                    .as_str()
                    .ok_or("Accepted export job identity is missing")?;
                nw_domain::projects::validate_id(id).map_err(|error| error.message)?;
                self.projects.export_review = None;
                self.status = format!("Export queued: {id}");
                self.last_jobs = Instant::now() - Duration::from_secs(2);
                return Ok(());
            }
            Phase::MarkerCsv => return self.accept_project_marker_csv(request, result, receipt),
            Phase::MarkerNavigation => {
                return self.accept_project_marker_navigation(request, result, receipt);
            }
            Phase::GapNavigation => {
                return self.accept_project_gap_navigation(request, result, receipt);
            }
            Phase::Markers => {
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed sequence for markers")?;
                verify(group, request, &result)?;
                let page: SnapshotPage<MarkerSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if page.projection != "marker_page"
                    || group.view.sequence.as_deref() != request.params["sequence_id"].as_str()
                    || page.items.len() > 32
                {
                    return Err(
                        "Marker page does not match the displayed sequence and revision".into(),
                    );
                }
                self.projects.marker_page = Some(Page::parse(page)?);
                return Ok(());
            }
            Phase::ThroughEdits => {
                return self.accept_project_through_edits(result, request, receipt);
            }
            Phase::Captions => {
                return self.accept_project_captions(result, request, receipt);
            }
            Phase::WaveProjection => {
                let group = self
                    .projects
                    .group
                    .as_ref()
                    .ok_or("No displayed clip for WAVE cues")?;
                let projection: nw_domain::projects::wave_projection::Projection =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                let asset = group
                    .source
                    .as_ref()
                    .and_then(|value| value["asset_id"].as_str());
                if projection.project_id.as_str() != group.key.project
                    || group.view.sequence.as_deref() != Some(projection.sequence_id.as_str())
                    || group.view.clip.as_deref() != Some(projection.clip_id.as_str())
                    || request.params["clip_id"].as_str() != Some(projection.clip_id.as_str())
                    || projection.revision.to_string() != group.key.revision
                    || asset != Some(projection.asset_id.as_str())
                    || projection.sample_rate_hz == 0
                    || projection.cues.len() > 256
                {
                    return Err("WAVE cues differ from the displayed clip and revision".into());
                }
                self.projects.wave_projection = Some(projection);
                return Ok(());
            }
            _ => {}
        }
        if matches!(
            action.phase,
            Phase::NextBin | Phase::NextTracks | Phase::NextViewport
        ) {
            return self.receive_project_page(action.phase, result, request);
        }
        let stage = self
            .projects
            .staging
            .as_ref()
            .ok_or("No matching staged project load")?;
        if stage.phase != action.phase {
            return Err("Out-of-order project phase ignored".into());
        }
        if action.phase == Phase::Summary {
            let ticket = text(&result, "snapshot_id", 128)?;
            let project = stage.view.project.clone();
            // Track the first handle before validating later summary/detail fields.
            self.projects.remember_ticket(&ticket, &project)?;
            self.projects
                .bind(&ticket, &request.command.id, &request.params)?;
            let stage = self.projects.staging.as_ref().expect("Staging retained");
            let revision = text(&result, "project_revision", 20)?;
            Revision::parse(&revision).map_err(|error| error.message)?;
            if identifier(&result, "project_id")? != project
                || result["schema_version"] != 1
                || result["projection"] != "summary"
                || stage
                    .view
                    .revision
                    .as_ref()
                    .is_some_and(|expected| expected != &revision)
            {
                return Err("Captured summary identity/revision changed".into());
            }
            let root = identifier(&result, "root_bin_id")?;
            nw_domain::projects::label(&text(&result, "name", 128)?)
                .map_err(|error| error.message)?;
            let mut view = stage.view.clone();
            view.revision = Some(revision.clone());
            if view.bin.is_none() {
                view.bin = Some(root);
            }
            let (bin_command, bin_params) = view.bin_page_request();
            let first_seen = self
                .projects
                .handles
                .iter()
                .find(|handle| handle.id == ticket)
                .ok_or("Summary handle expired")?
                .first_seen;
            let group = Group {
                key: GroupKey {
                    generation: action.generation,
                    project,
                    revision,
                    snapshot: ticket,
                    first_seen,
                },
                view,
                summary: result,
                bins: Page::empty(),
                sequence: None,
                tracks: Page::empty(),
                track: None,
                viewport: Page::empty(),
                clip: None,
                clip_neighbors: None,
                clip_name: None,
                clip_enabled: false,
                clip_label: None,
                clip_gain_centidb: 0,
                picture_effects: Vec::new(),
                source: None,
                bytes,
                page_bytes: [0; 3],
            };
            self.projects
                .staging
                .as_mut()
                .expect("Staging retained")
                .group = Some(group);
            return self.project_query(Phase::Bin, bin_command, bin_params, ctx);
        }
        let group = self
            .projects
            .staging
            .as_mut()
            .and_then(|stage| stage.group.as_mut())
            .ok_or("Missing staged captured summary")?;
        verify(group, request, &result)?;
        if action.phase == Phase::RevalidateSelection {
            // The identical summary binding must still resolve to this immutable
            // ticket, revision and content under current owner authorization.
            if result != group.summary {
                return Err(
                    "Captured summary changed while reconciling the unavailable selection".into(),
                );
            }
            return self.publish_project();
        }
        group.bytes = group
            .bytes
            .checked_add(bytes)
            .filter(|total| *total <= GROUP_BYTES)
            .ok_or("Captured group exceeds its two MiB cache bound")?;
        let mut next = None;
        match action.phase {
            Phase::Bin => {
                group.page_bytes[0] = bytes;
                group.bins = Page::parse(
                    serde_json::from_value::<SnapshotPage<ProjectItemSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if group.view.sequence.is_none() {
                    group.view.sequence = group
                        .bins
                        .items
                        .iter()
                        .find(|row| row.kind == "sequence")
                        .map(|row| row.id.to_string());
                }
                if let Some(sequence) = &group.view.sequence {
                    next = Some((
                        Phase::Sequence,
                        "sequences.inspect",
                        json!({"projection":"entity","sequence_id":sequence,"limit":PAGE}),
                    ));
                }
            }
            Phase::Sequence => {
                let entity = &result["entity"];
                if entity["id"] != request.params["sequence_id"] || entity["kind"] != "sequence" {
                    return Err("Sequence detail identity changed".into());
                }
                group.sequence = Some(
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?,
                );
                next = Some((
                    Phase::Tracks,
                    "sequences.inspect",
                    json!({"projection":"track_page","sequence_id":group.view.sequence,"limit":PAGE}),
                ));
            }
            Phase::Tracks => {
                group.page_bytes[1] = bytes;
                group.tracks = Page::parse(
                    serde_json::from_value::<SnapshotPage<TrackSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if group.view.track.is_none() {
                    group.view.track = group.tracks.items.first().map(|track| track.id.to_string());
                }
                if group.view.show_lanes && group.view.track.is_some() {
                    next = Some((
                        Phase::Viewport,
                        "sequences.inspect",
                        group.viewport_params()?,
                    ));
                } else {
                    next = group.current_track_query();
                }
            }
            Phase::Track => {
                let entity = &result["entity"];
                if entity["id"] != request.params["entity_id"] {
                    return Err("Track detail identity changed".into());
                }
                let track: Track =
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?;
                if Some(track.sequence_id.as_str()) != group.view.sequence.as_deref()
                    || track.grid <= Rational::ZERO
                {
                    return Err("Track sequence or rate grid changed".into());
                }
                group.track = Some(track);
                next = if group.view.show_lanes {
                    group.current_clip_query()
                } else {
                    Some((
                        Phase::Viewport,
                        "sequences.inspect",
                        group.viewport_params()?,
                    ))
                };
            }
            Phase::Viewport => {
                group.page_bytes[2] = bytes;
                let viewport = Page::parse(
                    serde_json::from_value::<SnapshotPage<ClipSummary>>(result)
                        .map_err(|error| error.to_string())?,
                )?;
                if !group.accepts_viewport(&viewport)? {
                    return Err(
                        "Viewport contains an uncaptured track or invalid exact interval".into(),
                    );
                }
                group.viewport = viewport;
                if group.view.show_lanes {
                    if let Some(clip) = group
                        .viewport
                        .items
                        .iter()
                        .find(|clip| Some(clip.id.as_str()) == group.view.clip.as_deref())
                    {
                        group.view.track = Some(clip.track_id.to_string());
                    }
                    next = group.current_track_query();
                } else {
                    next = group.current_clip_query();
                }
            }
            Phase::Clip => {
                let entity = &result["entity"];
                if entity["id"] != request.params["entity_id"] || entity["kind"] != "clip" {
                    return Err("Clip detail identity changed".into());
                }
                let clip: Clip =
                    serde_json::from_value(entity.clone()).map_err(|error| error.to_string())?;
                if Some(clip.sequence_id.as_str()) != group.view.sequence.as_deref() {
                    return Err("Clip selection changed sequence".into());
                }
                if Some(clip.track_id.as_str()) != group.view.track.as_deref() {
                    if !group
                        .tracks
                        .items
                        .iter()
                        .any(|track| track.id == clip.track_id)
                    {
                        return Err(
                            "The clip moved to an uncaptured track; explicitly Refresh".into()
                        );
                    }
                    // An off-screen relocatable clip is authoritative by ID and revision. Reload
                    // the destination track with a fresh ticket to retain the eight-binding cap.
                    let mut view = group.view.clone();
                    view.track = Some(clip.track_id.to_string());
                    self.project_navigate(Navigation::Open(Box::new(view)), ctx);
                    return Ok(());
                }
                let effects: Vec<ClipEffect> = entity
                    .get("picture_effects")
                    .map(|stack| serde_json::from_value(stack.clone()))
                    .transpose()
                    .map_err(|error| error.to_string())?
                    .unwrap_or_default();
                validate_stack(&effects).map_err(|error| error.message)?;
                group.picture_effects = effects;
                group.clip_gain_centidb = clip_selection::captured_gain(
                    entity,
                    group.track.as_ref().map(|track| track.kind),
                )?;
                group.clip_enabled = entity["enabled"].as_bool().unwrap_or(true);
                group.clip_name = clip_rename::captured_name(entity);
                group.clip_label = entity
                    .get("label_id")
                    .map(|label| serde_json::from_value(label.clone()))
                    .transpose()
                    .map_err(|error| error.to_string())?;
                next = Some((
                    Phase::Source,
                    "projects.inspect",
                    json!({"projection":"entity","entity_id":clip.source_id,"limit":PAGE}),
                ));
                group.clip_neighbors = clip_neighbors::decode(&result, entity)?;
                group.clip = Some(clip);
            }
            Phase::Source => {
                if result["entity"]["id"] != request.params["entity_id"]
                    || result["entity"]["kind"] != "source_binding"
                {
                    return Err("Source binding detail identity changed".into());
                }
                group.source = Some(result["entity"].clone());
            }
            _ => return Err("Unexpected captured projection phase".into()),
        }
        if let Some((phase, command, params)) = next {
            self.project_query(phase, command, params, ctx)
        } else {
            self.publish_project()
        }
    }
}
