//! Tauri v2 desktop shell entry point with async owner bootstrap and lease heartbeat.

pub mod commands;
pub mod gpu_host;
pub mod window_chrome;

use std::sync::Arc;

use anyhow::Result;
use tauri::Manager;

use crate::client::NativeClient;
use commands::AppState;
use gpu_host::GpuHostState;

pub async fn run(client: NativeClient) -> Result<()> {
    let bootstrap_started = std::time::Instant::now();
    let headless_qa = window_chrome::should_start_headless();
    let sync_attach = std::env::var_os("NUMERA_WIZ_SYNC_ATTACH")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));

    let lease = uuid::Uuid::new_v4().to_string();
    let bg_client = client.clone();
    let bg_lease = lease.clone();
    let lease_task = if sync_attach {
        client.attach().await?;
        client.client_lease(&lease, false).await?;
        tokio::spawn(async move { renew_lease_loop(bg_client, bg_lease).await })
    } else {
        tokio::spawn(async move {
            if let Err(err) = bg_client.attach().await {
                tracing::error!(%err, "Background native owner attach failed");
                return;
            }
            if let Err(err) = bg_client.client_lease(&bg_lease, false).await {
                tracing::error!(%err, "Background native owner lease failed");
                return;
            }
            renew_lease_loop(bg_client, bg_lease).await;
        })
    };

    let gpu = Arc::new(GpuHostState::default());
    let gpu_for_setup = Arc::clone(&gpu);
    let gpu_for_shutdown = Arc::clone(&gpu);
    let state = AppState {
        client: client.clone(),
        gpu,
    };

    let builder = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::get_gpu_surface_status,
            commands::set_gpu_backend,
            commands::set_viewport_rect,
            commands::set_preview_frame,
            commands::update_color_grade,
            commands::get_ffmpeg_status,
            commands::validate_ffmpeg_path,
            commands::studio_command,
            commands::save_preferences,
            commands::window_action,
            commands::is_window_maximized,
            commands::open_external_url,
            commands::list_registry_commands,
        ])
        .setup(move |app| {
            if let Some(win) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = win.set_icon(icon.clone());
                }
                window_chrome::apply_startup_window_state(&win, headless_qa);
                #[cfg(windows)]
                {
                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(handle) = win.window_handle()
                        && let RawWindowHandle::Win32(win32) = handle.as_raw()
                    {
                        let hwnd = win32.hwnd.get();
                        nw_platform::windows_titlebar::apply_window_taskbar_icon(hwnd);
                        gpu_for_setup.attach_to_parent_hwnd(hwnd);
                    }
                }
            }
            tracing::info!(
                elapsed_ms = bootstrap_started.elapsed().as_millis(),
                headless_qa,
                "Tauri v2 Studio window initialized"
            );
            Ok(())
        });

    let run_res = builder.run(tauri::generate_context!());
    gpu_for_shutdown.shutdown();
    lease_task.abort();
    let _ = client.client_lease(&lease, true).await;
    run_res.map_err(|e| anyhow::anyhow!("Tauri desktop failed: {e}"))
}

async fn renew_lease_loop(heartbeat: NativeClient, heartbeat_id: String) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        if let Err(error) = heartbeat.client_lease(&heartbeat_id, false).await {
            if error
                .downcast_ref::<nw_domain::DomainError>()
                .is_some_and(|e| {
                    matches!(
                        e.code.as_str(),
                        "OWNER_IDENTITY_CONFLICT" | "OWNER_VERSION_CONFLICT" | "PERMISSION_DENIED"
                    )
                })
            {
                break;
            }
            tracing::debug!("Native editor lease renewal will retry");
        }
    }
}
