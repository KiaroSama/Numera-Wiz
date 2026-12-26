//! Route local sessions, capabilities and direct media observations.
use super::*;

impl Service {
    pub(in crate::runtime) fn session_tools(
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
            "assets.register_folder" | "assets.folder_inspect" => {
                drop(guard);
                return self.folder_command(&context, &request, &cancellation);
            }
            command if command.starts_with("maintenance.") => {
                return self.maintenance_command(&context, &request, &cancellation);
            }
            "artifacts.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Artifacts,
                &cancellation,
            )?,
            "artifacts.manifest" => {
                let input: nw_domain::artifacts::ManifestInput = commands::parse(params)?;
                value(&self.artifact_manifest(&context, &input.artifact_id, &cancellation)?)?
            }
            "artifacts.read_chunk" => {
                let input: nw_domain::artifacts::ChunkInput = commands::parse(params)?;
                value(&self.artifact_chunk(context.clone(), input, cancellation.clone())?)?
            }
            "logs.status" => {
                let _: Empty = commands::parse(params)?;
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Protected log status requires local-owner authority",
                    ));
                }
                value(&nw_platform::logging::status())?
            }
            "commands.list" | "commands.schema" => {
                return self.project_discovery(&context, &request, policy.as_ref(), &cancellation);
            }
            "streams.clean.resolve" => {
                return Ok(crate::CommandService.dispatch(crate::Principal::LocalUser, request));
            }
            "access.replay_scope.create" => {
                let _: Empty = commands::parse(params)?;
                json!({"replay_scope":self.store.issue_scope_with_clock(&context.principal, || self.clock.now())?,"expires_in_seconds":604800})
            }
            "access.credentials.issue" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Credential issuance requires native owner authority",
                    ));
                }
                let input: CredentialInput = commands::parse(params)?;
                let (bearer, identity) = self.credential_for_origin_bound(
                    &input.profile,
                    input.port.map(|port| format!("http://127.0.0.1:{port}")),
                    input.expected_principal.as_deref(),
                )?;
                json!({"bearer":bearer,"profile":input.profile,"principal":identity.principal,"expires_in_seconds":28800})
            }
            "access.tokens.issue" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Token issuance requires native owner authority",
                    ));
                }
                let input: nw_domain::access::TokenIssueInput = commands::parse(params)?;
                if input.port == 0 {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Select an explicit nonzero listener port",
                    ));
                }
                let bearer = self.credential_for_origin(
                    &input.for_access_profile,
                    Some(format!("http://127.0.0.1:{}", input.port)),
                )?;
                let token_id = hex::encode(Sha256::digest(bearer.as_bytes()));
                let credential: Credential = self
                    .store
                    .get(&format!("credential/{token_id}"))?
                    .ok_or_else(|| {
                        DomainError::new("STORAGE_ERROR", "Issued credential was not retained")
                    })?;
                json!({"token_id":token_id,"principal":credential.context.principal,"expires_at":credential.expires.to_string(),"bearer":bearer})
            }
            "access.tokens.revoke" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Token revocation requires native owner authority",
                    ));
                }
                let input: nw_domain::access::TokenRevokeInput = commands::parse(params)?;
                if input.token_id.len() != 64
                    || !input
                        .token_id
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Token ID must be the lowercase SHA-256 identifier",
                    ));
                }
                let mut generation = self.credentials.lock().map_err(|_| lock_error())?;
                let key = format!("credential/{}", input.token_id);
                let mut credential: Credential = self
                    .store
                    .get(&key)?
                    .ok_or_else(DomainError::object_not_found)?;
                credential.revoked = true;
                *generation = Arc::new(());
                return self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    json!({"token_id":input.token_id,"revoked":true}),
                    &[(key, value(&credential)?)],
                );
            }
            "access.profiles.inspect" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Policy inspection requires owner authority",
                    ));
                }
                let input: nw_domain::access::ProfileNameInput = commands::parse(params)?;
                value(
                    &self
                        .store
                        .get::<AccessProfile>(&named("profile", &input.name)?)?
                        .ok_or_else(DomainError::object_not_found)?,
                )?
            }
            "access.profiles.list" => {
                let _: Empty = commands::parse(params)?;
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Policy inspection requires owner authority",
                    ));
                }
                value(&self.store.list::<AccessProfile>("profile/", 128)?)?
            }
            "access.profiles.put" | "access.profiles.create" | "access.profiles.update" => {
                if policy.is_some() {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Only the native owner can change access profiles",
                    ));
                }
                let input: ProfileInput = if request.command.id == "access.profiles.create" {
                    let create: nw_domain::access::ProfileCreateInput = commands::parse(params)?;
                    ProfileInput {
                        name: create.name,
                        expected_revision: None,
                        enabled: true,
                        client_sessions: false,
                        mode: ProfileMode::Operate,
                        owned_object_access: true,
                        allowed_command_ids: nw_domain::access::ordinary_commands(),
                        object_grants: Vec::new(),
                        read_roots: create.read_roots,
                        write_roots: create.write_roots,
                    }
                } else {
                    commands::parse(params)?
                };
                if request.command.id == "access.profiles.update"
                    && input.expected_revision.is_none()
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Policy update requires an exact expected revision",
                    ));
                }
                let key = named("profile", &input.name)?;
                if input.name == "agent" {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The default discovery profile is immutable; create a named operating profile",
                    ));
                }
                input.validate()?;
                for grant in &input.object_grants {
                    let prefix = match grant.kind {
                        ObjectKind::Project => "project",
                        ObjectKind::Plan => "plan",
                        ObjectKind::Job => "job",
                    };
                    let present = self
                        .store
                        .get::<Value>(&named(prefix, &grant.id)?)?
                        .is_some();
                    let composed_prefix = match grant.kind {
                        ObjectKind::Project => None,
                        ObjectKind::Plan => Some("batch-plan"),
                        ObjectKind::Job => Some("batch"),
                    };
                    let composed = if let Some(prefix) = composed_prefix {
                        self.store
                            .get::<Value>(&named(prefix, &grant.id)?)?
                            .is_some()
                    } else {
                        false
                    };
                    if !present && !composed {
                        return Err(DomainError::object_not_found());
                    }
                }
                let old: Option<AccessProfile> = self.store.get(&key)?;
                if request.command.id == "access.profiles.create" && old.is_some() {
                    return Err(DomainError::new(
                        "OBJECT_CONFLICT",
                        "An access profile with that name already exists; inspect and update its exact revision",
                    ));
                }
                if old.as_ref().map(|profile| profile.revision) != input.expected_revision {
                    return Err(DomainError::new(
                        "STALE_REVISION",
                        "Profile revision changed or create/update intent is incorrect",
                    ));
                }
                let roots = |paths: Vec<String>| -> Result<Vec<String>> {
                    paths
                        .into_iter()
                        .map(|path| {
                            let path = std::fs::canonicalize(path).map_err(files::io_error)?;
                            if !path.is_dir() {
                                return Err(DomainError::new(
                                    "PATH_DENIED",
                                    "Grant roots must be existing directories",
                                ));
                            }
                            files::path_text(&path)
                        })
                        .collect()
                };
                let profile = AccessProfile {
                    schema_version: 2,
                    id: input.name.clone(),
                    name: input.name,
                    principal: old
                        .as_ref()
                        .map(|profile| profile.principal.clone())
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    revision: old.as_ref().map_or(Ok(1), |profile| {
                        profile.revision.checked_add(1).ok_or_else(|| {
                            DomainError::new(
                                "RESOURCE_LIMIT",
                                "Access-policy revision range exhausted",
                            )
                        })
                    })?,
                    enabled: input.enabled,
                    client_sessions: input.client_sessions,
                    mode: input.mode,
                    owned_object_access: input.owned_object_access,
                    allowed_command_ids: input.allowed_command_ids,
                    object_grants: input.object_grants,
                    read_roots: roots(input.read_roots)?,
                    write_roots: roots(input.write_roots)?,
                };
                let mut generation = self.credentials.lock().map_err(|_| lock_error())?;
                *generation = Arc::new(());
                let response = self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    value(&profile)?,
                    &[(key, value(&profile)?)],
                )?;
                if let Some(mutation_guard) = guard.as_ref() {
                    self.advance_program_project_generation(mutation_guard)?;
                }
                drop(generation);
                if let Err(error) = self.cancel_revoked() {
                    tracing::error!(target: crate::runtime::LOG_TARGET, code=%error.code,"Accepted policy change retained; active authority checks will fail closed");
                }
                return Ok(response);
            }
            "capabilities.inspect" | "capabilities.refresh" | "capabilities.clear" => self
                .component_capabilities(
                    &request.command.id,
                    params,
                    &context,
                    cancellation.clone(),
                )?,
            nw_domain::gpu_accel::STATUS_COMMAND
            | nw_domain::gpu_accel::CONFIGURE_COMMAND
            | nw_domain::gpu_accel::BENCHMARK_COMMAND => {
                self.gpu_command(&request.command.id, params, cancellation.clone())?
            }
            nw_domain::formats::LIST_COMMAND => {
                let input: nw_domain::formats::FormatsListInput = commands::parse(params)?;
                value(&nw_domain::formats::list_formats(input.category))?
            }
            nw_domain::preferences::GET_COMMAND => {
                let _: nw_domain::preferences::PreferencesGetInput = commands::parse(params)?;
                let prefs = self.preferences.lock().map_err(|_| lock_error())?.clone();
                value(&prefs)?
            }
            nw_domain::preferences::SET_COMMAND => {
                let input: nw_domain::preferences::PreferencesSetInput = commands::parse(params)?;
                let updated = {
                    let mut prefs = self.preferences.lock().map_err(|_| lock_error())?;
                    input.apply_to(&mut prefs);
                    prefs.clone()
                };
                crate::runtime::bootstrap::save_preferences(&self.root, &updated);
                value(&updated)?
            }
            nw_domain::donor_tools::QUICK_PLAN_COMMAND => {
                let input: nw_domain::donor_tools::QuickPlanInput = commands::parse(params)?;
                value(&nw_domain::donor_tools::parse_quick_mode(&input.spec)?)?
            }
            nw_domain::donor_tools::COMPOSITE_PLAN_COMMAND => {
                let input: nw_domain::donor_tools::CompositePlanInput = commands::parse(params)?;
                let graph = nw_domain::donor_tools::build_composite_filter_graph(
                    &input.mode,
                    &input.corner,
                    input.margin_px,
                    input.scale_ratio,
                    input.opacity,
                    input.audio_mix,
                )?;
                value(&serde_json::json!({ "mode": input.mode, "filter_complex": graph }))?
            }
            nw_domain::donor_tools::SPLIT_PLAN_COMMAND => {
                let input: nw_domain::donor_tools::SplitPlanInput = commands::parse(params)?;
                let ranges = nw_domain::donor_tools::split_ranges_from_points(
                    input.duration_s,
                    &input.points,
                );
                let estimated_bytes = nw_domain::donor_tools::estimate_output_bytes(
                    input.duration_s,
                    input.video_kbps,
                    input.audio_kbps,
                );
                value(&serde_json::json!({
                    "part_count": ranges.len(),
                    "ranges": ranges,
                    "estimated_bytes": estimated_bytes,
                }))?
            }
            nw_domain::donor_tools::SMART_NAME_COMMAND => {
                let input: nw_domain::donor_tools::SmartNameInput = commands::parse(params)?;
                let suffix = nw_domain::donor_tools::selection_suffix(
                    &input.audio_mode,
                    &input.audio_label,
                    &input.sub_mode,
                    &input.sub_label,
                );
                let stem = nw_domain::donor_tools::sanitize_filename_part(&input.stem, "output");
                let ext = input.extension.trim().trim_start_matches('.');
                let filename = if ext.is_empty() {
                    format!("{stem} {suffix}")
                } else {
                    format!("{stem} {suffix}.{ext}")
                };
                let folder_safe = if input.input_root.is_empty() || input.output_root.is_empty() {
                    true
                } else {
                    nw_domain::donor_tools::is_safe_output_folder(
                        &input.input_root,
                        &input.output_root,
                    )
                };
                value(&serde_json::json!({
                    "suffix": suffix,
                    "filename": filename,
                    "folder_safe": folder_safe,
                }))?
            }
            nw_domain::donor_tools::FFMPEG_STATUS_COMMAND => {
                let _: nw_domain::donor_tools::FfmpegStatusInput = commands::parse(params)?;
                let (custom_ff, custom_fp) = {
                    let prefs = self.preferences.lock().map_err(|_| lock_error())?;
                    (prefs.ffmpeg_path.clone(), prefs.ffprobe_path.clone())
                };
                let found = nw_platform::ffmpeg_discovery::discover(
                    None,
                    (!custom_ff.is_empty()).then_some(custom_ff.as_str()),
                    (!custom_fp.is_empty()).then_some(custom_fp.as_str()),
                    Some(&self.root),
                    true,
                );
                let version_line = found.as_ref().and_then(|d| {
                    nw_platform::ffmpeg_discovery::validate_pair(&d.ffmpeg, &d.ffprobe).ok()
                });
                value(&serde_json::json!({
                    "available": found.is_some() && version_line.is_some(),
                    "ffmpeg": found.as_ref().map(|d| d.ffmpeg.to_string_lossy().into_owned()),
                    "ffprobe": found.as_ref().map(|d| d.ffprobe.to_string_lossy().into_owned()),
                    "source": found.as_ref().map(|d| d.source.clone()),
                    "version": version_line,
                    "custom_ffmpeg_path": custom_ff,
                    "custom_ffprobe_path": custom_fp,
                }))?
            }
            nw_domain::donor_tools::FFMPEG_SET_PATH_COMMAND => {
                let input: nw_domain::donor_tools::FfmpegSetPathInput = commands::parse(params)?;
                let primary = input
                    .ffmpeg_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        input
                            .path
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    })
                    .ok_or_else(|| {
                        DomainError::new(
                            "VALIDATION_ERROR",
                            "Provide either `ffmpeg_path` or `path` pointing to FFmpeg.",
                        )
                    })?;
                let (ffmpeg, ffprobe) = if let Some(raw_fp) = input
                    .ffprobe_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    (
                        std::path::PathBuf::from(primary),
                        std::path::PathBuf::from(raw_fp),
                    )
                } else {
                    nw_platform::ffmpeg_discovery::pair_from_path(std::path::Path::new(primary))
                        .ok_or_else(|| {
                            DomainError::new(
                                "COMPONENT_UNAVAILABLE",
                                "Could not find both ffmpeg and ffprobe at that path.",
                            )
                        })?
                };
                let banner = nw_platform::ffmpeg_discovery::validate_pair(&ffmpeg, &ffprobe)?;
                let updated = {
                    let mut prefs = self.preferences.lock().map_err(|_| lock_error())?;
                    prefs.ffmpeg_path = ffmpeg.to_string_lossy().into_owned();
                    prefs.ffprobe_path = ffprobe.to_string_lossy().into_owned();
                    prefs.clone()
                };
                crate::runtime::bootstrap::save_preferences(&self.root, &updated);
                value(&serde_json::json!({
                    "verified": true,
                    "ffmpeg": updated.ffmpeg_path,
                    "ffprobe": updated.ffprobe_path,
                    "version": banner,
                    "restart_note": "Restart or refresh engine to bind the updated FFmpeg binary.",
                }))?
            }
            nw_domain::donor_tools::STORAGE_GET_COMMAND => {
                let _: nw_domain::donor_tools::StorageGetInput = commands::parse(params)?;
                let (cache_custom, temp_custom) = {
                    let prefs = self.preferences.lock().map_err(|_| lock_error())?;
                    (prefs.cache_dir.clone(), prefs.temp_dir.clone())
                };
                let paths = nw_platform::storage_paths::StoragePaths::from_root(
                    &self.root,
                    (!cache_custom.is_empty()).then_some(cache_custom.as_str()),
                    (!temp_custom.is_empty()).then_some(temp_custom.as_str()),
                );
                value(&serde_json::json!({
                    "data_dir": paths.data_dir.to_string_lossy(),
                    "cache_dir": paths.cache_dir.to_string_lossy(),
                    "temp_dir": paths.temp_dir.to_string_lossy(),
                    "custom_cache_dir": cache_custom,
                    "custom_temp_dir": temp_custom,
                }))?
            }
            nw_domain::donor_tools::STORAGE_SET_COMMAND => {
                let input: nw_domain::donor_tools::StorageSetInput = commands::parse(params)?;
                let mut verified_cache = None;
                let mut verified_temp = None;
                if let Some(ref c) = input.cache_dir
                    && !c.trim().is_empty()
                {
                    verified_cache = Some(
                        nw_platform::storage_paths::StoragePaths::ensure_writable(
                            std::path::Path::new(c.trim()),
                        )?
                        .to_string_lossy()
                        .into_owned(),
                    );
                }
                if let Some(ref t) = input.temp_dir
                    && !t.trim().is_empty()
                {
                    verified_temp = Some(
                        nw_platform::storage_paths::StoragePaths::ensure_writable(
                            std::path::Path::new(t.trim()),
                        )?
                        .to_string_lossy()
                        .into_owned(),
                    );
                }
                let updated = {
                    let mut prefs = self.preferences.lock().map_err(|_| lock_error())?;
                    if let Some(c) = verified_cache {
                        prefs.cache_dir = c;
                    } else if input.cache_dir.as_deref() == Some("") {
                        prefs.cache_dir.clear();
                    }
                    if let Some(t) = verified_temp {
                        prefs.temp_dir = t;
                    } else if input.temp_dir.as_deref() == Some("") {
                        prefs.temp_dir.clear();
                    }
                    prefs.clone()
                };
                crate::runtime::bootstrap::save_preferences(&self.root, &updated);
                value(&serde_json::json!({
                    "data_dir": self.root.to_string_lossy(),
                    "cache_dir": updated.cache_dir,
                    "temp_dir": updated.temp_dir,
                    "verified": true,
                }))?
            }
            nw_domain::effect_catalog::LIST_COMMAND
            | nw_domain::effect_catalog::INSPECT_COMMAND
            | nw_domain::effect_catalog::PLAN_COMMAND
            | nw_domain::effect_catalog::APPLY_COMMAND => {
                self.effect_catalog_command(&request.command.id, params)?
            }
            "config.import.ffmwiz" => {
                value(&nw_domain::config_import::import(commands::parse(params)?)?)?
            }
            "media.preview_frame" => {
                drop(guard);
                let frame =
                    self.source_preview(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&frame)?).bounded());
            }
            nw_domain::preview::OBSERVE_COMMAND => {
                drop(guard);
                let media = self.observe_media(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&media)?).bounded());
            }
            "previews.source_segment" => {
                drop(guard);
                let segment = self.prepare_browser_source_segment(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&segment)?).bounded());
            }
            "media.analyze.volume" => {
                drop(guard);
                let volume =
                    self.source_volume(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&volume)?).bounded());
            }
            "media.analyze.loudness" => {
                drop(guard);
                let measurement =
                    self.source_loudness(&context, commands::parse(params)?, cancellation.clone())?;
                return Ok(Response::success(&request.request_id, value(&measurement)?).bounded());
            }
            "media.analyze.reference" => {
                drop(guard);
                let comparison = self.compare_source_video(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&comparison)?).bounded());
            }
            "media.analyze.stream" => {
                drop(guard);
                let report = self.observe_source_stream(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::contact_sheet::COMMAND => {
                drop(guard);
                let sheet = self.measure_source_contact_sheet(
                    &context,
                    commands::parse(params)?,
                    cancellation,
                )?;
                return Ok(Response::success(&request.request_id, value(&sheet)?).bounded());
            }
            nw_domain::cover_extract::COMMAND => {
                drop(guard);
                let cover =
                    self.extract_source_cover(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&cover)?).bounded());
            }
            nw_domain::scene_analysis::COMMAND => {
                drop(guard);
                let report = self.source_scene_candidates(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            nw_domain::video_signaling::inspect::COMMAND => {
                self.declared_video_signaling(&context, commands::parse(params)?, &cancellation)?
            }
            nw_domain::video_signaling::estimate::COMMAND => {
                drop(guard);
                let report =
                    self.source_range_estimate(&context, commands::parse(params)?, cancellation)?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            "media.analyze.audio_tracks" => {
                drop(guard);
                let report = self.compare_source_audio(
                    &context,
                    commands::parse(params)?,
                    cancellation.clone(),
                )?;
                return Ok(Response::success(&request.request_id, value(&report)?).bounded());
            }
            "media.probe" => {
                let input: PathInput = commands::parse(params)?;
                let deadline = input
                    .probe_timeout
                    .unwrap_or(nw_domain::execution::CleanupLimits::default().probe);
                self.admit_probe_timeout(&context, deadline)?;
                let path = self.path(&context, Path::new(&input.path), false)?;
                value(&runtime.block_on(self.engine()?.probe_with_policy(
                    &path,
                    deadline,
                    cancellation.clone(),
                ))?)?
            }
            id if nw_domain::mandate::lookup(id).is_some() => self.mandate_command(id, params)?,
            _ => {
                return self.registered_media(DispatchInput {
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

    #[inline(never)]
    fn mandate_command(&self, id: &str, params: Value) -> Result<Value> {
        let Some(spec) = nw_domain::mandate::lookup(id) else {
            return Err(DomainError::new(
                "UNKNOWN_COMMAND",
                format!("Unregistered mandate command: {id}"),
            ));
        };
        let persist = spec.state_class == nw_domain::commands::StateClass::DurableMutation;
        let mut guard = self.mandate.lock().map_err(|_| lock_error())?;
        let mandate = guard.get_or_insert_with(|| {
            Box::new(crate::runtime::mandate::MandateRuntime::open(&self.root))
        });
        mandate.dispatch(id, params, persist)
    }
}
