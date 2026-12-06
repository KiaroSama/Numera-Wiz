//! Register media and review per-asset commands.
use super::*;

impl Service {
    pub(in crate::runtime) fn registered_media(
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
            "assets.register" => {
                let input: nw_domain::ingest::RegisterInput = commands::parse(params)?;
                let probe_timeout = input
                    .probe_timeout
                    .unwrap_or(nw_domain::execution::CleanupLimits::default().probe);
                self.admit_probe_timeout(&context, probe_timeout)?;
                let upload_id = input.upload_id.clone();
                let (path, display_name) = match (input.path, input.upload_id) {
                    (Some(path), None) => {
                        (self.path(&context, Path::new(&path), false)?, String::new())
                    }
                    (None, Some(id)) => self.resolve_upload(&context, &id)?,
                    _ => {
                        return Err(DomainError::new(
                            "VALIDATION_ERROR",
                            "Select exactly one native path or verified upload_id",
                        ));
                    }
                };
                let engine = self.engine()?;
                let selected_path = path.clone();
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = (|| -> Result<_> {
                    let stamp = files::SourceStamp::capture_resolved(&path).map_err(|_| {
                        DomainError::new(
                            "SOURCE_CHANGED",
                            "Admitted source changed before preflight",
                        )
                    })?;
                    let (asset, stamp) = runtime.block_on(self.with_dispatch_launch_admission(
                        engine.register_held_with_policy(
                            stamp,
                            context.principal.clone(),
                            probe_timeout,
                            256 * 1024 * 1024 * 1024,
                            cancellation.clone(),
                        ),
                    ))?;
                    stamp.revalidate()?;
                    Ok((asset, stamp))
                })();
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                self.admit_probe_timeout(&context, probe_timeout)?;
                self.root_authority(&context, &selected_path, false)?;
                if self.path(&context, &selected_path, false)? != selected_path {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Preflight source now resolves to a different native path",
                    ));
                }
                if let Some(id) = upload_id {
                    let (current, _) = self.resolve_upload(&context, &id)?;
                    if current != selected_path {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "Managed input changed during preflight",
                        ));
                    }
                }
                let (mut asset, stamp) = prepared?;
                stamp.revalidate()?;
                asset.display_name = display_name;
                if self.path(&context, Path::new(&asset.identity.path), false)?
                    != Path::new(&asset.identity.path)
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered source now resolves to a different native path",
                    ));
                }
                return self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    value(&asset)?,
                    &[
                        (named("asset", &asset.id)?, value(&asset)?),
                        (
                            format!(
                                "managed-read/{}/{}",
                                hex::encode(Sha256::digest(asset.identity.path.as_bytes())),
                                context.principal
                            ),
                            json!(true),
                        ),
                    ],
                );
            }
            "assets.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Assets,
                &cancellation,
            )?,
            "interchange.ale.export" => {
                let input: nw_domain::interchange::ale::Input = commands::parse(params)?;
                input.validate()?;
                let mut assets = Vec::with_capacity(input.asset_ids.len());
                for id in &input.asset_ids {
                    if cancellation.is_cancelled() {
                        return Err(DomainError::new("CANCELLED", "ALE export was cancelled"));
                    }
                    let asset: Asset = self
                        .store
                        .get(&named("asset", id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    self.path(&context, Path::new(&asset.identity.path), false)?;
                    assets.push(asset);
                }
                value(&nw_domain::interchange::ale::export(&input, &assets)?)?
            }
            nw_domain::reports::registered_inventory::COMMAND => {
                self.registered_inventory(&context, commands::parse(params)?, &cancellation)?
            }
            "assets.inspect" | "chapters.inspect" | "chapters.export" => {
                let (id, include_global_metadata, keep_ranges) =
                    if request.command.id == "chapters.export" {
                        let input: nw_domain::chapters::ExportInput = commands::parse(params)?;
                        (
                            input.asset_id,
                            input.include_global_metadata,
                            input.keep_ranges,
                        )
                    } else {
                        let input: IdInput = commands::parse(params)?;
                        (input.id, false, None)
                    };
                let asset: Asset = self
                    .store
                    .get(&named("asset", &id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                self.path(&context, Path::new(&asset.identity.path), false)?;
                match request.command.id.as_str() {
                    "chapters.inspect" => value(&nw_domain::chapters::inspect(&asset)?)?,
                    "chapters.export" => value(&nw_domain::chapters::export_with_ranges(
                        &asset,
                        include_global_metadata,
                        keep_ranges.as_deref(),
                    )?)?,
                    _ => value(&asset)?,
                }
            }
            "chapters.wave_cues" => {
                let input: IdInput = commands::parse(params)?;
                let key = named("asset", &input.id)?;
                let (asset, record_hash) = self
                    .store
                    .registered_asset_record(&key)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                let path = self.path(&context, Path::new(&asset.identity.path), false)?;
                if path != Path::new(&asset.identity.path) {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered WAVE path changed",
                    ));
                }
                drop(guard);
                let stamp = files::SourceStamp::capture_resolved(&path)?;
                let cues = nw_engine::inspect_wave_cues(&asset, &stamp, &cancellation)?;
                let _guard = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Wave cue delivery was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .as_ref()
                    .is_some_and(|profile| !profile.allows_command(&request.command.id))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Wave cue command grant changed",
                    ));
                }
                self.object(&context, &asset.id, &asset.creator)?;
                if self.path(&context, &path, false)? != path
                    || self.store.project_fact_hash(&key)? != record_hash
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered WAVE authority changed",
                    ));
                }
                stamp.revalidate()?;
                return Ok(Response::success(&request.request_id, cues).bounded());
            }
            "assets.output_suggest" => {
                let input: IdInput = commands::parse(params)?;
                let asset: Asset = self
                    .store
                    .get(&named("asset", &input.id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &asset.id, &asset.creator)?;
                let source = Path::new(&asset.identity.path);
                let parent = self.asset_output_parent(source, policy.as_ref())?;
                let label = if asset.display_name.is_empty() {
                    &asset.identity.path
                } else {
                    &asset.display_name
                };
                let stem = Path::new(label)
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("media")
                    .chars()
                    .filter(|ch| ch.is_alphanumeric() || *ch == '-' || *ch == '_')
                    .take(80)
                    .collect::<String>();
                let extension = source
                    .extension()
                    .and_then(|value| value.to_str())
                    .filter(|value| {
                        value.len() <= 12 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    })
                    .unwrap_or("mkv");
                let output = self.path(
                    &context,
                    &parent.join(format!(
                        "{stem}-clean-{}.{extension}",
                        Uuid::new_v4().simple()
                    )),
                    true,
                )?;
                json!({"output":files::path_text(&output)?})
            }
            "streams.clean.report" => {
                let input: nw_domain::reports::ReportInput = commands::parse(params)?;
                input.validate()?;
                let mut report = nw_domain::reports::ReportBuilder::default();
                for id in &input.asset_ids {
                    if cancellation.is_cancelled() {
                        return Err(DomainError::new("CANCELLED", "Selection report cancelled"));
                    }
                    let asset: Asset = self
                        .store
                        .get(&named("asset", id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    self.path(&context, Path::new(&asset.identity.path), false)?;
                    let label = if asset.display_name.is_empty() {
                        Path::new(&asset.identity.path)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("media")
                    } else {
                        &asset.display_name
                    };
                    report.add(&asset.id, label, &asset.probe.streams, &input.intent)?;
                }
                let current = self.policy(&context)?;
                if current.as_ref().map(|profile| profile.revision)
                    != policy.as_ref().map(|profile| profile.revision)
                {
                    return Err(DomainError::new(
                        "STALE_REVISION",
                        "Access policy changed while building the selection report",
                    ));
                }
                if current
                    .as_ref()
                    .is_some_and(|profile| !profile.allows_command("streams.clean.report"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Selection report command access was revoked",
                    ));
                }
                value(&report.finish()?)?
            }
            "audio.edit" => {
                let input: nw_domain::audio_edit::EditInput = commands::parse(params)?;
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Sample edit review capacity is full")
                    })?;
                drop(guard);
                let (stamp, edit) = runtime.block_on(self.with_dispatch_launch_admission(
                    self.engine()?.inspect_audio_edit(
                        &bound,
                        Path::new(&input.output),
                        input.stream_index,
                        input.pieces,
                        cancellation.clone(),
                    ),
                ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Sample edit review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("audio.edit"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Sample edit review access changed during inspection",
                    ));
                }
                stamp.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Original audio asset changed during sample inspection",
                            ));
                        }
                        engine.audio_edit_plan_at(
                            current,
                            output,
                            edit,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                stamp.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "audio.normalize" => {
                let input: nw_domain::audio_normalization::NormalizeInput =
                    commands::parse(params)?;
                nw_domain::audio_normalization::validate_requests(&input.tracks)?;
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Loudness review capacity is full")
                    })?;
                drop(guard);
                let (tracks, inspected) = runtime.block_on(self.with_dispatch_launch_admission(
                    self.engine()?.inspect_normalization(
                        &bound,
                        &input.tracks,
                        cancellation.clone(),
                    ),
                ))?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Loudness review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("audio.normalize"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Loudness review access changed during measurement",
                    ));
                }
                inspected.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Original normalized audio source changed during measurement",
                            ));
                        }
                        engine.normalization_plan_at(
                            current,
                            output,
                            tracks,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                inspected.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.retime" => {
                let input: nw_domain::video_retime::RetimeInput = commands::parse(params)?;
                let plan = self.prepare_picture_retime(
                    &context,
                    input,
                    "media.retime",
                    &cancellation,
                    &runtime,
                )?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.join" => {
                let input: nw_domain::media_join::JoinInput = commands::parse(params)?;
                input.validate()?;
                let output =
                    files::path_text(&self.path(&context, Path::new(&input.output), true)?)?;
                let inputs = self.registered_join_inputs(&context, &input.inputs_in_order)?;
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Join review capacity is full")
                    })?;
                drop(guard);
                let (primary, join, stamps) = runtime.block_on(
                    self.with_dispatch_launch_admission(self.engine()?.inspect_media_join(
                        inputs,
                        &output,
                        input.audio,
                        input.metadata,
                        cancellation.clone(),
                    )),
                )?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new("CANCELLED", "Join review was cancelled"));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|profile| !profile.allows_command("media.join"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Join command access changed during inspection",
                    ));
                }
                let current = self.registered_join_inputs(&context, &input.inputs_in_order)?;
                for ((reviewed, _), fresh) in join.all(&primary).zip(&current) {
                    if reviewed.identity != fresh.identity
                        || reviewed.source_object != fresh.source_object
                    {
                        return Err(DomainError::new(
                            "SOURCE_CHANGED",
                            "A registered join input changed during inspection",
                        ));
                    }
                }
                for stamp in &stamps {
                    stamp.revalidate()?;
                }
                let plan = self.prepare_native_copy(
                    &context,
                    &primary.id,
                    &output,
                    Default::default(),
                    |engine, first, path| {
                        engine.media_join_plan_at(
                            first,
                            path,
                            join,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.split_plan" => value(&self.prepare_packet_split(
                &context,
                commands::parse(params)?,
                &cancellation,
                &runtime,
            )?)?,
            "media.cut" => {
                let input: nw_domain::packet_cut::CutInput = commands::parse(params)?;
                if let Some(retime) = input.picture_retime()? {
                    drop(guard);
                    let plan = self.prepare_picture_retime(
                        &context,
                        retime,
                        "media.cut",
                        &cancellation,
                        &runtime,
                    )?;
                    let response = Response::success(
                        &request.request_id,
                        value(&self.plan_review(&context, &plan)?)?,
                    )
                    .bounded();
                    if response.ok {
                        self.store.put(&named("plan", &plan.id)?, &plan)?;
                    }
                    return Ok(response);
                }
                let bound: Asset = self
                    .store
                    .get(&named("asset", &input.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(&context, &bound.id, &bound.creator)?;
                self.path(&context, Path::new(&bound.identity.path), false)?;
                self.path(&context, Path::new(&input.output), true)?;
                let permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Packet cut inspection capacity is full")
                    })?;
                drop(guard);
                let inspected = runtime.block_on(
                    self.with_dispatch_launch_admission(self.engine()?.inspect_packet_cut(
                        &bound,
                        input.range,
                        cancellation.clone(),
                    )),
                )?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Packet cut review was cancelled",
                    ));
                }
                if self
                    .policy(&context)?
                    .is_some_and(|policy| !policy.allows_command("media.cut"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "Packet cut access changed during inspection",
                    ));
                }
                inspected.revalidate()?;
                let plan = self.prepare_native_copy(
                    &context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != bound.identity
                            || current.source_object != bound.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Registered cut source changed during inspection",
                            ));
                        }
                        engine.packet_cut_plan_at(
                            current,
                            output,
                            input.range,
                            &context.principal,
                            self.clock.now()?,
                        )
                    },
                )?;
                inspected.revalidate()?;
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                drop(permit);
                return Ok(response);
            }
            "jobs.plan" => {
                let input: nw_domain::config_import::PlanInput = commands::parse(params.clone())?;
                if let Some(mode) = input.job_document.configured_audio_mode() {
                    drop(guard);
                    return self.review_configured_audio(
                        &context,
                        &request.request_id,
                        input,
                        mode,
                        cancellation,
                    );
                }
                let retime = input.job_document.selects_picture_retime();
                let avc = input.job_document.selects_avc_encode();
                let plan = if retime || avc {
                    let asset: Asset = self
                        .store
                        .get(&named("asset", &input.asset_id)?)?
                        .ok_or_else(DomainError::object_not_found)?;
                    self.object(&context, &asset.id, &asset.creator)?;
                    let declared =
                        self.path(&context, input.job_document.imported_source()?, false)?;
                    if declared != Path::new(&asset.identity.path) {
                        return Err(DomainError::new(
                            "JOB_SOURCE_MISMATCH",
                            "The job must use its registered original input path",
                        )
                        .field("job_document.settings.input_path"));
                    }
                    if retime {
                        self.prepare_picture_retime(
                            &context,
                            input.job_document.picture_retime(&asset)?,
                            "jobs.plan",
                            &cancellation,
                            &runtime,
                        )?
                    } else {
                        self.batch_child_command(&context, "media.encode")?;
                        let encode = input.job_document.avc_encode(&asset)?;
                        self.prepare_copy_review(
                            &context,
                            "media.encode",
                            value(&encode)?,
                            now,
                            &cancellation,
                        )?
                    }
                } else {
                    self.prepare_copy_review(&context, "jobs.plan", params, now, &cancellation)?
                };
                let response = Response::success(
                    &request.request_id,
                    value(&self.plan_review(&context, &plan)?)?,
                )
                .bounded();
                if response.ok {
                    self.store.put(&named("plan", &plan.id)?, &plan)?;
                }
                return Ok(response);
            }
            "media.encode" => {
                return self.review_encode(
                    &context,
                    &request.request_id,
                    commands::parse(params)?,
                    now,
                    &cancellation,
                );
            }
            "streams.clean" => {
                let input: CleanInput = commands::parse(params)?;
                if input.overwrite.is_no_replace() {
                    let plan = self.prepare_cleanup(&context, input, now, &cancellation)?;
                    return self.retain_copy_review(&context, &request.request_id, plan);
                }
                let _permit = self
                    .batch_preflights
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| {
                        DomainError::new("RESOURCE_LIMIT", "Cleanup review capacity is full")
                    })?;
                drop(guard);
                let plan = self.prepare_cleanup(&context, input, now, &cancellation)?;
                let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
                if cancellation.is_cancelled() {
                    return Err(DomainError::new(
                        "CANCELLED",
                        "Cleanup review was cancelled",
                    ));
                }
                self.batch_child_command(&context, "streams.clean")?;
                self.object(&context, &plan.source.id, &plan.source.creator)?;
                self.plan_source_path(&context, &plan)?;
                self.plan_output_path(&context, &plan)?;
                return self.retain_copy_review(&context, &request.request_id, plan);
            }
            "subtitles.burn" => {
                let input: nw_domain::subtitle_burn::BurnInput = commands::parse(params)?;
                if input.required_gpu().is_some() {
                    self.require_nvidia_owner(&context)?;
                    drop(guard);
                    let plan = self.compile_subtitle_burn(&context, input, now)?;
                    return self.retain_nvidia_review(
                        &context,
                        &request.request_id,
                        plan,
                        &cancellation,
                    );
                }
                let plan = self.compile_subtitle_burn(&context, input, now)?;
                return self.retain_copy_review(&context, &request.request_id, plan);
            }
            "streams.add"
            | "streams.replace"
            | "streams.extract"
            | "chapters.remove"
            | "chapters.import"
            | "disposition.patch"
            | "metadata.patch"
            | nw_domain::cover_add::COMMAND
            | nw_domain::cover_edit::REMOVE
            | nw_domain::cover_edit::REPLACE
            | nw_domain::video_signaling::COMMAND => {
                let plan = self.prepare_copy_review(
                    &context,
                    &request.command.id,
                    params,
                    now,
                    &cancellation,
                )?;
                return self.retain_copy_review(&context, &request.request_id, plan);
            }
            _ => {
                return self.retained_work(DispatchInput {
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
