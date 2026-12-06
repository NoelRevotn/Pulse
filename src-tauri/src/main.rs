// Prevents an extra console window on Windows in release builds. Do not remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // CLI modes return before Tauri starts, so hooks stay fast.
    if let [_, cmd, agent, event, ..] = args.as_slice()
        && cmd == "hook"
    {
        pulse_lib::agents::hook(agent, event);
        return;
    }
    pulse_lib::run();
}
