use std::sync::Arc;

use eframe::egui;

pub mod ai;
pub mod app;
pub mod core;
pub mod ide;
pub mod menu;
pub mod native;
pub mod services;
pub mod settings;
pub mod terminal;
pub mod theme;
pub mod ui;
pub mod voice;
pub mod whisper;

pub const APP_NAME: &str = "Palm";

/// Palm inherits `PWD` from whatever launched it (a shell, `open`), which
/// rarely matches its real working directory. Tools started later would
/// read it and work in the wrong folder, so drop it before any thread exists.
fn forget_launch_directory() {
    let real = std::env::current_dir().ok();
    let stale = std::env::var_os("PWD").map(std::path::PathBuf::from);
    if stale.is_some() && stale != real {
        std::env::remove_var("PWD");
        std::env::remove_var("OLDPWD");
    }
}
pub const APP_ID: &str = "app.palm.Palm";

pub fn run() -> eframe::Result<()> {
    forget_launch_directory();
    let _ = native::install_crash_guard();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("palm-async")
        .build()
        .expect("failed to start async runtime");

    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([980.0, 620.0])
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_buttons_shown(true)
        .with_app_id(APP_ID)
        .with_icon(egui::IconData {
            // 256×256 RGBA render of assets/brand/Palm-1024.png (see make_icon.py).
            rgba: include_bytes!("../assets/brand/Palm-256.rgba").to_vec(),
            width: 256,
            height: 256,
        });

    let native_options = eframe::NativeOptions {
        viewport,
        // One frame in flight rather than wgpu's default two, so what you
        // click or type reaches the screen a frame sooner.
        wgpu_options: egui_wgpu::WgpuConfiguration { desired_maximum_frame_latency: Some(1), ..Default::default() },
        ..Default::default()
    };

    let app_rt = Arc::new(rt);
    eframe::run_native(
        APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(app::PalmApp::new(cc, app_rt)))),
    )
}
