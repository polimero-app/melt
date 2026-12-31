//! Desktop launcher: CLI dispatch and Linux startup settings, then the shared app.
//! Mobile builds load the library through `tauri::mobile_entry_point` instead.

#[cfg(desktop)]
const SHM_RENDERER_ENV: &str = "WEBKIT_DMABUF_RENDERER_FORCE_SHM";

/// Avoids Wayland DMA-BUF presentation failures without disabling the renderer
/// and leaving WebCodecs without a shared GL display. An explicit "0" wins.
#[cfg(desktop)]
fn forces_shm_renderer(already_set: bool, wayland_session: bool) -> bool {
    cfg!(target_os = "linux") && wayland_session && !already_set
}

#[cfg(desktop)]
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        std::process::exit(melt_cli::run(
            &args,
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        ));
    }

    if forces_shm_renderer(
        std::env::var_os(SHM_RENDERER_ENV).is_some(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
    ) {
        // SAFETY: before GTK and the runtime start any threads.
        unsafe { std::env::set_var(SHM_RENDERER_ENV, "1") };
    }

    melt_desktop::run();
}

#[cfg(mobile)]
fn main() {
    melt_desktop::run();
}

#[cfg(test)]
mod renderer_tests {
    use super::forces_shm_renderer;

    #[test]
    fn defaults_to_shared_memory_only_on_an_unconfigured_wayland_session() {
        for (already_set, wayland, expected) in [
            (false, true, cfg!(target_os = "linux")),
            (true, true, false),
            (false, false, false),
            (true, false, false),
        ] {
            assert_eq!(forces_shm_renderer(already_set, wayland), expected);
        }
    }
}
