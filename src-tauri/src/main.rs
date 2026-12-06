// Prevents an extra console window on Windows in release builds. Do not remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // CLI modes return before Tauri starts, so hooks stay fast.
    match args.as_slice() {
        [_, cmd, agent, event, ..] if cmd == "hook" => {
            return pulse_lib::agents::hook(agent, event);
        }
        [_, cmd, agent, ..] if cmd == "statusline" => return pulse_lib::agents::statusline(agent),
        _ => {}
    }
    pulse_lib::run();
}
