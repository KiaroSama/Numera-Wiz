//! Shared CLI/MCP/Web/GUI composition backing both `Numera-Wiz` and `Numera-Wiz-cli`.
mod access;
mod agents_cli;
mod artifacts_cli;
mod cli_args;
mod client;
mod config_cli;
mod desktop;
#[cfg(feature = "desktop")]
mod desktop_tauri;
mod human;
mod install_root;
mod interactive_wizards;
mod mcp;
#[cfg(test)]
mod parity_tests;
#[cfg(feature = "embedded-media")]
mod portable_media;
mod server;
mod web_assets;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};
pub(crate) use cli_args::{Args, Mode};
use client::NativeClient;
use nw_domain::commands::Request;
use std::io::Read;

/// Selects the executable persona while sharing 100% of command, MCP, and owner logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// Full Studio binary (`Numera-Wiz`); launches the desktop GUI when invoked with no subcommand.
    App,
    /// Headless CLI/MCP binary (`Numera-Wiz-cli`); prints help on no subcommand and never opens a GUI.
    Cli,
}

pub(crate) fn command_for(entry: EntryKind) -> clap::Command {
    let command = Args::command();
    match entry {
        EntryKind::App => command
            .name("Numera Wiz")
            .about("Numera Wiz — Pure Rust + FFmpeg Studio (Desktop, Web, CLI, MCP)"),
        EntryKind::Cli => command.name("Numera-Wiz-cli").about(
            "Numera Wiz CLI & MCP Agent Interface (headless, 100% synced with Studio GUI and Web)",
        ),
    }
}

pub fn main_entry(entry: EntryKind) -> std::process::ExitCode {
    let matches = command_for(entry).get_matches();
    let args = match Args::from_arg_matches(&matches) {
        Ok(args) => args,
        Err(error) => error.exit(),
    };
    if entry == EntryKind::Cli && args.command.is_none() {
        let mut command = command_for(entry);
        return match command.print_help().map(|()| println!()) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(_) => std::process::ExitCode::FAILURE,
        };
    }
    nw_platform::init_logging();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "Failed to initialize runtime");
            let _ = nw_platform::logging::flush();
            return std::process::ExitCode::from(6);
        }
    };
    let headless_qa = std::env::var_os("NUMERA_WIZ_HEADLESS_WINDOW")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let is_gui_launch = entry == EntryKind::App && args.command.is_none();
    let status = match runtime.block_on(run(entry, args)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let domain = error.downcast_ref::<nw_domain::DomainError>();
            let domain_code = domain.map_or("ADAPTER_ERROR", |error| error.code.as_str());
            let active_endpoint = domain.and_then(server::public_listener_conflict_endpoint);
            tracing::error!(
                code = domain_code,
                active_endpoint = active_endpoint.as_deref(),
                %error,
                "Operation failed"
            );
            if is_gui_launch && !headless_qa {
                nw_platform::windows_titlebar::show_error_dialog(
                    "Numera Wiz — Startup Error",
                    &format!("Numera Wiz could not start:\n\n{error}\n\nCode: {domain_code}"),
                );
            }
            let code = domain
                .map(nw_domain::DomainError::exit_code)
                .unwrap_or_else(|| {
                    if error.downcast_ref::<reqwest::Error>().is_some() {
                        8
                    } else {
                        6
                    }
                });
            std::process::ExitCode::from(code)
        }
    };
    let _ = nw_platform::logging::flush();
    status
}

fn discover_portable_components_dir(
    data_dir: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let custom = data_dir
        .and_then(|d| std::fs::read(d.join("preferences.json")).ok())
        .and_then(|b| serde_json::from_slice::<nw_domain::preferences::StudioPreferences>(&b).ok());
    let custom_ff = custom
        .as_ref()
        .map(|p| p.ffmpeg_path.as_str())
        .filter(|s| !s.trim().is_empty());
    let custom_fp = custom
        .as_ref()
        .map(|p| p.ffprobe_path.as_str())
        .filter(|s| !s.trim().is_empty());
    let found =
        nw_platform::ffmpeg_discovery::discover(None, custom_ff, custom_fp, data_dir, true)?;
    nw_platform::ffmpeg_discovery::admitted_components_dir(&found)
}

