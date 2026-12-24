//! Decode and deliver an authorized frame from a committed sequence.
mod scopes;
use super::{
    frame_cache::{CachedEncodedTimeline, CachedFrame, CachedSourceGuard, FrameCacheKey},
    *,
};
use nw_domain::{
    media::{OccurrenceSource, bind_mixed_source, capture_mixed_frame, video_layers},
    preview::{
        self, FrameOrigin, FrameTiming, TimelineFrame, TimelineFrameInput, TimelineObservation,
    },
    projects::{EntityId, ProjectId},
    scopes::ScopeKind,
    time::Rational,
};

struct TimelineFrameData {
    project_id: ProjectId,
    sequence_id: EntityId,
    origin: FrameOrigin,
    bytes: Vec<u8>,
    encoded: Option<CachedEncodedTimeline>,
}

#[derive(Clone, Copy)]
enum FrameOutput {
    Rgba,
    Png,
    Scope(ScopeKind),
    Statistics,
}

impl FrameOutput {
    const fn cache_kind(self) -> u8 {
        match self {
            Self::Rgba => 0,
            Self::Png => 1,
            Self::Scope(ScopeKind::LumaHistogram) => 2,
            Self::Scope(ScopeKind::LumaWaveform) => 3,
            Self::Scope(ScopeKind::RgbParade) => 4,
            Self::Scope(ScopeKind::ChromaVectorscope) => 5,
            Self::Statistics => 6,
        }
    }
}

