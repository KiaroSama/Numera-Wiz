//! Thin development CLI/MCP/GUI composition; domain behavior stays in the service.
mod access;
mod agents_cli;
mod artifacts_cli;
mod client;
mod config_cli;
mod human;
mod install_root;
mod mcp;
#[cfg(feature = "embedded-media")]
mod portable_media;
mod server;
mod web_assets;
use anyhow::Result;
use clap::{Parser, Subcommand};
use client::NativeClient;
use nw_domain::commands::Request;
use std::{io::Read, path::PathBuf};

#[derive(Parser)]
#[command(
    name = "numera-wiz",
    version,
    about = "Numera Wiz development command interface"
)]
struct Args {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    components_dir: Option<PathBuf>,
    /// Select the effective profile for CLI/stdio, or the profile hosted by serve/HTTP bridge.
    #[arg(long, global = true)]
    access_profile: Option<String>,
    #[command(subcommand)]
    command: Option<Mode>,
}
#[derive(Subcommand)]
enum Mode {
    /// Create and inspect explicit policies, or issue/revoke file-delivered credentials.
    Access {
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        command: access::AccessCommand,
    },
    /// Prepare scoped client configuration for the current executable.
    Agents {
        #[command(subcommand)]
        command: agents_cli::Command,
    },
    #[command(name = "__owner", hide = true)]
    Owner,
    /// Save an authorized verified artifact to a new client-side file.
    Artifacts {
        #[command(subcommand)]
        command: artifacts_cli::Command,
    },
    /// Import settings from a legacy FFmWiz configuration.
    Config {
        #[command(subcommand)]
        command: config_cli::Command,
    },
    Projects {
        #[command(subcommand)]
        command: human::Projects,
    },
    Bins {
        #[command(subcommand)]
        command: human::Bins,
    },
    Sequences {
        #[command(subcommand)]
        command: human::Sequences,
    },
    Timeline {
        #[command(subcommand)]
        command: human::Timeline,
    },
    Clips {
        #[command(subcommand)]
        command: human::Clips,
    },
    Tracks {
        #[command(subcommand)]
        command: human::Tracks,
    },
    Markers {
        #[command(subcommand)]
        command: human::Markers,
    },
    History {
        #[command(subcommand)]
        command: human::History,
    },
    Shortcuts {
        #[command(subcommand)]
        command: human::Shortcuts,
    },
    Events {
        #[command(subcommand)]
        command: human::Events,
    },
    Media {
        #[command(subcommand)]
        command: human::Media,
    },
    Previews {
        #[command(subcommand)]
        command: human::Previews,
    },
    /// Inspect and export chapters from a registered media file.
    Chapters {
        #[command(subcommand)]
        command: human::Chapters,
    },
    /// Export media metadata for exchange with other editors.
    Interchange {
        #[command(subcommand)]
        command: human::Interchange,
    },
    /// Review container and stream tag edits.
    Metadata {
        #[command(subcommand)]
        command: human::Metadata,
    },
    /// Review changes to selected encoded video signals.
    VideoSignaling {
        #[command(subcommand)]
        command: human::VideoSignaling,
    },
    /// Review audio or subtitle disposition changes.
    Disposition {
        #[command(subcommand)]
        command: human::Disposition,
    },
    Assets {
        #[command(subcommand)]
        command: human::Assets,
    },
    Streams {
        #[command(subcommand)]
        command: human::Streams,
    },
    Plans {
        #[command(subcommand)]
        command: human::Plans,
    },
    Jobs {
        #[command(subcommand)]
        command: human::Jobs,
    },
    Batches {
        #[command(subcommand)]
        command: human::Batches,
    },
    /// Review and execute explicit owner data-generation maintenance.
    Maintenance {
        #[command(subcommand)]
        command: human::Maintenance,
    },
    Logs {
        #[command(subcommand)]
        command: human::Logs,
    },
    /// Discover active development commands and their qualification limits.
    Commands {
        #[command(subcommand)]
        command: Option<human::Discovery>,
    },
    /// Submit a bounded canonical JSON request from a file or stdin.
    Request {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Official MCP adapter; default agent access remains discovery-only.
    Bridge {
        #[arg(long, default_value = "stdio", value_parser = ["stdio", "http"])]
        transport: String,
        #[arg(long, default_value_t = 1578)]
        port: u16,
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// Use local native-owner authority explicitly; stdio only.
        #[arg(long, conflicts_with_all = ["access_profile", "token_file"])]
        native_owner: bool,
    },
    /// Start a loopback development application API and direct HTTP MCP.
    Serve {
        #[arg(long, default_value_t = 1578)]
        port: u16,
        #[arg(long)]
        token_file: Option<PathBuf>,
        #[arg(long)]
        open_browser: bool,
    },
    /// Report current scope without initializing a media GPU or display.
    Doctor,
}
#[tokio::main]
async fn main() -> std::process::ExitCode {
    nw_platform::init_logging();
    let status = match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let domain_code = error
                .downcast_ref::<nw_domain::DomainError>()
                .map_or("ADAPTER_ERROR", |error| error.code.as_str());
            tracing::error!(code=domain_code, %error,"Operation failed");
            let code = error
                .downcast_ref::<nw_domain::DomainError>()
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
async fn run() -> Result<()> {
    let args = Args::parse();
    if let Some(Mode::Agents { command }) = &args.command {
        return command.run(
            args.data_dir.as_deref(),
            args.components_dir.as_deref(),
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
    let root = match args.data_dir {
        Some(root) => root,
        None => install_root::default_data_directory(
            &std::env::current_exe()?,
            cfg!(target_os = "macos"),
            std::env::home_dir,
        )?,
    };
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
            let result = server::run_owner(root, args.components_dir, binding).await;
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
        NativeClient::new_one_shot(root, args.components_dir, profile).await?
    } else {
        NativeClient::new(root, args.components_dir, profile).await?
    };
    match args.command {
        Some(Mode::Owner) => unreachable!("owner was dispatched before frontend initialization"),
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
        None => desktop(client).await,
        command => finish_one_shot(&client, async {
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
                Some(Mode::Clips { command }) => human::run(&client, human::Command::Clips(command)).await,
                Some(Mode::Tracks { command }) => human::run(&client, human::Command::Tracks(command)).await,
                Some(Mode::Markers { command }) => human::run(&client, human::Command::Markers(command)).await,
                Some(Mode::History { command }) => {
                    human::run(&client, human::Command::History(command)).await
                }
                Some(Mode::Shortcuts { command }) => {
                    human::run(&client, human::Command::Shortcuts(command)).await
                }
                Some(Mode::Events { command }) => human::run(&client, human::Command::Events(command)).await,
                Some(Mode::Media { command }) => human::run(&client, human::Command::Media(command)).await,
                Some(Mode::Previews { command }) => human::run(&client, human::Command::Previews(command)).await,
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
                Some(Mode::Plans { command }) => human::run(&client, human::Command::Plans(command)).await,
                Some(Mode::Jobs { command }) => human::run(&client, human::Command::Jobs(command)).await,
                Some(Mode::Batches { command }) => {
                    human::run(&client, human::Command::Batches(command)).await
                }
                Some(Mode::Maintenance { command }) => {
                    human::run(&client, human::Command::Maintenance(command)).await
                }
                Some(Mode::Logs { command }) => human::run(&client, human::Command::Logs(command)).await,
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
                        return Err(
                            nw_domain::DomainError::new("RESOURCE_LIMIT", "Request exceeds 1 MiB").into(),
                        );
                    }
                    print_response(&client, nw_domain::commands::decode_request(&bytes)?).await
                }
                Some(Mode::Doctor) => {
                    let capabilities = client.request(&Request::query(
                        "capabilities.inspect",
                        serde_json::json!({}),
                    )).await?;
                    let status = if capabilities.ok { "identified" } else { "unavailable" };
                    tracing::warn!(
                        "WARNING: Complete runtime, portable payload and GPU qualification remain pending"
                    );
                    println!(
                        "{}",
                        serde_json::to_string_pretty(
                            &serde_json::json!({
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
                            })
                        )?
                    );
                    Ok(())
                }
                Some(Mode::Agents { .. }) => unreachable!("local setup was already dispatched"),
                None | Some(Mode::Owner | Mode::Bridge { .. } | Mode::Serve { .. }) => {
                    unreachable!("long-lived modes were dispatched outside one-shot finish")
                }
            }
        }).await,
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
#[cfg(not(feature = "desktop"))]
async fn desktop(_client: NativeClient) -> Result<()> {
    Err(nw_domain::DomainError::new("CAPABILITY_UNAVAILABLE", "This CI artifact is headless. Use commands/request/bridge/doctor, or select the desktop artifact.").into())
}
#[cfg(feature = "desktop")]
async fn desktop(client: NativeClient) -> Result<()> {
    let bootstrap_started = std::time::Instant::now();
    tracing::info!("Native desktop bootstrap started");
    client.attach().await?;
    let port: std::sync::Arc<dyn nw_ui::CommandClient> = std::sync::Arc::new(NativeUiClient {
        client: client.clone(),
        runtime: tokio::runtime::Handle::current(),
    });
    let session = uuid::Uuid::new_v4().simple().to_string();
    let lease = uuid::Uuid::new_v4().to_string();
    client.client_lease(&lease, false).await?;
    tracing::info!(
        elapsed_ms = bootstrap_started.elapsed().as_millis(),
        "Native desktop owner and lease are ready"
    );
    let heartbeat = client.clone();
    let heartbeat_id = lease.clone();
    let task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            if heartbeat.client_lease(&heartbeat_id, false).await.is_err() {
                break;
            }
        }
    });
    let result = eframe::run_native(
        "Numera Wiz",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Glow,
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([1280.0, 800.0])
                .with_icon(eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../assets/branding/numera-wiz.png"
                ))?),
            ..Default::default()
        },
        Box::new(move |cc| {
            let workspace = nw_ui::WizApp::new(cc, port, session);
            tracing::info!(
                elapsed_ms = bootstrap_started.elapsed().as_millis(),
                "Shared native workspace constructed"
            );
            Ok(Box::new(workspace))
        }),
    );
    task.abort();
    let _ = client.client_lease(&lease, true).await;
    result.map_err(|e| anyhow::anyhow!("Desktop failed: {e}"))
}

