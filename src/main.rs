#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod controls;
mod dialogs;
mod gallery;
mod imageview;
mod install;
mod ipc;
mod media;
mod media_keys;
mod mpv;
mod platform;
mod player;
mod settings;
mod thumbs;
mod ui_util;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    if let Some(pid) = args.iter().find_map(|a| a.strip_prefix("--wait-pid=")).and_then(|p| p.parse().ok()) {
        install::wait_for_pid(pid);
    }
    if args.iter().any(|a| a == "--install") {
        install::install_and_exit(&args);
    }
    if args.iter().any(|a| a == "--uninstall") {
        install::uninstall_and_exit();
    }
    if install::is_installed_copy() {
        install::cleanup_old_files();
    }
    // Windows records every file Explorer opens with us; drop it (also in a forwarding instance).
    platform::forget_recent();

    let paths: Vec<PathBuf> = std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from).collect();
    let paths: Vec<PathBuf> = paths.into_iter().map(|p| std::path::absolute(&p).unwrap_or(p)).collect();
    let settings = settings::Settings::load();

    let mut ipc_rx = None;
    if settings.single_instance {
        if ipc::send_to_running(&paths) {
            return Ok(());
        }
        let ctx_slot: std::sync::Arc<std::sync::Mutex<Option<egui::Context>>> = Default::default();
        let slot = ctx_slot.clone();
        ipc_rx = ipc::listen(move || {
            if let Some(c) = slot.lock().unwrap().as_ref() {
                c.request_repaint();
            }
        })
        .map(|rx| (rx, ctx_slot));
    }

    let size = settings.window_size.unwrap_or([1280.0, 760.0]);
    let viewport = egui::ViewportBuilder::default()
        .with_title("BMPlayer")
        .with_app_id("bmplayer")
        .with_inner_size(size)
        .with_min_inner_size([480.0, 320.0])
        .with_maximized(settings.maximized)
        .with_drag_and_drop(true)
        .with_icon(platform::app_icon(64));
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    eframe::run_native(
        "BMPlayer",
        options,
        Box::new(move |cc| {
            let rx = ipc_rx.map(|(rx, slot)| {
                *slot.lock().unwrap() = Some(cc.egui_ctx.clone());
                rx
            });
            Ok(Box::new(app::App::new(cc, paths, rx)))
        }),
    )
}
