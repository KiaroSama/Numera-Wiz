//! Run the CLI and deliver verified results and terminal status.
use super::*;
use crate::{client::NativeClient, print_response};

pub(super) fn inline_destination(command: &Command) -> Option<&Path> {
    match command {
        Command::Timeline(Timeline::ExportFrame { out, .. } | Timeline::ExportGif { out, .. }) => {
            out.as_deref()
        }
        Command::Timeline(
            Timeline::ExportEdl(args)
            | Timeline::ExportOtio(args)
            | Timeline::ExportFcp7(args)
            | Timeline::ExportFcpxml(args)
            | Timeline::ExportAaf(args)
            | Timeline::ExportOmf(args),
        ) => args.out.as_deref(),
        Command::Timeline(Timeline::ExportCaptions { out, .. })
        | Command::Markers(Markers::Export { out, .. })
        | Command::Interchange(Interchange::ExportAle { out, .. })
        | Command::Chapters(Chapters::Export { out, .. })
        | Command::Media(Media::Report { out, .. })
        | Command::Media(Media::ContactSheet { out, .. })
        | Command::Media(Media::ExtractCover { out, .. })
        | Command::Previews(
            Previews::Observe { out, .. }
            | Previews::ObserveTimeline { out, .. }
            | Previews::Scope { out, .. }
            | Previews::ObserveAudio { out, .. },
        ) => out.as_deref(),
        _ => None,
    }
}

async fn save_inline_response(client: &NativeClient, request: Request, path: &Path) -> Result<()> {
    let response = client.request(&request).await?;
    if response.ok {
        let saved = (|| {
            let value = response.result.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_RESPONSE", "Inline document result is missing")
            })?;
            let document = nw_domain::download::inline_document_for_request(&request, value)?
                .ok_or_else(|| {
                    if matches!(
                        request.command.id.as_str(),
                        nw_domain::projects::captions::EXPORT
                            | nw_domain::projects::captions::EXPORT_VTT
                    ) {
                        DomainError::new(
                            "CAPTIONS_EMPTY",
                            "The selected sequence has no cues to save",
                        )
                    } else {
                        DomainError::new("INVALID_RESPONSE", "The response has no inline document")
                    }
                })?;
            nw_platform::download::save_verified_document(path, &document.bytes, &document.sha256)
        })();
        if let Err(error) = saved {
            return crate::print_response_value(Response::error(&request.request_id, error));
        }
    }
    crate::print_response_value(response)
}

fn needs_auto_replay_identity(request: &Request) -> bool {
    if request.replay_scope.is_some() || request.idempotency_key.is_some() {
        return false;
    }
    commands::descriptor(&request.command.id).is_some_and(|descriptor| {
        matches!(
            descriptor.state_class,
            commands::StateClass::DurableMutation
        )
    })
}

fn apply_auto_replay_identity(request: &mut Request, replay_scope: &str) {
    request.replay_scope = Some(replay_scope.to_owned());
    request.idempotency_key = Some(uuid::Uuid::new_v4().to_string());
}

pub async fn run(client: &NativeClient, command: Command) -> Result<()> {
    if let Command::Jobs(Jobs::Wait {
        id,
        timeout_seconds,
    }) = &command
    {
        return wait_job(client, id, *timeout_seconds).await;
    }
    if let Command::Batches(Batches::Wait { id }) = &command {
        return wait_batch(client, id).await;
    }
    let is_op = matches!(&command, Command::Op { .. });
    let destination = inline_destination(&command).map(Path::to_path_buf);
    let preview = preview_export::destination(&command).map(Path::to_path_buf);
    match prepare(command) {
        Ok(mut request) => {
            if is_op && needs_auto_replay_identity(&request) {
                let scope_response = client
                    .request(&query("access.replay_scope.create", json!({})))
                    .await?;
                if !scope_response.ok {
                    return crate::print_response_value(scope_response);
                }
                let scope = scope_response
                    .result
                    .as_ref()
                    .and_then(|value| value["replay_scope"].as_str())
                    .ok_or_else(|| {
                        DomainError::new(
                            "INVALID_RESPONSE",
                            "Replay scope creation omitted replay_scope",
                        )
                    })?;
                apply_auto_replay_identity(&mut request, scope);
                request = commands::decode_request(&serde_json::to_vec(&request)?)?;
            }
            if let Some(path) = preview {
                return preview_export::save_response(client, request, &path).await;
            }
            if let Some(path) = destination {
                return save_inline_response(client, request, &path).await;
            }
            print_response(client, request).await
        }
        Err(error) => {
            let public = error
                .downcast_ref::<DomainError>()
                .cloned()
                .unwrap_or_else(|| {
                    DomainError::new(
                        "CLI_INPUT_ERROR",
                        "CLI input document or native path is unavailable",
                    )
                });
            println!(
                "{}",
                serde_json::to_string_pretty(&Response::error("human-cli", public))?
            );
            Err(error)
        }
    }
}

