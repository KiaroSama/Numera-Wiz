//! Review and control retained jobs and batches.
use super::*;

impl Service {
    pub(in crate::runtime) fn retained_work(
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
            params,
            ..
        } = input;
        let result = match request.command.id.as_str() {
            "streams.clean.batch_plan" => {
                let input: nw_domain::batches::CleanBatchInput = commands::parse(params)?;
                let plan = self.prepare_batch(&context, input, now, &cancellation)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "media.encode_folder_plan" => value(&self.prepare_folder_encode(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "streams.clean.folder_batch_plan" => value(&self.prepare_folder_batch(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "streams.extract.batch_plan" => {
                let input: nw_domain::batches::ExtractBatchInput = commands::parse(params)?;
                let plan = self.prepare_extract_batch(&context, input, now, &cancellation)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "streams.extract.folder_batch_plan" => value(&self.prepare_folder_extraction(
                &context,
                commands::parse(params)?,
                now,
                &cancellation,
            )?)?,
            "batches.plan_inspect" => {
                let input: IdInput = commands::parse(params)?;
                let plan = self.read_batch_plan(&context, &input.id, ObjectAction::Read)?;
                value(&self.batch_review(&context, &plan)?)?
            }
            "batches.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Batches,
                &cancellation,
            )?,
            "batches.inspect" => {
                let input: IdInput = commands::parse(params)?;
                value(&self.inspect_batch(&context, &input.id)?)?
            }
            "batches.submit" => {
                let _preflight_permit =
                    self.batch_preflights
                        .clone()
                        .try_acquire_owned()
                        .map_err(|_| {
                            DomainError::new(
                                "RESOURCE_LIMIT",
                                "Batch preflight capacity reached; retry the same request",
                            )
                        })?;
                let input: nw_domain::batches::SubmitBatchInput = commands::parse(params)?;
                let plan = self.read_batch_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                if plan.hash != input.plan_hash {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Batch hash differs from the reviewed submission",
                    ));
                }
                self.batch_child_command(&context, "jobs.submit")?;
                plan.admits_submission()?;
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = self.prepare_batch_submission(&context, &plan, now, &cancellation);
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                let current =
                    self.read_batch_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                if current.hash != plan.hash {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Batch changed while preparing acceptance",
                    ));
                }
                let prepared = prepared?;
                self.revalidate_batch_submission(&context, &current, &prepared, self.clock.now()?)?;
                let admitted = current
                    .items
                    .iter()
                    .filter(|item| item.plan.is_some())
                    .count();
                if self
                    .pending
                    .load(Ordering::Acquire)
                    .saturating_add(admitted)
                    > 128
                {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        "Durable job queue cannot admit this whole batch",
                    ));
                }
                let policy = self.policy(&context)?;
                let batch = nw_domain::batches::Batch {
                    schema_version: 1,
                    id: Uuid::new_v4().to_string(),
                    creator: context.principal.clone(),
                    plan_id: current.id.clone(),
                    plan_hash: current.hash.clone(),
                    members: current
                        .items
                        .iter()
                        .map(|item| nw_domain::batches::BatchMember {
                            index: item.index,
                            job_id: item.plan.as_ref().map(|_| Uuid::new_v4().to_string()),
                        })
                        .collect(),
                    accepted_at: self.clock.now()?.to_string(),
                };
                let authorization = ExecutionAuthorization {
                    principal: context.principal.clone(),
                    profile: context.profile.clone(),
                    revision: policy.as_ref().map_or(0, |profile| profile.revision),
                };
                let response = self.store.accept_batch_with_clock(
                    &context.principal,
                    &request,
                    &current,
                    &batch,
                    &authorization,
                    || self.clock.now(),
                )?;
                // Retain the same acceptance guard through scheduling/reservation.
                for member in &batch.members {
                    if let Some(id) = &member.job_id
                        && let Err(error) = self.schedule(id.clone())
                    {
                        tracing::error!(target: crate::runtime::LOG_TARGET, code=%error.code,batch_id=%batch.id,"Batch acceptance is durable; restart resumes retained queued children");
                    }
                }
                return Ok(response);
            }
            "batches.cancel" => {
                let input: IdInput = commands::parse(params)?;
                self.batch_child_command(&context, "jobs.cancel")?;
                let (batch, _plan) = self.read_batch(&context, &input.id, ObjectAction::Control)?;
                let mut patches = Vec::new();
                let mut outcomes = Vec::new();
                for member in &batch.members {
                    let Some(id) = &member.job_id else { continue };
                    let job = self.store.inspect_job(id)?;
                    self.object_action(
                        &context,
                        ObjectKind::Job,
                        id,
                        &job.creator,
                        ObjectAction::Control,
                    )?;
                    let requested = matches!(
                        job.state,
                        JobState::Queued | JobState::Running | JobState::Verifying
                    );
                    if requested {
                        patches.push(nw_domain::batches::CancelMember {
                            job_id: id.clone(),
                            expected_state: job.state.clone(),
                        });
                    }
                    let reason = if job.state == JobState::Publishing {
                        "publication_committed"
                    } else if job.state.terminal() {
                        "already_terminal"
                    } else {
                        "request_accepted"
                    };
                    outcomes.push(json!({"index":member.index,"job_id":id,"state":if job.state == JobState::Queued { JobState::Cancelled } else { job.state },"cancel_requested":requested,"reason":reason}));
                }
                let response = self.store.cancel_batch_with_clock(
                    &context.principal,
                    &request,
                    &batch,
                    &patches,
                    json!({"batch_id":batch.id,"members":outcomes}),
                    || self.clock.now(),
                )?;
                for patch in &patches {
                    if let Some(token) = self
                        .cancellations
                        .lock()
                        .map_err(|_| lock_error())?
                        .get(&patch.job_id)
                    {
                        token.cancel();
                    }
                }
                return Ok(response);
            }
            "plans.inspect" => {
                let input: IdInput = commands::parse(params)?;
                let raw: Value = self
                    .store
                    .get(&named("plan", &input.id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object_action(
                    &context,
                    ObjectKind::Plan,
                    &input.id,
                    raw.get("creator")
                        .and_then(Value::as_str)
                        .or_else(|| {
                            (raw["payload_kind"] == "media_v2")
                                .then(|| raw["payload"]["principal"].as_str())
                                .flatten()
                        })
                        .unwrap_or_default(),
                    ObjectAction::Read,
                )?;
                if raw.get("envelope_version").is_some() || raw.get("payload_kind").is_some() {
                    let plan = nw_domain::media_execution::decode_reviewed_media_plan(
                        &serde_json::to_string(&raw)
                            .map_err(|error| DomainError::new("INVALID_PLAN", error.to_string()))?,
                    )?;
                    let (id, project, response) = match &plan {
                        nw_domain::media_execution::ReviewedMediaPlan::V1(plan) => (
                            &plan.id,
                            &plan.payload.capture.project_id,
                            value(plan.as_ref())?,
                        ),
                        nw_domain::media_execution::ReviewedMediaPlan::V2(plan) => (
                            &plan.id,
                            &plan.payload.capture.project_id,
                            value(plan.as_ref())?,
                        ),
                    };
                    if id != &input.id {
                        return Err(DomainError::new("INVALID_PLAN", "Media plan key differs"));
                    }
                    self.read_project(&context, project.as_str(), ObjectAction::Read)?;
                    return Ok(Response::success(&request.request_id, response).bounded());
                }
                let plan = self.read_plan(&context, &input.id, ObjectAction::Read)?;
                value(&self.plan_review(&context, &plan)?)?
            }
            "jobs.submit" => {
                if params.get("media_plan_json").is_some() {
                    return self.submit_media(context, request, cancellation, guard);
                }
                let input: SubmitInput = commands::parse(params)?;
                let plan = self.read_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                self.guard_nvidia_submission(&context, &plan)?;
                self.admit_execution_limits(
                    &context,
                    &plan.execution_limits.clone().unwrap_or_default(),
                )?;
                if plan.hash != input.plan_hash
                    || plan.expires_at.parse::<u64>().unwrap_or(0) <= now
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Plan hash or expiry does not match the reviewed submission",
                    ));
                }
                self.plan_source_path(&context, &plan)?;
                self.path(&context, Path::new(&plan.output), true)?;
                files::revalidate_output(&plan.output)?;
                let output_parent = nw_engine::output_parent_stamp(&plan)?;
                drop(guard);
                #[cfg(test)]
                self.preflight_started();
                let prepared = (|| -> Result<_> {
                    let engine = self.engine()?;
                    engine.validate_plan(&plan)?;
                    self.revalidate_nvidia_binding(&plan, &cancellation)?;
                    let source =
                        files::SourceStamp::capture_resolved(Path::new(&plan.source.identity.path))
                            .map_err(|_| {
                                DomainError::new(
                                    "SOURCE_CHANGED",
                                    "Reviewed source changed before preflight",
                                )
                            })?;
                    source.require_object(plan.source.source_object.as_ref().ok_or_else(
                        || {
                            DomainError::new(
                                "INVALID_PLAN",
                                "Original source object identity is missing",
                            )
                        },
                    )?)?;
                    let ffmpeg = files::SourceStamp::capture_resolved(Path::new(&plan.ffmpeg.path))
                        .map_err(|_| {
                            DomainError::new(
                                "COMPONENT_CHANGED",
                                "Reviewed FFmpeg component changed before preflight",
                            )
                        })?;
                    let ffprobe =
                        files::SourceStamp::capture_resolved(Path::new(&plan.ffprobe.path))
                            .map_err(|_| {
                                DomainError::new(
                                    "COMPONENT_CHANGED",
                                    "Reviewed ffprobe component changed before preflight",
                                )
                            })?;
                    files::revalidate(&plan.source.identity, &cancellation)?;
                    let mut additions = Vec::new();
                    for dependency in plan.external_sources() {
                        let identity = &dependency.identity;
                        let object = dependency.source_object.as_ref().ok_or_else(|| {
                            DomainError::new(
                                "INVALID_PLAN",
                                "External source native identity is absent",
                            )
                        })?;
                        let stamp =
                            files::SourceStamp::capture_resolved(Path::new(&identity.path))?;
                        stamp.require_object(object)?;
                        files::revalidate(identity, &cancellation)?;
                        stamp.revalidate()?;
                        additions.push(stamp);
                    }
                    if let Some(burn) = &plan.subtitle_burn {
                        let font =
                            files::SourceStamp::capture_resolved(Path::new(&burn.font.path))?;
                        font.require_object(&burn.font_object)?;
                        additions.push(font);
                    }
                    for component in [&plan.ffmpeg, &plan.ffprobe]
                        .into_iter()
                        .chain(plan.subtitle_burn.iter().map(|burn| &burn.font))
                    {
                        files::revalidate(component, &cancellation).map_err(|error| {
                            if error.code == "SOURCE_CHANGED" {
                                DomainError::new(
                                    "COMPONENT_CHANGED",
                                    "Reviewed component bytes changed during preflight",
                                )
                            } else {
                                error
                            }
                        })?;
                    }
                    source.revalidate()?;
                    ffmpeg.revalidate()?;
                    ffprobe.revalidate()?;
                    output_parent.revalidate()?;
                    Ok((source, ffmpeg, ffprobe, output_parent, additions))
                })();
                let accept_guard = self.mutation.lock().map_err(|_| lock_error())?;
                if let Some(replay) =
                    self.refresh_acceptance(&context, &request, &cancellation, &accept_guard)?
                {
                    return Ok(replay);
                }
                let current = self.read_plan(&context, &input.plan_id, ObjectAction::Submit)?;
                self.guard_nvidia_submission(&context, &current)?;
                if current.hash != plan.hash
                    || nw_engine::plan_digest(&current)? != plan.hash
                    || plan.expires_at.parse::<u64>().unwrap_or(0) <= self.clock.now()?
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Reviewed plan changed or expired during preflight",
                    ));
                }
                self.plan_source_path(&context, &plan)?;
                self.path(&context, Path::new(&plan.output), true)?;
                files::revalidate_output(&plan.output)?;
                let policy = self.policy(&context)?;
                let (source, ffmpeg, ffprobe, output_parent, additions) = prepared?;
                output_parent.revalidate()?;
                source.revalidate()?;
                for source in additions {
                    source.revalidate()?;
                }
                for component in [ffmpeg, ffprobe] {
                    component.revalidate().map_err(|_| {
                        DomainError::new(
                            "COMPONENT_CHANGED",
                            "Reviewed component identity changed before acceptance",
                        )
                    })?;
                }
                if self.pending.load(Ordering::Acquire) >= 128 {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        "Durable job queue budget reached",
                    ));
                }
                let id = Uuid::new_v4().to_string();
                let job = Job {
                    native_nvidia_closure: None,
                    remux_progress: None,
                    progress: None,
                    file_times: None,
                    id: id.clone(),
                    creator: context.principal.clone(),
                    plan,
                    state: JobState::Queued,
                    prepared_argv: None,
                    prepared_stages: Vec::new(),
                    owned_staging: None,
                    artifact: None,
                    verification: None,
                    error: None,
                };
                let authorization = ExecutionAuthorization {
                    principal: context.principal.clone(),
                    profile: context.profile,
                    revision: policy.as_ref().map_or(0, |profile| profile.revision),
                };
                let response = self.store.commit_with_clock(
                    &context.principal,
                    &request,
                    || self.clock.now(),
                    json!({"job_id":id,"state":"queued"}),
                    &[
                        (named("job", &id)?, value(&job)?),
                        (named("job-auth", &id)?, value(&authorization)?),
                    ],
                )?;
                if let Err(error) = self.schedule(id) {
                    tracing::error!(target: crate::runtime::LOG_TARGET, code=%error.code,"Job acceptance is durable; restart the owner to resume the retained queued job");
                }
                return Ok(response);
            }
            "jobs.inspect" => {
                let input: IdInput = commands::parse(params)?;
                let job = self.store.inspect_execution(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    job.id(),
                    job.creator(),
                    ObjectAction::Read,
                )?;
                match job {
                    nw_domain::media_execution::StoredJob::Legacy(job) => {
                        value(&self.job_view(&context, &job)?)?
                    }
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        self.media_job_view(&job)
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        self.mixed_job_view(&job)
                    }
                }
            }
            "jobs.list" => self.inventory_page(
                &context,
                commands::parse(params)?,
                read_model::InventoryKind::Jobs,
                &cancellation,
            )?,
            "jobs.cancel" => {
                let input: IdInput = commands::parse(params)?;
                let execution = self.store.inspect_execution(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    execution.id(),
                    execution.creator(),
                    ObjectAction::Control,
                )?;
                let media_cancel = match execution {
                    nw_domain::media_execution::StoredJob::MediaV1(job) => {
                        Some(self.store.cancel_media_with_clock(
                            &context.principal,
                            &request,
                            &job.id,
                            || self.clock.now(),
                        )?)
                    }
                    nw_domain::media_execution::StoredJob::MediaV2(job) => {
                        Some(self.store.cancel_mixed_with_clock(
                            &context.principal,
                            &request,
                            &job.id,
                            || self.clock.now(),
                        )?)
                    }
                    nw_domain::media_execution::StoredJob::Legacy(_) => None,
                };
                if let Some(response) = media_cancel {
                    if let Some(token) = self
                        .cancellations
                        .lock()
                        .map_err(|_| lock_error())?
                        .get(&input.id)
                    {
                        token.cancel();
                    }
                    return Ok(response);
                }
                let mut job = self.store.inspect_job(&input.id)?;
                self.object_action(
                    &context,
                    ObjectKind::Job,
                    &job.id,
                    &job.creator,
                    ObjectAction::Control,
                )?;
                if job.state == JobState::Publishing {
                    return Err(DomainError::new(
                        "CANCELLATION_TOO_LATE",
                        "The durable publication fence has committed",
                    ));
                }
                if job.state == JobState::Queued {
                    job.state = JobState::Cancelled;
                }
                let response = self.store.commit_with_clock(&context.principal, &request, || self.clock.now(), json!({"job_id":job.id,"state":job.state,"cancel_requested":!job.state.terminal()}), &[(named("cancel", &job.id)?, json!(true)), (named("job", &job.id)?, value(&job)?)])?;
                if let Some(token) = self
                    .cancellations
                    .lock()
                    .map_err(|_| lock_error())?
                    .get(&job.id)
                {
                    token.cancel();
                }
                return Ok(response);
            }
            _ => {
                return Err(DomainError::new(
                    "UNKNOWN_COMMAND",
                    "Registered operation has no handler",
                ));
            }
        };
        Ok(Response::success(&request.request_id, result))
    }
}
