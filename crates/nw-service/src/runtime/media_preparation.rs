//! Review original media identities, outputs and execution limits.
use super::{media::browser_segment::lock_media_mutation, *};

impl Service {
    pub(crate) fn prepare_cleanup(
        &self,
        context: &Context,
        input: CleanInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Plan> {
        let asset: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.prepare_cleanup_copy(
            context,
            asset,
            (&input.output, input.overwrite),
            input.execution_limits,
            cancel,
            |engine, asset, output, replacement| match replacement {
                Some(target) => engine.clean_plan_replacing_at(
                    asset,
                    target,
                    &input.intent,
                    input.file_times,
                    &context.principal,
                    now,
                ),
                None => engine.clean_plan_with_file_times_at(
                    asset,
                    output,
                    &input.intent,
                    input.file_times,
                    &context.principal,
                    now,
                ),
            },
        )
    }

    pub(super) fn prepare_cleanup_copy(
        &self,
        context: &Context,
        asset: Asset,
        destination: (&str, nw_domain::plans::CollisionPolicy),
        limits: nw_domain::execution::CleanupLimits,
        cancel: &CancellationToken,
        compile: impl FnOnce(
            &Engine,
            Asset,
            &Path,
            Option<nw_domain::plans::ReviewedReplacement>,
        ) -> Result<Plan>,
    ) -> Result<Plan> {
        let (output, policy) = destination;
        self.admit_execution_limits(context, &limits)?;
        if policy.is_no_replace() {
            return self.prepare_captured_copy(
                context,
                asset,
                output,
                limits,
                |engine, asset, output| compile(engine, asset, output, None),
            );
        }
        self.object(context, &asset.id, &asset.creator)?;
        self.path(context, Path::new(&asset.identity.path), false)?;
        let output = self.authorize_replacement_output(context, Path::new(output))?;
        let parent = files::DirectoryStamp::capture_resolved(
            output.parent().expect("Canonical output has a parent"),
        )?;
        let replacement =
            nw_platform::publication::inspect_replacement_target(&parent, &output, cancel)?
                .map(|(identity, object)| -> Result<_> {
                    Ok(nw_domain::plans::ReviewedReplacement {
                        identity,
                        object,
                        parent: parent.object_identity()?,
                    })
                })
                .transpose()?;
        let plan = compile(self.engine()?, asset, &output, replacement)?;
        self.finalize_copy_review(context, plan, limits)
    }

    pub(super) fn retain_copy_review(
        &self,
        context: &Context,
        request_id: &str,
        plan: Plan,
    ) -> Result<Response> {
        let response =
            Response::success(request_id, value(&self.plan_review(context, &plan)?)?).bounded();
        if response.ok {
            self.store.put(&named("plan", &plan.id)?, &plan)?;
        }
        Ok(response)
    }

    pub(super) fn registered_cover_image(&self, context: &Context, id: &str) -> Result<Asset> {
        nw_domain::projects::validate_id(id)?;
        let image: Asset = self
            .store
            .get(&named("asset", id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &image.id, &image.creator)?;
        self.path(context, Path::new(&image.identity.path), false)?;
        Ok(image)
    }

    pub(super) fn prepare_copy_review(
        &self,
        context: &Context,
        command: &str,
        params: Value,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<Plan> {
        let input = match command {
            nw_domain::cover_add::COMMAND => {
                let input: nw_domain::cover_add::Input = commands::parse(params)?;
                nw_domain::projects::validate_id(&input.asset_id)?;
                let image = self.registered_cover_image(context, &input.image_asset_id)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, primary, output| {
                        engine.cover_add_plan_at(
                            primary,
                            image,
                            output,
                            &context.principal,
                            now,
                            cancel,
                        )
                    },
                );
            }
            nw_domain::cover_edit::REMOVE | nw_domain::cover_edit::REPLACE => {
                use nw_domain::cover_edit::{Edit, RemoveInput, ReplaceInput};
                let (asset, output, edit) = if command == nw_domain::cover_edit::REMOVE {
                    let input: RemoveInput = commands::parse(params)?;
                    (
                        input.asset_id,
                        input.output,
                        Edit::Remove {
                            stream_index: input.stream_index,
                        },
                    )
                } else {
                    let input: ReplaceInput = commands::parse(params)?;
                    let image = self.registered_cover_image(context, &input.image_asset_id)?;
                    let image = nw_domain::cover_add::Cover::from_source(image)?;
                    (
                        input.asset_id,
                        input.output,
                        Edit::Replace {
                            stream_index: input.stream_index,
                            image: Box::new(image),
                        },
                    )
                };
                nw_domain::projects::validate_id(&asset)?;
                return self.prepare_native_copy(
                    context,
                    &asset,
                    &output,
                    Default::default(),
                    |engine, primary, output| {
                        engine.cover_edit_plan_at(
                            primary,
                            output,
                            edit,
                            &context.principal,
                            now,
                            cancel,
                        )
                    },
                );
            }
            "media.encode" => {
                let input: nw_domain::avc_export::EncodeInput = commands::parse(params)?;
                if input.settings.required_gpu().is_some() {
                    return Err(nw_domain::avc_export::unavailable_gpu_route());
                }
                return self.compile_encode(context, input, now);
            }
            nw_domain::video_signaling::COMMAND => {
                use nw_domain::video_signaling::CommandInput;
                return match commands::parse(params)? {
                    CommandInput::Range(input) => self.prepare_native_copy(
                        context,
                        &input.asset_id,
                        &input.output,
                        Default::default(),
                        |engine, source, output| {
                            engine.video_signaling_plan_at(
                                source,
                                output,
                                input.patch,
                                &context.principal,
                                now,
                            )
                        },
                    ),
                    CommandInput::SampleAspectRatio(input) => self.prepare_native_copy(
                        context,
                        &input.asset_id,
                        &input.output,
                        Default::default(),
                        |engine, source, output| {
                            engine.video_sample_aspect_ratio_plan_at(
                                source,
                                output,
                                input.patch,
                                &context.principal,
                                now,
                            )
                        },
                    ),
                };
            }
            "subtitles.burn" => {
                let input: nw_domain::subtitle_burn::BurnInput = commands::parse(params)?;
                if input.required_gpu().is_some() {
                    return Err(nw_domain::avc_export::unavailable_gpu_route());
                }
                return self.compile_subtitle_burn(context, input, now);
            }
            "streams.add" => {
                let input: nw_domain::track_append::AppendInput = commands::parse(params)?;
                if !(1..=nw_domain::track_append::MAX_ADDED_INPUTS).contains(&input.additions.len())
                {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Add 1–4 external audio or subtitle inputs",
                    ));
                }
                let inputs = self.resolve_additions(context, &input.additions)?;
                return self.prepare_native_copy(
                    context,
                    &input.target,
                    &input.output,
                    Default::default(),
                    |engine, primary, output| {
                        engine.append_tracks_plan_at(
                            primary,
                            inputs,
                            output,
                            &context.principal,
                            now,
                            cancel,
                        )
                    },
                );
            }
            "streams.replace" => {
                use nw_domain::track_append::{Metadata, ReplaceInput};

                let input: ReplaceInput = commands::parse(params)?;
                input.validate()?;
                let additions = self.resolve_additions(context, &input.additions)?;
                return self.prepare_native_copy(
                    context,
                    &input.target,
                    &input.output,
                    Default::default(),
                    |engine, primary, output| {
                        if input.remove.is_empty() && matches!(input.metadata, Metadata::Preserve) {
                            return engine.append_tracks_plan_at(
                                primary,
                                additions,
                                output,
                                &context.principal,
                                now,
                                cancel,
                            );
                        }
                        let intent = input.primary_intent(&primary.probe.streams)?;
                        engine.replace_tracks_plan_at(
                            primary,
                            additions,
                            output,
                            &intent,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "jobs.plan" => {
                let input: nw_domain::config_import::PlanInput = commands::parse(params)?;
                if self
                    .policy(context)?
                    .is_some_and(|policy| !policy.allows_command("streams.clean"))
                {
                    return Err(DomainError::new(
                        "PERMISSION_DENIED",
                        "The configuration job also requires current streams.clean access",
                    ));
                }
                let (declared_input, output) = input.job_document.copy_paths()?;
                let declared_input = self.path(context, declared_input, false)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &files::path_text(output)?,
                    Default::default(),
                    |engine, asset, output| {
                        if Path::new(&asset.identity.path) != declared_input.as_path() {
                            return Err(DomainError::new(
                                "JOB_SOURCE_MISMATCH",
                                "The configuration input path must identify the selected registered source",
                            ));
                        }
                        let intent = input.job_document.copy_intent(&asset.probe.streams)?;
                        engine.clean_plan_with_file_times_at(
                            asset, output, &intent, nw_domain::file_times::FileTimeRequest::default(),
                            &context.principal, now,
                        )
                    },
                );
            }
            "streams.extract" => {
                let input: commands::ExtractInput = commands::parse(params)?;
                return self.prepare_native_copy(
                    context,
                    &input.asset_id,
                    &input.output,
                    Default::default(),
                    |engine, asset, output| {
                        engine.extract_plan_at(
                            asset,
                            output,
                            input.stream_index,
                            &context.principal,
                            now,
                        )
                    },
                );
            }
            "chapters.remove" => {
                commands::parse::<nw_domain::chapters::RemoveInput>(params)?.into_cleanup()
            }
            "chapters.import" => {
                commands::parse::<nw_domain::chapters::ImportInput>(params)?.into_cleanup()?
            }
            "disposition.patch" => {
                commands::parse::<nw_domain::dispositions::PatchInput>(params)?.into_cleanup()
            }
            "metadata.patch" => {
                commands::parse::<nw_domain::metadata::PatchInput>(params)?.into_cleanup()
            }
            _ => commands::parse::<CleanInput>(params)?,
        };
        self.prepare_cleanup(context, input, now, cancel)
    }

    fn resolve_additions(
        &self,
        context: &Context,
        additions: &[nw_domain::track_append::Addition],
    ) -> Result<Vec<nw_domain::track_append::AddedInput>> {
        additions
            .iter()
            .cloned()
            .map(|addition| {
                let source: Asset = self
                    .store
                    .get(&named("asset", &addition.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
                addition.resolve(source)
            })
            .collect()
    }

    pub(super) fn prepare_picture_retime(
        &self,
        context: &Context,
        input: nw_domain::video_retime::RetimeInput,
        command: &str,
        cancel: &CancellationToken,
        runtime: &tokio::runtime::Handle,
    ) -> Result<Plan> {
        let access = || -> Result<()> {
            if self.policy(context)?.is_some_and(|profile| {
                !profile.allows_command(command) || !profile.allows_command("media.retime")
            }) {
                return Err(DomainError::new(
                    "PERMISSION_DENIED",
                    "Picture-retime review requires current media.retime access",
                ));
            }
            Ok(())
        };
        access()?;
        let frozen: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &frozen.id, &frozen.creator)?;
        self.path(context, Path::new(&frozen.identity.path), false)?;
        self.path(context, Path::new(&input.output), true)?;
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new("RESOURCE_LIMIT", "Picture retime review capacity is full")
            })?;
        let (stamp, retime) = runtime.block_on(self.engine()?.inspect_video_retime(
            &frozen,
            &input,
            cancel.clone(),
        ))?;
        let _delivery = lock_media_mutation(&self.mutation, cancel, || Ok(()))?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Picture retime review cancelled",
            ));
        }
        access()?;
        stamp.revalidate()?;
        let plan = self.prepare_native_copy(
            context,
            &input.asset_id,
            &input.output,
            Default::default(),
            |engine, current, output| {
                if current.identity != frozen.identity
                    || current.source_object != frozen.source_object
                {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Original retime input changed during observation",
                    ));
                }
                engine.video_retime_plan_at(
                    current,
                    output,
                    retime,
                    &context.principal,
                    self.clock.now()?,
                )
            },
        )?;
        stamp.revalidate()?;
        Ok(plan)
    }

    pub(super) fn registered_join_inputs(
        &self,
        context: &Context,
        ids: &[String],
    ) -> Result<Vec<Asset>> {
        ids.iter()
            .map(|id| {
                let source: Asset = self
                    .store
                    .get(&named("asset", id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
                Ok(source)
            })
            .collect()
    }

    pub(super) fn compile_subtitle_burn(
        &self,
        context: &Context,
        input: nw_domain::subtitle_burn::BurnInput,
        now: u64,
    ) -> Result<Plan> {
        use nw_domain::subtitle_burn::{SubtitleInput, SubtitleSource};
        let subtitle = match &input.subtitle {
            SubtitleInput::Embedded { stream_index } => SubtitleSource::Embedded {
                stream_index: *stream_index,
            },
            SubtitleInput::External { asset_id } => {
                let source: Asset = self
                    .store
                    .get(&named("asset", asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.object(context, &source.id, &source.creator)?;
                self.path(context, Path::new(&source.identity.path), false)?;
                SubtitleSource::External {
                    source: Box::new(source),
                }
            }
        };
        let asset = input.asset_id.clone();
        let output_path = input.output.clone();
        self.prepare_native_copy(
            context,
            &asset,
            &output_path,
            Default::default(),
            |engine, source, output| {
                engine.subtitle_burn_plan_at(
                    source,
                    output,
                    input,
                    subtitle,
                    &context.principal,
                    now,
                )
            },
        )
    }

    pub(super) fn prepare_native_copy(
        &self,
        context: &Context,
        asset_id: &str,
        output: &str,
        limits: nw_domain::execution::CleanupLimits,
        compile: impl FnOnce(&Engine, Asset, &Path) -> Result<Plan>,
    ) -> Result<Plan> {
        self.admit_execution_limits(context, &limits)?;
        let asset: Asset = self
            .store
            .get(&named("asset", asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.prepare_captured_copy(context, asset, output, limits, compile)
    }

    pub(super) fn prepare_captured_copy(
        &self,
        context: &Context,
        asset: Asset,
        output: &str,
        limits: nw_domain::execution::CleanupLimits,
        compile: impl FnOnce(&Engine, Asset, &Path) -> Result<Plan>,
    ) -> Result<Plan> {
        self.object(context, &asset.id, &asset.creator)?;
        self.path(context, Path::new(&asset.identity.path), false)?;
        let output = self.path(context, Path::new(output), true)?;
        let plan = compile(self.engine()?, asset, &output)?;
        self.finalize_copy_review(context, plan, limits)
    }

    fn finalize_copy_review(
        &self,
        context: &Context,
        mut plan: Plan,
        limits: nw_domain::execution::CleanupLimits,
    ) -> Result<Plan> {
        plan.execution_limits = Some(limits);
        let rights = plan
            .required_rights
            .as_mut()
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Planner omitted execution rights"))?;
        rights.data_root = self.store.root_id().into();
        if Path::new(&plan.source.identity.path).starts_with(self.root.join("assets")) {
            rights.source_read.purpose = nw_domain::plans::SourcePurpose::CreatorBoundManaged {
                principal: context.principal.clone(),
            };
        }
        plan.creation_audit
            .as_mut()
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Planner omitted creation audit"))?
            .policy_revision = self.policy(context)?.as_ref().map_or(0, |p| p.revision);
        plan.hash = nw_engine::plan_digest(&plan)?;
        Ok(plan)
    }
    pub(super) fn admit_probe_timeout(
        &self,
        context: &Context,
        probe: nw_domain::execution::DeadlinePolicy,
    ) -> Result<()> {
        self.admit_execution_limits(
            context,
            &nw_domain::execution::CleanupLimits {
                probe,
                ..nw_domain::execution::CleanupLimits::default()
            },
        )
    }
    pub(super) fn admit_execution_limits(
        &self,
        context: &Context,
        limits: &nw_domain::execution::CleanupLimits,
    ) -> Result<()> {
        limits.validate()?;
        if limits.has_disabled() && self.policy(context)?.is_some() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Disabled cleanup deadlines require protected native-owner authority",
            ));
        }
        Ok(())
    }
}
