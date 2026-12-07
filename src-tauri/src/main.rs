// Prevents an extra console window on Windows in release builds. Do not remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pulse_lib::cli::window::Mode;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    // CLI modes return before Tauri starts, so hooks stay fast.
    match args.as_slice() {
        [_, cmd, agent, event, ..] if cmd == "hook" => {
            return pulse_lib::agents::hook(agent, event);
        }
        [_, cmd, agent, ..] if cmd == "statusline" => return pulse_lib::agents::statusline(agent),
        [_, cmd, ..] if cmd == "setup" => {
            return pulse_lib::cli::window::start(Mode::Setup, has("--yes"), false);
        }
        [_, cmd, ..] if cmd == "uninstall" => {
            return pulse_lib::cli::window::start(Mode::Uninstall, has("--yes"), has("--all"));
        }
        [_, flag, ..] if flag == "--bar" => {}
        // Opened by hand (a double-click, or the install script): set up first
        // if Claude Code does not use Pulse yet. Dev builds go straight to the bar.
        [_] if !cfg!(debug_assertions) && pulse_lib::cli::needs_setup() => {
            return pulse_lib::cli::window::start(Mode::Setup, false, false);
        }
        _ => {}
    }
    pulse_lib::run(has(pulse_lib::app::launch::AFTER_RESTART));
}
