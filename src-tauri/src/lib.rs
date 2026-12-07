//! Pulse: a live status bar for AI coding agents.
//!
//! Layout:
//! - `state`  — agent-agnostic sessions, normalized events/status, atomic writes
//! - `agents` — one module per coding agent (Claude Code first)
//! - `app`    — the bar window, its lifecycle and fullscreen handling
//! - `cli`    — `pulse setup` / `pulse uninstall`
//! - `settings` — the user's settings, `~/.pulse/settings.json`

pub mod agents;
pub mod app;
pub mod cli;
pub mod settings;
pub mod state;
pub mod theme;

/// Starts the desktop app (the bar). `restarted`: opened by the old bar's
/// Restart now, which still holds the lock for a moment.
pub fn run(restarted: bool) {
    // One bar at a time: a second one exits before opening a window.
    let Some(dir) = state::pulse_dir() else {
        return;
    };
    let tries = if restarted { 50 } else { 1 };
    let Some(_lock) = (0..tries).find_map(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        app::launch::lock(&dir)
    }) else {
        return;
    };
    app::launch::write_pid(&dir);
    low_end();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app::sessions,
            app::set_order,
            app::dismiss_session,
            app::quit,
            app::canvas,
            app::pointer_on,
            app::visibility::hide,
            app::card_up,
            app::details::open_details,
            app::details::reveal,
            app::details::open_repo,
            app::get_settings,
            app::get_theme,
            app::set_settings,
            app::reset_position,
            app::low_end_running,
            app::restart
        ])
        .setup(app::setup)
        .run(context())
        .expect("error while running the Pulse app");
}

/// Low-end mode: WebView2 without the GPU (~17 MB less). Read once, before
/// any window: every WebView of the bar shares this environment. Keeps the
/// arguments wry passes by default, which this variable replaces.
fn low_end() {
    #[cfg(windows)]
    if settings::current().low_end {
        // SAFETY: at start, before Tauri or any other thread exists.
        unsafe {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu",
            );
        }
        app::LOW_END_RUNNING.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The app's config and pages. Made in one place, so they are embedded once
/// for the bar and the setup window both.
pub(crate) fn context() -> tauri::Context {
    tauri::generate_context!()
}
