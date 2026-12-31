//! The Melt app shared by the desktop launcher and the Android shared library.
//! `preview` stays public for the reproducible benchmark.
#[cfg(target_os = "android")]
mod android;
mod app;
mod library;
mod lifecycle;
pub mod preview;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    app::run();
}
