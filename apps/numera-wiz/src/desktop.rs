//! Start the native window and adapt its requests to the local owner.
use crate::client::NativeClient;
use anyhow::Result;
#[cfg(feature = "desktop")]
use nw_domain::commands::Request;
#[cfg(feature = "desktop")]
use std::path::PathBuf;

#[cfg(feature = "desktop")]
pub(crate) mod credentials;

#[cfg(all(feature = "desktop", windows, target_arch = "x86_64"))]
mod frame_observer;

#[cfg(not(feature = "desktop"))]
pub(super) async fn run(_client: NativeClient) -> Result<()> {
    Err(nw_domain::DomainError::new("CAPABILITY_UNAVAILABLE", "This CI artifact is headless. Use commands/request/bridge/doctor, or select the desktop artifact.").into())
}
#[cfg(feature = "desktop")]
pub(super) async fn run(client: NativeClient) -> Result<()> {
    let bootstrap_started = std::time::Instant::now();
    tracing::info!("Native desktop bootstrap started");
    client.attach().await?;
    let native = std::sync::Arc::new(NativeUiClient {
        client: client.clone(),
        runtime: tokio::runtime::Handle::current(),
        credential_delivery: credentials::Delivery::default(),
    });
    let port: std::sync::Arc<dyn nw_ui::CommandClient> = native.clone();
    let session = uuid::Uuid::new_v4().simple().to_string();
    let lease = uuid::Uuid::new_v4().to_string();
    client.client_lease(&lease, false).await?;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let startup_frame = frame_observer::FrameObserver::open(&client.root);
    tracing::info!(
        elapsed_ms = bootstrap_started.elapsed().as_millis(),
        "Native desktop owner and lease are ready"
    );
    let heartbeat = client.clone();
    let heartbeat_id = lease.clone();
    let task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            if let Err(error) = heartbeat.client_lease(&heartbeat_id, false).await {
                if error
                    .downcast_ref::<nw_domain::DomainError>()
                    .is_some_and(|error| {
                        matches!(
                            error.code.as_str(),
                            "OWNER_IDENTITY_CONFLICT"
                                | "OWNER_VERSION_CONFLICT"
                                | "PERMISSION_DENIED"
                        )
                    })
                {
                    break;
                }
                tracing::debug!("Native editor lease renewal will retry");
            }
        }
    });
    let headless_qa = std::env::var_os("NUMERA_WIZ_HEADLESS_WINDOW")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_resizable(true)
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1024.0, 640.0])
        .with_active(!headless_qa)
        .with_icon(eframe::icon_data::from_png_bytes(include_bytes!(
            "../../../assets/branding/numera-wiz-256.png"
        ))?);
    let result = eframe::run_native(
        "Numera Wiz",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Glow,
            glow_options: eframe::egui_glow::GlowConfiguration {
                vsync: true,
                hardware_acceleration: eframe::egui_glow::HardwareAcceleration::Preferred,
                ..Default::default()
            },
            multisampling: 0,
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            let mut workspace = nw_ui::WizApp::new(cc, port, session);
            if !headless_qa {
                workspace.request_startup_maximize();
            }
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = cc.window_handle()
                    && let RawWindowHandle::Win32(win32) = handle.as_raw()
                {
                    let hwnd_raw = win32.hwnd.get();
                    if headless_qa {
                        nw_platform::windows_titlebar::send_window_to_bottom_work_area(hwnd_raw);
                    }
                    workspace.set_titlebar_callback(move |is_dark, caption_rgb, text_rgb| {
                        nw_platform::windows_titlebar::apply_titlebar_colors(
                            hwnd_raw,
                            is_dark,
                            caption_rgb,
                            text_rgb,
                        );
                    });
                }
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            let workspace = if let Some(observer) = startup_frame {
                workspace.observe_native_startup_frame(move |image| observer.record(image));
                workspace
            } else {
                workspace
            };
            tracing::info!(
                elapsed_ms = bootstrap_started.elapsed().as_millis(),
                "Shared native workspace constructed"
            );
            Ok(Box::new(workspace))
        }),
    );
    native.credential_delivery.finish().await;
    task.abort();
    let _ = client.client_lease(&lease, true).await;
    result.map_err(|e| anyhow::anyhow!("Desktop failed: {e}"))
}

#[cfg(feature = "desktop")]
struct NativeUiClient {
    client: NativeClient,
    runtime: tokio::runtime::Handle,
    credential_delivery: credentials::Delivery,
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
        use nw_domain::formats::{FormatCategory, all_extensions, extensions_for};
        let all = all_extensions();
        let video = extensions_for(FormatCategory::Video);
        let audio = extensions_for(FormatCategory::Audio);
        let image = extensions_for(FormatCategory::Image);
        let sub = extensions_for(FormatCategory::Subtitle);
        match rfd::FileDialog::new()
            .set_title("Import media to Numera Wiz")
            .add_filter("All supported media", &all)
            .add_filter("Video containers", &video)
            .add_filter("Audio files", &audio)
            .add_filter("Images", &image)
            .add_filter("Subtitles", &sub)
            .add_filter("All files", &["*"])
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
        self.runtime.spawn_blocking(move || {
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
        });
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
    fn save_source_preview(
        &self,
        capture: Request,
        source_sha256: String,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: nw_ui::client::DocumentReply,
    ) {
        self.save_preview_file(capture, Some(source_sha256), control, reply);
    }
    fn save_program_preview(
        &self,
        capture: Request,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: nw_ui::client::DocumentReply,
    ) {
        self.save_preview_file(capture, None, control, reply);
    }
    fn can_select_owner_nvdec(&self) -> bool {
        cfg!(all(windows, target_arch = "x86_64")) && self.client.profile.is_none()
    }

    fn supports_native_owner_access(&self) -> bool {
        self.client.profile.is_none()
    }

    fn deliver_credential_file(&self, request: Request, reply: nw_ui::Reply) {
        if !self.supports_native_owner_access()
            || !crate::access::credential_file::is_issue(&request.command.id)
        {
            reply(Ok(credentials::denied(&request)));
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save private Numera Wiz credential")
            .set_file_name("numera-wiz.token");
        if let Ok(root) = nw_platform::security::private_directory(&self.client.root) {
            dialog = dialog.set_directory(root);
        }
        let output = dialog.save_file();
        self.credential_delivery
            .start(&self.runtime, self.client.clone(), request, output, reply);
    }

    fn send(&self, request: Request, reply: nw_ui::Reply) {
        if crate::access::credential_file::is_issue(&request.command.id) {
            reply(Ok(credentials::denied(&request)));
            return;
        }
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

#[cfg(feature = "desktop")]
impl NativeUiClient {
    fn save_preview_file(
        &self,
        capture: Request,
        source_sha256: Option<String>,
        control: std::sync::Arc<nw_domain::download::SaveControl>,
        reply: nw_ui::client::DocumentReply,
    ) {
        let (title, filename) = if source_sha256.is_some() {
            ("Save source preview", "source-preview.mp4")
        } else {
            ("Save program preview", "program-preview.mp4")
        };
        let Some(output) = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(filename)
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
                let response = client
                    .save_preview(&capture, &output, source_sha256.as_deref(), &control)
                    .await?;
                if !response.ok {
                    return Err(response
                        .error
                        .unwrap_or_else(|| {
                            nw_domain::DomainError::new(
                                "INVALID_RESPONSE",
                                "The owner rejected the preview without an error",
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
}