async fn wait_job(client: &NativeClient, id: &str, timeout_seconds: u32) -> Result<()> {
    use nw_domain::records::JobState;
    let deadline =
        tokio::time::Instant::now() + std::time::Duration::from_secs(u64::from(timeout_seconds));
    let outcome = async {
        loop {
            let mut response = client
                .request(&query("jobs.inspect", json!({"id":id})))
                .await?;
            if !response.ok {
                let error = response.error.clone().unwrap_or_else(|| {
                    DomainError::new("OBJECT_NOT_FOUND", "Job observation is unavailable")
                });
                response.error = Some(error);
                return Ok::<_, anyhow::Error>(response);
            }
            let observation = response.result.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_RECORD", "Job observation omitted its result")
            })?;
            if observation.get("envelope_version").is_some()
                || observation.get("payload_kind").is_some()
            {
                if !matches!(
                    (
                        observation["envelope_version"].as_u64(),
                        observation["payload_kind"].as_str()
                    ),
                    (Some(1), Some("media_job_v1")) | (Some(2), Some("media_job_v2"))
                ) || observation["id"] != id
                {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Media job observation identity differs",
                    )
                    .into());
                }
                let state: nw_domain::media_execution::MediaJobState =
                    commands::parse(observation["state"].clone())?;
                if state.terminal() {
                    let error = match state {
                        nw_domain::media_execution::MediaJobState::Succeeded => None,
                        nw_domain::media_execution::MediaJobState::Cancelled => Some(
                            DomainError::new("CANCELLED", "Accepted media job was cancelled"),
                        ),
                        _ => Some(DomainError::new(
                            observation["error"]["code"]
                                .as_str()
                                .unwrap_or("JOB_FAILED"),
                            "Accepted media job did not succeed",
                        )),
                    };
                    response.ok = error.is_none();
                    response.error = error;
                    return Ok(response);
                }
                tracing::debug!(job_id = id, ?state, "job.wait.progress");
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                continue;
            }
            let job: nw_domain::views::JobView = commands::parse(observation.clone())?;
            if job.state.terminal() {
                let error = match job.state {
                    JobState::Succeeded => None,
                    JobState::Cancelled => {
                        Some(DomainError::new("CANCELLED", "Accepted job was cancelled"))
                    }
                    JobState::Skipped => Some(DomainError::new(
                        "CAPABILITY_UNAVAILABLE",
                        "Job was skipped and produced no verified output",
                    )),
                    _ => Some(match job.error {
                        Some(error) => DomainError::new(
                            &error.code,
                            error
                                .message
                                .unwrap_or_else(|| "Accepted job did not succeed".into()),
                        ),
                        None => DomainError::new("JOB_FAILED", "Accepted job did not succeed"),
                    }),
                };
                response.ok = error.is_none();
                response.error = error.clone();
                return Ok(response);
            }
            tracing::debug!(job_id = id, state = ?job.state, "job.wait.progress");
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    };
    let error: anyhow::Error = tokio::select! {
        result = outcome => match result {
            Ok(response) => {
                let error = response.error.clone();
                println!("{}", serde_json::to_string_pretty(&response)?);
                return error.map_or(Ok(()), |error| Err(error.into()));
            }
            Err(error) => error,
        },
        _ = tokio::time::sleep_until(deadline) => DomainError::new("TIMEOUT", "Stopped waiting at the selected deadline; the accepted job remains owned by the worker").into(),
        signal = tokio::signal::ctrl_c() => {
            signal?;
            DomainError::new("CANCELLED", "Stopped waiting; the accepted job remains owned by the worker").into()
        }
    };
    let public = error
        .downcast_ref::<DomainError>()
        .cloned()
        .unwrap_or_else(|| {
            DomainError::new(
                "TRANSPORT_ERROR",
                "Job observation failed; accepted work remains owned by the worker",
            )
        });
    println!(
        "{}",
        serde_json::to_string_pretty(&Response::error("job-wait", public))?
    );
    Err(error)
}