async fn run(entry: EntryKind, args: Args) -> Result<()> {
    if entry == EntryKind::Cli && args.command.is_none() {
        return Ok(());
    }
    if matches!(&args.command, Some(Mode::Wizard)) {
        return interactive_wizards::run_wizard();
    }
    if let Some(Mode::MuxClean { input, output }) = &args.command {
        return interactive_wizards::run_mux_clean(input.as_deref(), output.as_deref());
    }
    if matches!(&args.command, Some(Mode::FfmpegStatus)) {
        return interactive_wizards::run_ffmpeg_cli_status(args.data_dir.as_deref());
    }
    let root = match args.data_dir.clone() {
        Some(root) => root,
        None => install_root::default_data_directory(
            &std::env::current_exe()?,
            false,
            std::env::home_dir,
        )?,
    };
    let components_dir = args
        .components_dir
        .or_else(|| discover_portable_components_dir(Some(&root)));
    if let Some(Mode::Agents { command }) = &args.command {
        return command.run(
            args.data_dir.as_deref(),
            components_dir.as_deref(),
            args.access_profile.as_deref(),
        );
    }
    if let Some(Mode::Bridge {
        transport,
        token_file,
        native_owner: true,
        ..
    }) = &args.command
        && (transport != "stdio" || args.access_profile.is_some() || token_file.is_some())
    {
        return Err(nw_domain::DomainError::new(
            "VALIDATION_ERROR",
            "Native owner access requires local stdio without a profile or token file",
        )
        .into());
    }
    tracing::info!("Numera Wiz entry point started");
    if root.as_os_str().is_empty()
        || root
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(nw_domain::DomainError::new(
            "VALIDATION_ERROR",
            "Data directory must be a non-empty path without parent traversal segments",
        )
        .into());
    }
    std::fs::create_dir_all(&root)?;
    let root = std::fs::canonicalize(root)?;
    if matches!(&args.command, Some(Mode::Owner)) {
        if let Err(error) = nw_platform::logging::activate(&root) {
            let error = anyhow::Error::from(error);
            client::emit_owner_startup_failure(
                client::OwnerStartupStage::OwnerLogActivation,
                &error,
            );
            return Err(error);
        }
        tracing::info!("Protected structured owner logging activated");
        let result = async {
            let (logging_scope, binding) = nw_platform::logging::owner_scope()?;
            let result = server::run_owner(root, components_dir, binding).await;
            let closed = logging_scope.finish();
            match result {
                Err(error) => Err(error),
                Ok(()) if closed.is_clean() => Ok(()),
                Ok(()) => {
                    tracing::error!(
                        resources_closed = closed.resources_closed,
                        writer_healthy = closed.writer_healthy,
                        confirmed_in_time = closed.confirmed_in_time,
                        "Protected owner log handoff failed"
                    );
                    Err(nw_domain::DomainError::new(
                        "LOG_STORAGE_ERROR",
                        "Protected owner log handoff could not be confirmed",
                    )
                    .into())
                }
            }
        }
        .await;
        if let Err(error) = &result {
            client::emit_owner_startup_failure(client::OwnerStartupStage::PostLogActivation, error);
        }
        return result;
    }
    let profile = match &args.command {
        Some(Mode::Bridge {
            transport,
            native_owner,
            ..
        }) if transport == "stdio" => {
            if *native_owner {
                None
            } else {
                Some(
                    args.access_profile
                        .clone()
                        .unwrap_or_else(|| "agent".into()),
                )
            }
        }
        Some(Mode::Bridge { .. } | Mode::Serve { .. }) => None,
        _ => args.access_profile.clone(),
    };
    let one_shot = !matches!(
        &args.command,
        None | Some(Mode::Owner | Mode::Bridge { .. } | Mode::Serve { .. })
    );
    let client = if one_shot {
        NativeClient::new_one_shot(root, components_dir, profile).await?
    } else {
        NativeClient::new(root, components_dir, profile).await?
    };
    match args.command {
        Some(Mode::Owner)
        | Some(Mode::Wizard)
        | Some(Mode::MuxClean { .. })
        | Some(Mode::FfmpegStatus) => {
            unreachable!("handled before client initialization")
        }
        Some(Mode::Bridge {
            transport,
            port,
            token_file,
            ..
        }) => match transport.as_str() {
            "stdio" => {
                use rmcp::ServiceExt;
                let running = mcp::Bridge::stdio(client)
                    .serve(rmcp::transport::stdio())
                    .await?;
                running.waiting().await?;
                Ok(())
            }
            "http" => {
                server::serve(
                    client,
                    port,
                    token_file.ok_or_else(|| {
                        nw_domain::DomainError::new(
                            "VALIDATION_ERROR",
                            "HTTP bridge requires --token-file; credentials are never printed",
                        )
                    })?,
                    args.access_profile.unwrap_or_else(|| "agent".into()),
                )
                .await
            }
            _ => Err(nw_domain::DomainError::new(
                "VALIDATION_ERROR",
                "Unsupported transport; choose stdio or http",
            )
            .into()),
        },
        Some(Mode::Serve {
            port,
            token_file,
            open_browser,
        }) => {
            server::serve_browser(
                client,
                port,
                token_file,
                args.access_profile.unwrap_or_else(|| "browser".into()),
                open_browser,
            )
            .await
        }
        None => desktop::run(client).await,
        command => {
            finish_one_shot(&client, async {
                match command {
                    Some(Mode::Access { command, json }) => {
                        tracing::debug!(
                            json_output = json,
                            "Access command uses structured JSON output"
                        );
                        access::run(&client, command).await
                    }
                    Some(Mode::Artifacts { command }) => artifacts_cli::run(&client, command).await,
                    Some(Mode::Config { command }) => config_cli::run(&client, command).await,
                    Some(Mode::Projects { command }) => {
                        human::run(&client, human::Command::Projects(command)).await
                    }
                    Some(Mode::Bins { command }) => {
                        human::run(&client, human::Command::Bins(command)).await
                    }
                    Some(Mode::Sequences { command }) => {
                        human::run(&client, human::Command::Sequences(command)).await
                    }
                    Some(Mode::Timeline { command }) => {
                        human::run(&client, human::Command::Timeline(command)).await
                    }
                    Some(Mode::Clips { command }) => {
                        human::run(&client, human::Command::Clips(command)).await
                    }
                    Some(Mode::Tracks { command }) => {
                        human::run(&client, human::Command::Tracks(command)).await
                    }
                    Some(Mode::Markers { command }) => {
                        human::run(&client, human::Command::Markers(command)).await
                    }
                    Some(Mode::History { command }) => {
                        human::run(&client, human::Command::History(command)).await
                    }
                    Some(Mode::Shortcuts { command }) => {
                        human::run(&client, human::Command::Shortcuts(command)).await
                    }
                    Some(Mode::Events { command }) => {
                        human::run(&client, human::Command::Events(command)).await
                    }
                    Some(Mode::Media { command }) => {
                        human::run(&client, human::Command::Media(command)).await
                    }
                    Some(Mode::Effects { command }) => {
                        human::run(&client, human::Command::Effects(command)).await
                    }
                    Some(Mode::Op {
                        command_id,
                        params,
                        file,
                    }) => {
                        human::run(
                            &client,
                            human::Command::Op {
                                command_id,
                                params,
                                file,
                            },
                        )
                        .await
                    }
                    Some(Mode::Gpu { command }) => {
                        human::run(&client, human::Command::Gpu(command)).await
                    }
                    Some(Mode::Previews { command }) => {
                        human::run(&client, human::Command::Previews(command)).await
                    }
                    Some(Mode::Chapters { command }) => {
                        human::run(&client, human::Command::Chapters(command)).await
                    }
                    Some(Mode::Interchange { command }) => {
                        human::run(&client, human::Command::Interchange(command)).await
                    }
                    Some(Mode::Metadata { command }) => {
                        human::run(&client, human::Command::Metadata(command)).await
                    }
                    Some(Mode::VideoSignaling { command }) => {
                        human::run(&client, human::Command::VideoSignaling(command)).await
                    }
                    Some(Mode::Disposition { command }) => {
                        human::run(&client, human::Command::Disposition(command)).await
                    }
                    Some(Mode::Assets { command }) => {
                        human::run(&client, human::Command::Assets(command)).await
                    }
                    Some(Mode::Streams { command }) => {
                        human::run(&client, human::Command::Streams(command)).await
                    }
                    Some(Mode::Plans { command }) => {
                        human::run(&client, human::Command::Plans(command)).await
                    }
                    Some(Mode::Jobs { command }) => {
                        human::run(&client, human::Command::Jobs(command)).await
                    }
                    Some(Mode::Batches { command }) => {
                        human::run(&client, human::Command::Batches(command)).await
                    }
                    Some(Mode::Maintenance { command }) => {
                        human::run(&client, human::Command::Maintenance(command)).await
                    }
                    Some(Mode::Logs { command }) => {
                        human::run(&client, human::Command::Logs(command)).await
                    }
                    Some(Mode::Commands { command }) => {
                        human::run(&client, human::Command::Discovery(command)).await
                    }
                    Some(Mode::Request { file }) => {
                        let input: Box<dyn Read> = match file {
                            Some(path) => Box::new(std::fs::File::open(path)?),
                            None => Box::new(std::io::stdin()),
                        };
                        let mut bytes = Vec::new();
                        input
                            .take((nw_domain::commands::MAX_COMMAND_BYTES + 1) as u64)
                            .read_to_end(&mut bytes)?;
                        if bytes.len() > nw_domain::commands::MAX_COMMAND_BYTES {
                            return Err(nw_domain::DomainError::new(
                                "RESOURCE_LIMIT",
                                "Request exceeds 1 MiB",
                            )
                            .into());
                        }
                        print_response(&client, nw_domain::commands::decode_request(&bytes)?).await
                    }
                    Some(Mode::Doctor) => {
                        let capabilities = client
                            .request(&Request::query(
                                "capabilities.inspect",
                                serde_json::json!({}),
                            ))
                            .await?;
                        let status = if capabilities.ok {
                            "identified"
                        } else {
                            "unavailable"
                        };
                        tracing::warn!(
                            "WARNING: Complete runtime, portable payload and GPU qualification remain pending"
                        );
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "product":"Numera Wiz",
                                "version":env!("CARGO_PKG_VERSION"),
                                "scope":"development cleanup owner and shared workspace",
                                "media_gpu_initialized":false,
                                "portable_release":"not_qualified",
                                "default_mcp_profile":"discovery_only",
                                "default_http_port":1578,
                                "media_components":{
                                    "status":status,
                                    "report":capabilities.result,
                                    "error":capabilities.error,
                                }
                            }))?
                        );
                        Ok(())
                    }
                    Some(
                        Mode::Agents { .. }
                        | Mode::Wizard
                        | Mode::MuxClean { .. }
                        | Mode::FfmpegStatus,
                    ) => unreachable!("local mode was already dispatched"),
                    None | Some(Mode::Owner | Mode::Bridge { .. } | Mode::Serve { .. }) => {
                        unreachable!(
                            "long-lived modes were dispatched outside one-shot finish"
                        )
                    }
                }
            })
            .await
        }
    }
}

