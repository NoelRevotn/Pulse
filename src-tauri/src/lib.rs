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

/// Starts the desktop app (the bar).
pub fn run() {
    // One bar at a time: a second one exits before opening a window.
    let Some(dir) = state::pulse_dir() else {
        return;
    };
    let Some(_lock) = app::launch::lock(&dir) else {
        return;
    };
    app::launch::write_pid(&dir);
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
            app::snap_ghost
        ])
        .setup(app::setup)
        .run(context())
        .expect("error while running the Pulse app");
}

/// The app's config and pages. Made in one place, so they are embedded once
/// for the bar and the setup window both.
pub(crate) fn context() -> tauri::Context {
    tauri::generate_context!()
}