async fn wait_batch(client: &NativeClient, id: &str) -> Result<()> {
    loop {
        let request = query("batches.inspect", json!({"id":id}));
        let mut response = tokio::select! {
            response = client.request(&request) => match response {
                Ok(response) => response,
                Err(error) => {
                    let public = error.downcast_ref::<DomainError>().cloned().unwrap_or_else(|| DomainError::new("TRANSPORT_ERROR", "Batch observation connection failed; accepted jobs remain owned by the worker"));
                    println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", public.clone()))?);
                    return Err(public.into());
                }
            },
            signal = tokio::signal::ctrl_c() => {
                signal?;
                let error = DomainError::new("CANCELLED", "Stopped waiting; accepted batch jobs continue");
                println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", error.clone()))?);
                return Err(error.into());
            }
        };
        if !response.ok {
            println!("{}", serde_json::to_string_pretty(&response)?);
            return Err(response
                .error
                .unwrap_or_else(|| DomainError::new("BATCH_UNAVAILABLE", "Batch inspection failed"))
                .into());
        }
        let result: nw_domain::batches::BatchResult =
            commands::parse(response.result.clone().ok_or_else(|| {
                DomainError::new("INVALID_BATCH", "Batch inspection omitted its result")
            })?)?;
        if result.complete {
            let error = if result.failed == 0 && result.interrupted == 0 && result.cancelled == 0 {
                None
            } else if result.failed == 0
                && result.interrupted == 0
                && result.succeeded == 0
                && result.cancelled > 0
            {
                Some(DomainError::new(
                    "CANCELLED",
                    "Batch cancellation completed without a published success",
                ))
            } else {
                Some(DomainError::new(
                    "PARTIAL_BATCH_FAILURE",
                    "Batch completed with failed, interrupted or cancelled candidates",
                ))
            };
            response.ok = error.is_none();
            response.error = error.clone();
            println!("{}", serde_json::to_string_pretty(&response)?);
            return error.map_or(Ok(()), |error| Err(error.into()));
        }
        tracing::debug!(
            batch_id = id,
            finished = result.finished,
            total = result.total,
            "batch.wait.progress"
        );
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
            signal = tokio::signal::ctrl_c() => {
                signal?;
                let error = DomainError::new("CANCELLED", "Stopped waiting; accepted batch jobs continue");
                println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", error.clone()))?);
                return Err(error.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn op_auto_replay_identity_targets_only_unscoped_durable_mutations() {
        let query_req = query("commands.list", json!({}));
        assert!(!needs_auto_replay_identity(&query_req));

        let mut mutation_req = query("projects.create", json!({"name": "demo"}));
        let original_id = mutation_req.request_id.clone();
        assert!(needs_auto_replay_identity(&mutation_req));

        let mut with_scope = mutation_req.clone();
        with_scope.replay_scope = Some("explicit-scope".into());
        assert!(!needs_auto_replay_identity(&with_scope));

        let mut with_key = mutation_req.clone();
        with_key.idempotency_key = Some("explicit-key".into());
        assert!(!needs_auto_replay_identity(&with_key));

        apply_auto_replay_identity(&mut mutation_req, "fresh-scope");
        assert_eq!(mutation_req.request_id, original_id);
        assert_eq!(mutation_req.replay_scope.as_deref(), Some("fresh-scope"));
        let key = mutation_req
            .idempotency_key
            .as_deref()
            .expect("assigned idempotency key");
        assert!(uuid::Uuid::parse_str(key).is_ok());
        assert!(!needs_auto_replay_identity(&mutation_req));
    }
}
