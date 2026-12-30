//! The Melt app shared by the desktop launcher and the Android shared library.
//! `preview` stays public for the reproducible benchmark.
mod app;
pub mod preview;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    app::run();
}
