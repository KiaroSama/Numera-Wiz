//! Lower human options to the canonical request and enforce its wire budget.
use super::*;
use nw_domain::mux::Stream;

pub fn prepare(command: Command) -> Result<Request> {
    let request = match command {
        Command::Projects(command) => command.prepare()?,
        Command::Bins(command) => command.prepare()?,
        Command::Sequences(command) => command.prepare()?,
        Command::Timeline(command) => command.prepare()?,
        Command::Clips(command) => command.prepare()?,
        Command::Tracks(command) => command.prepare()?,
        Command::Markers(command) => command.prepare()?,
        Command::History(command) => command.prepare()?,
        Command::Events(command) => command.prepare()?,
        Command::Shortcuts(Shortcuts::Inspect) => query(nw_domain::shortcuts::INSPECT, json!({})),
        Command::Shortcuts(Shortcuts::Update {
            keymap,
            expected_revision,
            identity,
        }) => {
            let keymap: nw_domain::shortcuts::Keymap = commands::parse(document(&keymap)?)?;
            keymap.validate()?;
            let input = nw_domain::shortcuts::Update {
                keymap,
                expected_revision: nw_domain::projects::Revision::parse(&expected_revision)?,
            };
            let mut request = query(nw_domain::shortcuts::UPDATE, serde_json::to_value(input)?);
            identity.apply(&mut request)?;
            request
        }
        Command::Interchange(Interchange::ExportAle {
            asset, frame_rate, ..
        }) => query(
            "interchange.ale.export",
            json!({"asset_ids":asset,"frame_rate":frame_rate}),
        ),
        Command::Chapters(Chapters::Inspect { asset }) => {
            query("chapters.inspect", json!({"id":asset}))
        }
        Command::Chapters(Chapters::WaveCues { asset }) => {
            query("chapters.wave_cues", json!({"id":asset}))
        }
        Command::Chapters(Chapters::Export {
            asset,
            include_global_metadata,
            keep_ranges,
            ..
        }) => {
            let mut params =
                json!({"asset_id":asset,"include_global_metadata":include_global_metadata});
            if let Some(path) = keep_ranges {
                let ranges: Vec<nw_domain::time::TimeRange> = commands::parse(document(&path)?)?;
                params["keep_ranges"] = json!(ranges);
            }
            query("chapters.export", params)
        }
        Command::Chapters(Chapters::Remove { asset, out }) => query(
            "chapters.remove",
            json!({"asset_id":asset,"output":native_path(&out)?}),
        ),
        Command::Chapters(Chapters::Import {
            asset,
            out,
            ffmetadata,
            include_global_metadata,
        }) => {
            let limit = nw_domain::chapters::MAX_TEXT_BYTES;
            let mut bytes = Vec::new();
            std::fs::File::open(ffmetadata)?
                .take((limit + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > limit {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "FFmetadata document exceeds 64 KiB",
                )
                .into());
            }
            let ffmetadata = String::from_utf8(bytes).map_err(|_| {
                DomainError::new("INVALID_CHAPTERS", "FFmetadata document must be UTF-8")
            })?;
            query(
                "chapters.import",
                json!({"asset_id":asset,"output":native_path(&out)?,"ffmetadata":ffmetadata,"include_global_metadata":include_global_metadata}),
            )
        }
        Command::Metadata(Metadata::Patch { asset, out, patch }) => {
            let patch: nw_domain::metadata::Patch = commands::parse(document(&patch)?)?;
            query(
                "metadata.patch",
                json!({"asset_id":asset,"output":native_path(&out)?,"patch":patch}),
            )
        }
        Command::VideoSignaling(VideoSignaling::Inspect { asset, stream }) => query(
            nw_domain::video_signaling::inspect::COMMAND,
            json!({"asset_id":asset,"stream_index":stream}),
        ),
        Command::VideoSignaling(VideoSignaling::Estimate {
            asset,
            stream,
            stride,
        }) => {
            use nw_domain::video_signaling::estimate::{COMMAND, Input};
            let input = Input {
                asset_id: asset,
                stream_index: stream,
                stride,
            };
            input.validate()?;
            query(COMMAND, serde_json::to_value(input)?)
        }
        Command::VideoSignaling(VideoSignaling::Patch {
            asset,
            out,
            stream,
            range,
        }) => {
            use nw_domain::video_signaling::{COMMAND, Input, Patch, Range};
            let input = Input {
                asset_id: asset,
                output: native_path(&out)?,
                patch: Patch::SignalOnly {
                    stream_index: stream,
                    range: match range {
                        CliSignalRange::Limited => Range::Limited,
                        CliSignalRange::Full => Range::Full,
                    },
                },
            };
            query(COMMAND, serde_json::to_value(input)?)
        }
        Command::VideoSignaling(VideoSignaling::PatchSar {
            asset,
            out,
            stream,
            sar,
        }) => {
            use nw_domain::video_signaling::{
                COMMAND,
                sar::{Input, Patch, parse_ratio},
            };
            let input = Input {
                asset_id: asset,
                output: native_path(&out)?,
                patch: Patch::SignalSampleAspectRatio {
                    stream_index: stream,
                    sample_aspect_ratio: parse_ratio(&sar)?,
                },
            };
            query(COMMAND, serde_json::to_value(input)?)
        }
        Command::Disposition(Disposition::Patch {
            asset,
            out,
            stream,
            add,
            remove,
            clear_all,
            exclusive_default,
        }) => {
            let patch = nw_domain::dispositions::Patch {
                stream,
                add,
                remove,
                clear_all,
                exclusive_default,
            };
            query(
                "disposition.patch",
                json!({"asset_id":asset,"output":native_path(&out)?,"patch":patch}),
            )
        }
        Command::Media(command) => super::media_requests::media(command)?,
        Command::Previews(command) => super::media_requests::previews(command)?,
        Command::Assets(Assets::Register {
            path,
            probe,
            identity,
        }) => {
            let mut params = json!({"path":native_path(&path)?});
            probe.apply(&mut params)?;
            let mut request = query("assets.register", params);
            identity.apply(&mut request)?;
            request
        }
        Command::Assets(Assets::ImportAndPlace {
            context,
            path,
            upload_id,
            sequence,
            track,
            stream_index,
            source_start,
            source_end,
            at,
            probe,
        }) => {
            use nw_domain::projects::import_place as model;
            let mut media = json!({
                "path":path.as_deref().map(native_path).transpose()?,
                "upload_id":upload_id,
            });
            probe.apply(&mut media)?;
            let input = model::Input {
                media: nw_domain::commands::parse(media)?,
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                track_id: nw_domain::projects::EntityId::parse(track)?,
                stream_index,
                source_range: nw_domain::projects::SourceSpan {
                    start: projects::rational(&source_start)?,
                    end: projects::rational(&source_end)?,
                },
                sequence_start: projects::rational(&at)?,
            };
            input.validate()?;
            context.request(model::COMMAND, serde_json::to_value(input)?)?
        }
        Command::Assets(Assets::RegisterFolder {
            path,
            recursive,
            exclude_relative,
            companion_policy,
            probe,
            identity,
        }) => {
            let mut params = json!({"path":native_path(&path)?,"recursive":recursive,"exclude_relative":exclude_relative,"companion_policy":companion_policy});
            probe.apply(&mut params)?;
            let input: nw_domain::ingest::RegisterFolderInput = commands::parse(params.clone())?;
            input.validate()?;
            let mut request = query("assets.register_folder", params);
            identity.apply(&mut request)?;
            request
        }
        Command::Assets(Assets::FolderInspect { id }) => {
            query("assets.folder_inspect", json!({"id":id}))
        }
        Command::Assets(Assets::List { page }) => query("assets.list", page.params()),
        Command::Assets(Assets::Inspect { id }) => query("assets.inspect", json!({"id":id})),
        Command::Assets(Assets::Query {
            context,
            bin,
            filter,
            descending,
            preset,
            limit,
            cursor,
        }) => {
            use nw_domain::projects::{EntityId, asset_query};
            let filter = filter
                .map(|file| -> Result<asset_query::Filter> {
                    let filter: asset_query::Filter = commands::parse(document(&file)?)?;
                    filter.validate()?;
                    Ok(filter)
                })
                .transpose()?;
            let mut params = json!({"bin_id":bin.map(EntityId::parse).transpose()?,
                "filter":filter,"limit":limit,"cursor":cursor});
            if descending {
                params["sort"] = json!(asset_query::Sort::NameDesc);
            }
            if let Some(preset) = preset {
                params["preset_id"] = json!(EntityId::parse(preset)?);
            }
            projects::read_request(context, asset_query::COMMAND, params)?
        }
        Command::Assets(Assets::ViewPresets { command }) => asset_presets::prepare(command)?,
        Command::Assets(Assets::Timecode {
            project,
            revision,
            clip,
        }) => {
            use nw_domain::projects::{EntityId, Revision, source_timecode};
            nw_domain::projects::validate_id(&project)?;
            let selection = source_timecode::Input {
                clip_id: EntityId::parse(clip)?,
                revision: Revision::parse(&revision)?,
            };
            let mut request = query(source_timecode::COMMAND, json!(selection));
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::UpdateTimecode {
            context,
            source,
            asset,
            start,
            rate,
            drop_frame,
            tape,
            reset,
        }) => {
            use nw_domain::projects::{EntityId, invalid, source_timecode as timecode};
            let change = if reset {
                timecode::Change::Reset
            } else {
                timecode::Change::Set {
                    origin: timecode::Origin::from_text(
                        start
                            .as_deref()
                            .ok_or_else(|| invalid("Choose a project start timecode"))?,
                        drop_frame,
                    )?,
                    rate: projects::rational(
                        rate.as_deref()
                            .ok_or_else(|| invalid("Use the declared picture stream rate"))?,
                    )?,
                    tape_name: tape,
                }
            };
            let input = timecode::UpdateInput {
                source_binding_id: EntityId::parse(source)?,
                asset_id: EntityId::parse(asset)?,
                change,
            };
            input.interpretation()?;
            context.request(timecode::UPDATE, json!(input))?
        }
        Command::Assets(Assets::ScanAvailability {
            project,
            revision,
            source_ids,
        }) => {
            use nw_domain::projects::{EntityId, Revision, source_availability as model};
            nw_domain::projects::validate_id(&project)?;
            let selection = model::Input {
                revision: Revision::parse(&revision)?,
                source_ids: source_ids
                    .into_iter()
                    .map(EntityId::parse)
                    .collect::<nw_domain::Result<_>>()?,
            };
            selection.validate()?;
            let mut request = query(model::COMMAND, json!(selection));
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::Metadata {
            project,
            revision,
            asset,
        }) => {
            use nw_domain::projects::{self as model, asset_log};
            model::validate_id(&project)?;
            let selection = asset_log::InspectInput {
                asset_id: model::EntityId::parse(asset)?,
                revision: model::Revision::parse(&revision)?,
            };
            let mut request = query(asset_log::INSPECT, json!(selection));
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::UpdateLabels {
            context,
            target_ids,
            label_id,
        }) => {
            use nw_domain::projects::{EntityId, asset_labels};
            let input = asset_labels::UpdateInput {
                target_ids: target_ids
                    .into_iter()
                    .map(EntityId::parse)
                    .collect::<nw_domain::Result<_>>()?,
                label_id: asset_labels::LabelId::parse(&label_id)?,
            };
            input.validate()?;
            context.request(asset_labels::UPDATE, json!(input))?
        }
        Command::Assets(Assets::UpdateMetadata {
            context,
            asset,
            file,
        }) => {
            use nw_domain::projects::{EntityId, asset_log};
            let fields: asset_log::Fields = commands::parse(document(&file)?)?;
            fields.validate()?;
            context.request(
                asset_log::UPDATE,
                json!(asset_log::UpdateInput {
                    asset_id: EntityId::parse(asset)?,
                    fields
                }),
            )?
        }
        Command::Assets(Assets::RelinkReview {
            project,
            revision,
            source,
            candidate_asset,
        }) => {
            use nw_domain::projects::{self as model, relink};
            model::validate_id(&project)?;
            let input = relink::ReviewInput {
                source_id: model::EntityId::parse(source)?,
                candidate_asset_id: candidate_asset,
                revision: model::Revision::parse(&revision)?,
            };
            input.validate()?;
            let mut request = query(relink::REVIEW, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::Relink { context, review }) => {
            use nw_domain::projects::{self as model, relink};
            let raw = document(&review)?;
            let proof = if raw.get("ok").is_some() {
                let response: Response = commands::parse(raw)?;
                if !response.ok || response.error.is_some() || response.receipt_id.is_some() {
                    return Err(model::invalid("Relink requires a successful review query").into());
                }
                response
                    .result
                    .ok_or_else(|| model::invalid("Relink response contains no review"))?
            } else {
                raw
            };
            let review: relink::Review = commands::parse(proof)?;
            if review.schema_version != 1
                || review.project_id.as_str() != context.project
                || review.revision != model::Revision::parse(&context.expected_revision)?
            {
                return Err(model::invalid(
                    "Relink review belongs to another project, revision or schema",
                )
                .into());
            }
            let input = review.approval();
            input.validate()?;
            context.request(relink::APPLY, serde_json::to_value(input)?)?
        }
        Command::Assets(Assets::Output { id }) => query("assets.output_suggest", json!({"id":id})),
        Command::Streams(Streams::Resolve {
            streams_file,
            intent_file,
        }) => {
            let streams: Vec<Stream> = commands::parse(document(&streams_file)?)?;
            query(
                "streams.clean.resolve",
                json!({"streams":streams,"intent":intent(&intent_file)?}),
            )
        }
        Command::Streams(Streams::Clean {
            asset,
            out,
            intent_file,
            file_times,
            replace_reviewed,
            limits_file,
        }) => {
            let mut params = json!({"asset_id":asset,"output":native_path(&out)?,"intent":intent(&intent_file)?});
            if replace_reviewed {
                params["overwrite"] = json!(nw_domain::plans::CollisionPolicy::ReplaceReviewed);
            }
            if let Some(path) = limits_file {
                let limits: nw_domain::execution::CleanupLimits =
                    commands::parse(document(&path)?)?;
                limits.validate()?;
                params["execution_limits"] = serde_json::to_value(limits)?;
            }
            if let Some(policy) = file_times {
                let policy: nw_domain::file_times::FileTimeRequest =
                    commands::parse(json!(policy))?;
                params["file_times"] = serde_json::to_value(policy)?;
            }
            query("streams.clean", params)
        }
        Command::Streams(Streams::Add { file }) => {
            let mut input: nw_domain::track_append::AppendInput =
                commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("streams.add", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::Replace { file }) => {
            let mut input: nw_domain::track_append::ReplaceInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("streams.replace", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::Extract { asset, stream, out }) => query(
            "streams.extract",
            json!({"asset_id":asset,"stream_index":stream,"output":native_path(&out)?}),
        ),
        Command::Streams(Streams::ExtractBatch { file }) => {
            let mut input: nw_domain::batches::ExtractBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            for item in &mut input.items {
                item.target.output = native_path(Path::new(&item.target.output))?;
            }
            query("streams.extract.batch_plan", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::ExtractFolder { file }) => {
            let mut input: nw_domain::batches::ExtractFolderBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            query(
                "streams.extract.folder_batch_plan",
                serde_json::to_value(input)?,
            )
        }
        Command::Streams(Streams::Report {
            assets,
            intent_file,
        }) => query(
            "streams.clean.report",
            json!({"asset_ids":assets,"intent":intent(&intent_file)?}),
        ),
        Command::Plans(Plans::Inspect { id }) => query("plans.inspect", json!({"id":id})),
        Command::Jobs(Jobs::Plan { asset, file }) => {
            let document = document(&file)?;
            let job = if let Some(job) = document.get("job") {
                if document["input_valid"] != true {
                    return Err(DomainError::new(
                        "INVALID_JOB_DOCUMENT",
                        "Resolve the import errors before review",
                    )
                    .into());
                }
                job.clone()
            } else {
                document
            };
            let job: nw_domain::config_import::ImportedJob = commands::parse(job)?;
            // The owner selects and validates the applicable media profile.
            query("jobs.plan", json!({"asset_id":asset,"job_document":job}))
        }
        Command::Jobs(Jobs::Submit {
            plan,
            plan_hash,
            identity,
        }) => {
            let mut request = query("jobs.submit", json!({"plan_id":plan,"plan_hash":plan_hash}));
            identity.apply(&mut request)?;
            request
        }
        Command::Jobs(Jobs::SubmitMedia {
            plan_file,
            identity,
        }) => {
            let mut bytes = Vec::new();
            std::fs::File::open(plan_file)?
                .take((nw_domain::media::MAX_PLAN_BYTES + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > nw_domain::media::MAX_PLAN_BYTES {
                return Err(
                    DomainError::new("RESOURCE_LIMIT", "Media review exceeds 128 KiB").into(),
                );
            }
            let raw = String::from_utf8(bytes)
                .map_err(|_| DomainError::new("VALIDATION_ERROR", "Media review must be UTF-8"))?;
            nw_domain::media_execution::decode_reviewed_media_plan(&raw)?;
            let mut request = query("jobs.submit", json!({"media_plan_json":raw}));
            identity.apply(&mut request)?;
            request
        }
        Command::Jobs(Jobs::Inspect { id } | Jobs::Wait { id, .. }) => {
            query("jobs.inspect", json!({"id":id}))
        }
        Command::Jobs(Jobs::List { page }) => query("jobs.list", page.params()),
        Command::Jobs(Jobs::Cancel { id, identity }) => {
            let mut request = query("jobs.cancel", json!({"id":id}));
            identity.apply(&mut request)?;
            request
        }
        Command::Batches(Batches::List { page }) => query("batches.list", page.params()),
        Command::Batches(Batches::Plan { file }) => {
            let mut input: nw_domain::batches::CleanBatchInput = commands::parse(document(&file)?)?;
            input.validate()?;
            for item in &mut input.items {
                item.output = native_path(Path::new(&item.output))?;
            }
            query("streams.clean.batch_plan", serde_json::to_value(input)?)
        }
        Command::Batches(Batches::EncodeFolder { file }) => {
            let mut input: nw_domain::avc_export::FolderEncodeInput =
                commands::parse(document(&file)?)?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            nw_domain::batches::validate_folder_reference(
                &input.snapshot_id,
                &input.snapshot_hash,
                &input.output_root,
            )?;
            query("media.encode_folder_plan", serde_json::to_value(input)?)
        }
        Command::Batches(Batches::PlanFolder { file }) => {
            let mut input: nw_domain::batches::CleanFolderBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            query(
                "streams.clean.folder_batch_plan",
                serde_json::to_value(input)?,
            )
        }
        Command::Batches(Batches::PlanInspect { id }) => {
            query("batches.plan_inspect", json!({"id":id}))
        }
        Command::Batches(Batches::Inspect { id } | Batches::Wait { id }) => {
            query("batches.inspect", json!({"id":id}))
        }
        Command::Batches(Batches::Submit {
            plan,
            plan_hash,
            identity,
        }) => {
            let mut request = query(
                "batches.submit",
                json!({"plan_id":plan,"plan_hash":plan_hash}),
            );
            identity.apply(&mut request)?;
            request
        }
        Command::Batches(Batches::Cancel { id, identity }) => {
            let mut request = query("batches.cancel", json!({"id":id}));
            identity.apply(&mut request)?;
            request
        }
        Command::Effects(command) => command.prepare()?,
        Command::Gpu(command) => command.prepare()?,
        Command::Maintenance(command) => command.prepare()?,
        Command::Logs(Logs::Status) => query("logs.status", json!({})),
        Command::Discovery(None | Some(Discovery::List)) => query("commands.list", json!({})),
        Command::Discovery(Some(Discovery::Schema { id })) => {
            query("commands.schema", json!({"id":id}))
        }
        Command::Op {
            command_id,
            params,
            file,
        } => {
            let payload = match (params, file) {
                (Some(_), Some(_)) => {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Specify either --params or --file, not both",
                    )
                    .into());
                }
                (Some(raw), None) => commands::decode_json(raw.as_bytes())?,
                (None, Some(path)) => document(&path)?,
                (None, None) => json!({}),
            };
            query(&command_id, payload)
        }
    };
    // Validate the same strict envelope and aggregate request budget before transport.
    Ok(commands::decode_request(&serde_json::to_vec(&request)?)?)
}