async fn finish_one_shot<T>(
    client: &NativeClient,
    operation: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    let result = operation.await;
    let cleanup = client.finish().await;
    if cleanup.code != "complete" {
        tracing::warn!(
            code = cleanup.code,
            attempted = cleanup.attempted,
            released = cleanup.released,
            remaining = cleanup.remaining,
            elapsed_ms = cleanup.elapsed_ms,
            "Native scoped credential cleanup was not confirmed"
        );
    }
    result
}

async fn print_response(client: &NativeClient, request: Request) -> Result<()> {
    if access::credential_file::is_issue(&request.command.id) {
        let error = nw_domain::DomainError::new(
            "VALIDATION_ERROR",
            "Use access tokens issue --for-access-profile NAME --out FILE; raw credential responses are never printed",
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&nw_domain::commands::Response::error(
                &request.request_id,
                error.clone()
            ))?
        );
        return Err(error.into());
    }
    print_response_value(client.request(&request).await?)
}

fn print_response_value(result: nw_domain::commands::Response) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&result)?);
    if !result.ok {
        return Err(result
            .error
            .unwrap_or_else(|| {
                nw_domain::DomainError::new(
                    "INTERNAL_ERROR",
                    "Command failed without a typed error",
                )
            })
            .into());
    }
    Ok(())
}