#[cfg(feature = "desktop")]
struct NativeUiClient {
    client: NativeClient,
    runtime: tokio::runtime::Handle,
}
#[cfg(feature = "desktop")]
impl nw_ui::CommandClient for NativeUiClient {
    fn supports_native_picture(&self) -> bool {
        self.client.profile.is_none()
    }

    fn supports_retained_program(&self) -> bool {
        self.client.components.is_some() || cfg!(feature = "embedded-media")
    }

    fn play_retained_program(
        &self,
        capture: Request,
        frame_rate: nw_domain::time::Rational,
        audio: bool,
        mailbox: nw_ui::NativePictureMailbox,
        ctx: eframe::egui::Context,
    ) {
        let client = self.client.clone();
        self.runtime.spawn(async move {
            let result = client
                .play_retained_program(capture, frame_rate, audio, &mailbox, &ctx)
                .await;
            mailbox.set_display_deadline(std::time::Instant::now());
            mailbox.finish(result.map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
    }

    fn play_native_picture(
        &self,
        request: nw_domain::preview::native_wire::OpenRequest,
        mailbox: nw_ui::NativePictureMailbox,
        ctx: eframe::egui::Context,
    ) {
        let client = self.client.clone();
        self.runtime.spawn(async move {
            let result = client.play_native_picture(request, &mailbox, &ctx).await;
            mailbox.finish(result.map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
    }

    fn choose_media(&self, reply: nw_ui::Reply) {
        match rfd::FileDialog::new()
            .set_title("Add media to Numera Wiz")
            .pick_file()
        {
            Some(path) => reply(
                nw_platform::files::path_text(&path)
                    .map(|path| {
                        nw_domain::commands::Response::success(
                            "intake",
                            serde_json::json!({"path":path}),
                        )
                    })
                    .map_err(|error| error.to_string()),
            ),
            None => reply(Err("File selection cancelled".into())),
        }
    }
    fn choose_caption_file(&self, reply: nw_ui::DocumentReply) {
        use std::io::Read;
        let Some(path) = rfd::FileDialog::new()
            .set_title("Open a SubRip caption file")
            .add_filter("SubRip", &["srt"])
            .pick_file()
        else {
            reply(Err("File selection cancelled".into()));
            return;
        };
        let limit = nw_domain::projects::captions::MAX_BYTES;
        let result = (|| {
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .map_err(|error| error.to_string())?
                .take((limit + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if bytes.len() > limit {
                return Err("SubRip document exceeds 12 KiB".into());
            }
            String::from_utf8(bytes).map_err(|_| "SubRip document must use UTF-8".into())
        })();
        reply(result);
    }
    fn save_artifact(
        &self,
        manifest: nw_domain::artifacts::ArtifactManifest,
        destination: Option<String>,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: nw_ui::SaveReply,
    ) {
        let output = match destination {
            Some(path) => Some(PathBuf::from(path)),
            None => rfd::FileDialog::new()
                .set_title("Save verified artifact copy")
                .set_file_name(manifest.suggested_file_name())
                .save_file(),
        };
        let Some(output) = output else {
            drop(nw_domain::download::SaveSession(control));
            reply(Err(
                "Save selection cancelled; no client file was published".into(),
            ));
            return;
        };
        let client = self.client.clone();
        self.runtime.spawn(async move {
            reply(
                client
                    .save_artifact(manifest, output, control)
                    .await
                    .map_err(|error| error.to_string()),
            );
        });
    }
    fn save_inline_document(
        &self,
        document: nw_ui::client::InlineDocument,
        reply: nw_ui::client::DocumentReply,
    ) {
        let Some(output) = rfd::FileDialog::new()
            .set_title("Save verified document")
            .set_file_name(&document.filename)
            .save_file()
        else {
            reply(Err("Save cancelled".into()));
            return;
        };
        self.runtime.spawn_blocking(move || {
            let saved = nw_platform::files::path_text(&output).and_then(|path| {
                nw_platform::download::save_verified_document(
                    &output,
                    &document.bytes,
                    &document.sha256,
                )
                .map(|()| path)
            });
            reply(saved.map_err(|error| error.to_string()));
        });
    }
    fn save_program_preview(
        &self,
        capture: Request,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: nw_ui::client::DocumentReply,
    ) {
        let Some(output) = rfd::FileDialog::new()
            .set_title("Save program preview")
            .set_file_name("program-preview.mp4")
            .add_filter("MP4 video", &["mp4"])
            .save_file()
        else {
            drop(nw_domain::download::SaveSession(control));
            reply(Err("Save cancelled".into()));
            return;
        };
        let client = self.client.clone();
        self.runtime.spawn(async move {
            let result = async {
                let response = client.save_preview(&capture, &output, &control).await?;
                if !response.ok {
                    return Err(response
                        .error
                        .unwrap_or_else(|| {
                            nw_domain::DomainError::new(
                                "INVALID_RESPONSE",
                                "The owner rejected the program manifest without an error",
                            )
                        })
                        .into());
                }
                Ok::<_, anyhow::Error>(output.display().to_string())
            }
            .await;
            reply(result.map_err(|error| error.to_string()));
        });
    }
    fn send(&self, request: Request, reply: nw_ui::Reply) {
        let client = self.client.clone();
        self.runtime.spawn(async move {
            let response = client
                .request(&request)
                .await
                .map_err(|error| error.to_string());
            reply(response);
        });
    }
}
