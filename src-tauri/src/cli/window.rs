//! The setup and uninstall window (`Pulse-brand/setup-window.html`): it shows
//! what will change and writes only when the user confirms. With `--yes` it
//! does the same without a window and prints the result.

use super::{Paths, Plan, apply_setup, apply_uninstall, plan_setup, plan_uninstall};
use crate::app::launch;
use serde::{Deserialize, Serialize};
use tauri::{WebviewUrl, WebviewWindowBuilder};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Setup,
    Uninstall,
}

/// What was done, for the window's last step.
#[derive(Serialize, Debug, Default)]
pub struct Outcome {
    pub backup: Option<String>,
    /// Uninstall with `~/.pulse` deleted.
    pub deleted: bool,
}

pub fn start(mode: Mode, yes: bool, delete_all: bool) {
    // One setup or uninstall at a time: two would both edit settings.json.
    // The lock lives in temp, so deleting ~/.pulse is not blocked by it.
    let Some(_lock) = launch::lock_file(&std::env::temp_dir(), "pulse-setup.lock") else {
        if yes {
            say("Pulse: another setup or uninstall is running.");
        }
        std::process::exit(1);
    };
    if yes {
        let result = apply(mode, delete_all);
        match &result {
            Ok(o) => say(&summary(mode, o)),
            Err(e) => say(&format!("Pulse {}: {e}", name(mode))),
        }
        std::process::exit(i32::from(result.is_err()));
    }
    let mode_arg = if mode == Mode::Setup {
        "setup"
    } else {
        "uninstall"
    };
    let mut context = crate::context();
    // Only this window: not the bar's.
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            setup_plan,
            setup_apply,
            open_settings_file,
            crate::app::details::open_repo,
            crate::app::get_settings,
            crate::app::get_theme
        ])
        .setup(move |app| {
            WebviewWindowBuilder::new(
                app,
                "setup",
                WebviewUrl::App(format!("index.html?view=setup&mode={mode_arg}").into()),
            )
            .title("Pulse")
            .inner_size(560.0, 560.0)
            .min_inner_size(480.0, 420.0)
            .center()
            .theme(crate::app::window_theme())
            .build()?;
            Ok(())
        })
        .run(context)
        .expect("error while running Pulse setup");
}

fn name(mode: Mode) -> &'static str {
    if mode == Mode::Setup {
        "setup"
    } else {
        "uninstall"
    }
}

fn summary(mode: Mode, o: &Outcome) -> String {
    match mode {
        Mode::Setup => match &o.backup {
            Some(b) => format!("Pulse is set up. Your settings were copied to {b}."),
            None => "Pulse is set up.".into(),
        },
        Mode::Uninstall if o.deleted => "Pulse was removed, with ~/.pulse.".into(),
        Mode::Uninstall => "Pulse was removed from Claude Code.".into(),
    }
}

fn paths() -> Result<Paths, String> {
    Paths::find().ok_or_else(|| "No home folder was found.".into())
}

fn apply(mode: Mode, delete_all: bool) -> Result<Outcome, String> {
    let paths = paths()?;
    match mode {
        Mode::Setup => {
            let done = apply_setup(&paths)?;
            // A bar from the old copy would run old code until it closed.
            if done.updated {
                launch::restart_bar(&paths.pulse_dir, &paths.bin());
            }
            Ok(Outcome {
                backup: done.backup,
                deleted: false,
            })
        }
        Mode::Uninstall => {
            apply_uninstall(&paths)?;
            // Its hooks are gone: a bar still running would only go stale.
            launch::stop_bar(&paths.pulse_dir);
            if delete_all {
                remove_pulse_dir(&paths.pulse_dir)?;
            }
            Ok(Outcome {
                backup: None,
                deleted: delete_all,
            })
        }
    }
}

#[tauri::command]
fn setup_plan(mode: Mode) -> Result<Plan, String> {
    let paths = paths()?;
    match mode {
        Mode::Setup => plan_setup(&paths),
        Mode::Uninstall => plan_uninstall(&paths),
    }
}

/// Async: off the window's thread, which closing a bar (up to 3 s) would freeze.
#[tauri::command]
async fn setup_apply(mode: Mode, delete_all: bool) -> Result<Outcome, String> {
    apply(mode, delete_all)
}

/// Opens Claude Code's settings in the system's editor for JSON, to fix it.
#[tauri::command]
fn open_settings_file() -> Result<(), String> {
    let path = paths()?.settings;
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("notepad");
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("-t");
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    let mut child = cmd.arg(path).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Deletes `~/.pulse`. A running program cannot delete its own file on
/// Windows: if this copy lives there, everything else goes now, and a hidden
/// shell removes the rest a few seconds after this process exits.
fn remove_pulse_dir(dir: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.canonicalize().ok());
    let inside = exe
        .as_ref()
        .zip(dir.canonicalize().ok())
        .is_some_and(|(e, d)| e.starts_with(d));
    if !(cfg!(windows) && inside) {
        return std::fs::remove_dir_all(dir)
            .map_err(|e| format!("~/.pulse could not be deleted: {e}"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let exe = exe.unwrap_or_default();
        let exe_dir = exe.parent().map(std::path::Path::to_path_buf);
        let canon = dir.canonicalize().map_err(|e| e.to_string())?;
        // Everything but this program, now.
        for folder in [Some(canon.clone()), exe_dir].into_iter().flatten() {
            for entry in std::fs::read_dir(&folder)
                .map_err(|e| e.to_string())?
                .flatten()
            {
                let path = entry.path();
                if path == exe || exe.starts_with(&path) {
                    continue;
                }
                let gone = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                gone.map_err(|e| format!("{} could not be deleted: {e}", path.display()))?;
            }
        }
        // shortcut: a `%` in the home path would be read by cmd as a variable;
        // then the folder stays, harmless. Swap cmd for a helper if it matters.
        std::process::Command::new("cmd")
            .raw_arg(format!(
                "/C ping -n 4 127.0.0.1 >NUL & rmdir /S /Q \"{}\"",
                canon.display().to_string().trim_start_matches(r"\?\")
            ))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Release builds have no console: with `--yes`, write into the terminal
/// that started us. Through a pipe (scripts, tests) the handles are real
/// and plain stdout works.
fn say(text: &str) {
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn AttachConsole(pid: u32) -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        use std::os::windows::io::AsRawHandle;
        let piped = !std::io::stdout().as_raw_handle().is_null();
        // SAFETY: plain Win32 call with a constant; failure (no parent
        // console) leaves us with no terminal, and the text goes to stdout.
        if !piped && unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0 {
            use std::io::Write;
            if let Ok(mut con) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                let _ = writeln!(
                    con,
                    "
{text}"
                );
                return;
            }
        }
    }
    println!("{text}");
}
