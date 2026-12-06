//! Pulse: a live status bar for AI coding agents.
//!
//! Layout:
//! - `state`  — agent-agnostic sessions, normalized events/status, atomic writes
//! - `agents` — one module per coding agent (Claude Code first)
//! - `app`    — the bar window, its lifecycle and fullscreen handling
//! - `cli`    — `pulse setup` / `pulse uninstall`

pub mod agents;
pub mod app;
pub mod cli;
pub mod state;

/// Starts the desktop app (the bar).
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app::sessions, app::fit])
        .setup(app::setup)
        .run(tauri::generate_context!())
        .expect("error while running the Pulse app");
}
