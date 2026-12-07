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
    let Some(_lock) = state::pulse_dir().and_then(|d| app::launch::lock(&d)) else {
        return;
    };
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app::sessions,
            app::fit,
            app::visibility::hide,
            app::card_up,
            app::details::open_details,
            app::details::reveal,
            app::details::open_repo,
            app::get_settings,
            app::get_theme,
            app::set_settings,
            app::reset_position
        ])
        .setup(app::setup)
        .run(tauri::generate_context!())
        .expect("error while running the Pulse app");
}
