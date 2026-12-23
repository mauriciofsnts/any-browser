#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

mod accounts;
mod app;
mod s3;
mod sync;
mod theme;
mod transfer;
mod trash;

#[cfg(test)]
mod tests;

/// The window and taskbar icon.
fn app_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icons/icon-256.png"))
        .expect("embedded icon")
        .to_rgba8();
    egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

fn main() -> eframe::Result {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("any-browser-io")
        .build()
        .expect("tokio runtime");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Any Browser")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([760.0, 460.0])
            .with_drag_and_drop(true)
            .with_app_id("any-browser")
            .with_icon(app_icon()),
        ..Default::default()
    };

    let handle = runtime.handle().clone();
    let result = eframe::run_native(
        "Any Browser",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, handle)))),
    );
    runtime.shutdown_background();
    result
}
