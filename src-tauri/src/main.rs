// Prevents an extra console window on Windows in release builds. Do not remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("log") {
        pulse_lib::cli::log::run(args.get(2).map_or("hook", String::as_str));
        return;
    }
    pulse_lib::run();
}