impl Service {
    #[allow(
        dead_code,
        reason = "Exposed for runtime diagnostics and UI status queries"
    )]
    pub(in crate::runtime) fn frame_cache_stats(&self) -> FrameCacheStats {
        self.frame_cache.stats()
    }
    pub(in crate::runtime) fn timeline_frame(
        &self,
        context: &Context,
        request: &Request,
        input: TimelineFrameInput,
        cancel: CancellationToken,
    ) -> Result<TimelineFrame> {
        let project = &request
            .project
            .as_ref()
            .ok_or_else(|| {
                DomainError::new(
                    "VALIDATION_ERROR",
                    "Timeline preview requires a project context",
                )
            })?
            .id;
        let (revision, at) = (input.revision, input.at);
        let data = self.timeline_frame_data(
            context,
            project,
            input,
            FrameOutput::Rgba,
            cancel,
            #[cfg(test)]
            || {},
        )?;
        Ok(TimelineFrame {
            project_id: data.project_id,
            sequence_id: data.sequence_id,
            revision,
            at,
            origin: data.origin,
            width: preview::WIDTH,
            height: preview::HEIGHT,
            rgba_base64: STANDARD.encode(data.bytes),
        })
    }

    pub(super) fn observe_timeline_frame(
        &self,
        context: &Context,
        project: &ProjectId,
        input: TimelineFrameInput,
        cancel: CancellationToken,
    ) -> Result<StillFile> {
        let data = self.timeline_frame_data(
            context,
            project.as_str(),
            input,
            FrameOutput::Png,
            cancel,
            #[cfg(test)]
            || {},
        )?;
        let encoded = data.encoded.expect("Encoded timeline frame");
        let range = encoded.observation.interval;
        let duration = range.end.checked_sub(range.start)?;
        let source_sha256 = match &encoded.observation.origin {
            FrameOrigin::Registered { source_sha256, .. } => Some(source_sha256.clone()),
            _ => None,
        };
        Ok(StillFile {
            bytes: data.bytes,
            actual_frame_index: None,
            timing: Some(FrameTiming {
                time_base: duration,
                pts: Some(range.start),
                duration: Some(duration),
            }),
            source_sha256,
            component_sha256: encoded.component_sha256,
            graph_sha256: encoded.graph_sha256,
            timeline: Some(encoded.observation),
        })
    }

    #[cfg(test)]
    pub(in crate::runtime) fn timeline_frame_delivery_for_test(
        &self,
        context: &Context,
        project: &str,
        input: TimelineFrameInput,
        cancel: CancellationToken,
        after_delivery_lock: impl FnOnce(),
    ) -> Result<()> {
        self.timeline_frame_data(
            context,
            project,
            input,
            FrameOutput::Rgba,
            cancel,
            after_delivery_lock,
        )
        .map(|_| ())
    }

    fn timeline_frame_data(
        &self,
        context: &Context,
        project: &str,
        input: TimelineFrameInput,
        output: FrameOutput,
        cancel: CancellationToken,
        #[cfg(test)] after_delivery_lock: impl FnOnce(),
    ) -> Result<TimelineFrameData> {
        let read = self.read_project(context, project, ObjectAction::Read)?;
        let capture = capture_mixed_frame(&read, &input.sequence_id, input.revision, input.at)?;
        drop(read);
        let cache_key = FrameCacheKey::new(
            capture.project_id.as_str(),
            capture.sequence_id.as_str(),
            input.revision,
            input.at,
            output.cache_kind(),
        );
        let mut held_source = None;
        let mut source_guard = None;
        let cached_hit = self.frame_cache.get(&cache_key).and_then(|cached| {
            if let Some(guard) = &cached.source_guard {
                let (_, source) = self
                    .registered_project_source(
                        context,
                        &guard.asset_id,
                        guard.stream_index,
                        &cancel,
                    )
                    .ok()?;
                if source.record_hash != guard.record_hash {
                    return None;
                }
                held_source = Some(source);
                source_guard = Some(guard.clone());
            }
            Some((cached.origin, cached.bytes, cached.encoded))
        });
        let (is_cache_hit, origin, bytes, encoded) = if let Some(hit) = cached_hit {
            (true, hit.0, hit.1, hit.2)
        } else {
            let layers = video_layers(&capture, input.at)?;
            let occurrence = layers.base;
            let mut original_source_pts: Option<Rational> = None;
            let mut composition_graph = None;
            let (origin, pixels) = match (occurrence, layers.foreground) {
                (_, Some(foreground)) => {
                    let origin = FrameOrigin::solid_source_over(layers).ok_or_else(|| {
                        DomainError::new("UNSUPPORTED_COMPOSITION", "Missing straight-alpha origin")
                    })?;
                    let background = match layers.base {
                        Some(clip) => clip.solid_rgb().ok_or_else(|| {
                            DomainError::new(
                                "UNSUPPORTED_COMPOSITION",
                                "Missing the validated opaque background color",
                            )
                        })?,
                        None => [0, 0, 0],
                    };
                    let runtime = tokio::runtime::Handle::current();
                    let engine = self.engine()?;
                    let (pixels, graph) = if foreground.uses_generated_alpha_effect() {
                        runtime.block_on(self.with_dispatch_launch_admission(
                            engine.generated_alpha_monitor_rgba(
                                foreground,
                                background,
                                capture.settings.frame_rate,
                                cancel.clone(),
                            ),
                        ))?
                    } else {
                        let (Some(rgb), Some(alpha)) =
                            (foreground.solid_rgb(), foreground.straight_alpha)
                        else {
                            return Err(DomainError::new(
                                "UNSUPPORTED_COMPOSITION",
                                "Missing the validated solid source-over frame",
                            ));
                        };
                        runtime.block_on(self.with_dispatch_launch_admission(
                            engine.source_over_monitor_rgba(
                                background,
                                rgb,
                                alpha,
                                self.root.join("runtime").join("timeline-monitor"),
                                cancel.clone(),
                            ),
                        ))?
                    };
                    composition_graph = graph;
                    (origin, pixels)
                }
                (Some(clip), None) => match &clip.source {
                    OccurrenceSource::Registered {
                        asset_id,
                        stream_index,
                        content_sha256,
                        ..
                    } => {
                        let (_, source) = self.registered_project_source(
                            context,
                            asset_id,
                            *stream_index,
                            &cancel,
                        )?;
                        if source.asset.source_object.is_none() {
                            return Err(DomainError::new(
                                "INVALID_PLAN",
                                "Register the original again to capture its native file identity",
                            ));
                        }
                        let binding =
                            bind_mixed_source(clip, &source.asset, source.record_hash.clone())?;
                        let held = files::SourceStamp::capture_open_resolved(
                            Path::new(&source.asset.identity.path),
                            source.stamp.try_clone_file()?,
                        )?;
                        let (pixels, sampled_pts) = tokio::runtime::Handle::current().block_on(
                            self.with_dispatch_launch_admission(
                                self.engine()?.preview_bound_frame(
                                    &source.asset,
                                    held,
                                    &binding,
                                    clip.source_range.start,
                                    cancel.clone(),
                                ),
                            ),
                        )?;
                        if !matches!(output, FrameOutput::Rgba) {
                            original_source_pts = Some(sampled_pts);
                        }
                        source_guard = Some(CachedSourceGuard {
                            asset_id: asset_id.clone(),
                            stream_index: *stream_index,
                            record_hash: source.record_hash.clone(),
                        });
                        held_source = Some(source);
                        (
                            FrameOrigin::Registered {
                                clip_id: clip.id.clone(),
                                asset_id: asset_id.clone(),
                                source_sha256: content_sha256.clone(),
                                stream_index: *stream_index,
                            },
                            pixels,
                        )
                    }
                    OccurrenceSource::SolidColor {
                        rgb: [red, green, blue],
                    } => (
                        FrameOrigin::SolidColor {
                            clip_id: clip.id.clone(),
                        },
                        [*red, *green, *blue, 255].repeat(preview::WIDTH * preview::HEIGHT),
                    ),
                },
                (None, None) => (
                    FrameOrigin::Gap {},
                    [0, 0, 0, 255].repeat(preview::WIDTH * preview::HEIGHT),
                ),
            };
            let (pixels, effect_graph) = if let Some(clip) = occurrence
                && !clip.picture_effects.is_empty()
            {
                tokio::runtime::Handle::current().block_on(self.with_dispatch_launch_admission(
                    self.engine()?.effect_monitor_rgba(
                        pixels,
                        &clip.picture_effects,
                        clip.editor_source_time(clip.source_range.start)?,
                        self.root.join("runtime").join("timeline-monitor"),
                        cancel.clone(),
                    ),
                ))?
            } else {
                (pixels, composition_graph)
            };
            let (bytes, encoded) = if matches!(output, FrameOutput::Rgba) {
                (pixels, None)
            } else {
                let engine = self.engine()?;
                let runtime = tokio::runtime::Handle::current();
                let scratch = self.root.join("runtime").join("timeline-monitor");
                let (bytes, graph_sha256, monitor_rgba_sha256, statistics) = match output {
                    FrameOutput::Rgba => unreachable!("RGBA output does not launch an encoder"),
                    FrameOutput::Png => {
                        let png = runtime.block_on(self.with_dispatch_launch_admission(
                            engine.encode_monitor_png(pixels, scratch, cancel.clone()),
                        ))?;
                        (png.bytes, png.graph_sha256, None, None)
                    }
                    FrameOutput::Scope(kind) => {
                        let scope = runtime.block_on(self.with_dispatch_launch_admission(
                            engine.monitor_scope(pixels, kind, scratch, cancel.clone()),
                        ))?;
                        (
                            scope.rgba,
                            scope.graph_sha256,
                            Some(scope.monitor_rgba_sha256),
                            None,
                        )
                    }
                    FrameOutput::Statistics => {
                        let measured = runtime.block_on(self.with_dispatch_launch_admission(
                            engine.monitor_signal_statistics(pixels, scratch, cancel.clone()),
                        ))?;
                        (
                            Vec::new(),
                            measured.graph_sha256,
                            Some(measured.monitor_rgba_sha256),
                            Some(measured.statistics),
                        )
                    }
                };
                let graph = if let Some(effect_graph) = effect_graph {
                    serde_json::to_vec(&(&capture, graph_sha256, effect_graph))
                } else {
                    serde_json::to_vec(&(&capture, graph_sha256))
                }
                .map_err(|_| {
                    DomainError::new(
                        "SERIALIZATION_FAILED",
                        "Timeline observation graph identity is unavailable",
                    )
                })?;
                let observation = TimelineObservation {
                    interval: capture.range,
                    origin: origin.clone(),
                    original_source_pts,
                    mapped_source_pts: None,
                };
                (
                    bytes,
                    Some(CachedEncodedTimeline {
                        component_sha256: engine.ffmpeg.sha256.clone(),
                        graph_sha256: nw_domain::projects::hash(&graph),
                        observation,
                        monitor_rgba_sha256,
                        statistics,
                    }),
                )
            };
            (false, origin, bytes, encoded)
        };
        let _guard = browser_segment::lock_media_mutation_observing(
            &self.mutation,
            &cancel,
            || Ok(()),
            || {
                #[cfg(test)]
                self.preflight_started();
            },
        )?;
        #[cfg(test)]
        after_delivery_lock();
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Timeline preview cancelled before delivery",
            ));
        }
        let command = match output {
            FrameOutput::Rgba => "timeline.preview_frame",
            FrameOutput::Png => preview::OBSERVE_COMMAND,
            FrameOutput::Scope(_) => nw_domain::scopes::COMMAND,
            FrameOutput::Statistics => nw_domain::scopes::STATISTICS_COMMAND,
        };
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Timeline preview grant changed during decoding",
            ));
        }
        let read = self.read_project(context, project, ObjectAction::Read)?;
        let current = capture_mixed_frame(&read, &input.sequence_id, input.revision, input.at)?;
        if value(&current)? != value(&capture)? {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project capture changed during timeline preview",
            ));
        }
        drop(read);
        if let Some(source) = held_source {
            self.object(context, &source.asset.id, &source.asset.creator)?;
            let path = self.path(context, Path::new(&source.asset.identity.path), false)?;
            if path != Path::new(&source.asset.identity.path)
                || self
                    .store
                    .project_fact_hash(&named("asset", &source.asset.id)?)?
                    != source.record_hash
            {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source authority differs from the captured asset",
                ));
            }
            source.stamp.revalidate()?;
        }
        if !is_cache_hit {
            self.frame_cache.insert(
                cache_key,
                CachedFrame {
                    bytes: bytes.clone(),
                    origin: origin.clone(),
                    encoded: encoded.clone(),
                    source_guard,
                },
            );
        }
        Ok(TimelineFrameData {
            project_id: capture.project_id,
            sequence_id: capture.sequence_id,
            origin,
            bytes,
            encoded,
        })
    }
}
