//! The Details window, opened from the card or its shortcut: one at a time,
//! and the two actions that leave Pulse (the transcript and the project folder).

use std::path::Path;
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "details";

/// Opens Details on `session_id`, or brings it forward and switches to it;
/// on its settings with `settings` (the ⚙ on the card).
/// Async: building a window from a sync command deadlocks on Windows.
#[tauri::command]
pub async fn open_details(
    app: AppHandle,
    session_id: Option<String>,
    settings: Option<bool>,
) -> Result<(), String> {
    let settings = settings.unwrap_or(false);
    // Only ids that need no escaping go in the URL; others open on the default.
    let session_id = session_id.filter(|id| {
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    });
    if let Some(window) = app.get_webview_window(LABEL) {
        if let Some(id) = session_id {
            let _ = app.emit_to(LABEL, "details-select", id);
        }
        if settings {
            let _ = app.emit_to(LABEL, "details-settings", ());
        }
        let _ = window.unminimize();
        let _ = window.show();
        forward(&window);
        return Ok(());
    }
    let mut url = match session_id {
        Some(id) => format!("index.html?view=details&session={id}"),
        None => "index.html?view=details".into(),
    };
    if settings {
        url.push_str("&page=settings");
    }
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App(url.into()))
        .title("Pulse · Details")
        .inner_size(820.0, 540.0)
        .min_inner_size(640.0, 420.0)
        .center()
        .theme(super::window_theme())
        .build()
        .map(|w| forward(&w))
        .map_err(|e| e.to_string())
}

/// In front and focused. The pill never takes focus, so the app in front
/// keeps it and Windows would open Details behind it: on top for a moment
/// lifts it over that app.
fn forward(window: &tauri::WebviewWindow) {
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
    let _ = window.set_always_on_top(false);
}

/// Opens Pulse's repository in the browser (the "by" link in settings).
/// The address is fixed here, never taken from the page.
#[tauri::command]
pub fn open_repo() -> Result<(), String> {
    const REPO: &str = "https://github.com/NoelRevotn/Pulse";
    #[cfg(windows)]
    let mut cmd = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    let mut child = cmd.arg(REPO).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Shows a session's transcript (selected in its folder) or its project
/// folder. The path comes from the session, never from the page.
#[tauri::command]
pub fn reveal(session_id: String, what: String) -> Result<(), String> {
    let shown = super::sessions()
        .into_iter()
        .find(|s| s.session.session_id == session_id)
        .ok_or("no such session")?;
    let (path, select) = match what.as_str() {
        "transcript" => (shown.session.transcript_path, true),
        "folder" => (shown.session.cwd, false),
        _ => return Err("unknown target".into()),
    };
    let path = path.ok_or("not known for this session")?;
    checked(&path, !select)?;
    let mut child = file_manager(&path, select)
        .spawn()
        .map_err(|e| e.to_string())?;
    // Reaped in the background, so no zombie is left on unix.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The path must be a local folder (for the folder) or file (for the
/// transcript): never something to launch, and never a network path,
/// which Windows would reach out to before anything opens.
fn checked(path: &str, folder: bool) -> Result<(), String> {
    if path.starts_with("\\\\") || path.starts_with("//") {
        return Err("network paths are not opened".into());
    }
    let p = Path::new(path);
    let ok = if folder { p.is_dir() } else { p.is_file() };
    ok.then_some(()).ok_or_else(|| "not found".into())
}

#[cfg(windows)]
fn file_manager(path: &str, select: bool) -> Command {
    use std::os::windows::process::CommandExt;
    let path = path.replace('/', "\\");
    let mut c = Command::new("explorer");
    // Explorer parses its own command line: the path is quoted after the comma.
    if select {
        c.raw_arg(format!("/select,\"{path}\""));
    } else {
        c.arg(path);
    }
    c
}

#[cfg(target_os = "macos")]
fn file_manager(path: &str, select: bool) -> Command {
    let mut c = Command::new("open");
    if select {
        c.arg("-R");
    }
    c.arg(path);
    c
}

#[cfg(all(unix, not(target_os = "macos")))]
fn file_manager(path: &str, select: bool) -> Command {
    // xdg-open cannot select a file: open the folder holding it.
    let dir = if select {
        Path::new(path).parent().unwrap_or(Path::new(path))
    } else {
        Path::new(path)
    };
    let mut c = Command::new("xdg-open");
    c.arg(dir);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_folder_or_file_of_the_right_kind() {
        let dir = std::env::temp_dir().join(format!("pulse-reveal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.jsonl");
        std::fs::write(&file, "").unwrap();
        let (d, f) = (dir.to_str().unwrap(), file.to_str().unwrap());
        assert!(checked(d, true).is_ok());
        assert!(checked(f, false).is_ok());
        assert!(
            checked(f, true).is_err(),
            "a file is never opened as the folder"
        );
        assert!(checked(d, false).is_err());
        assert!(checked(r"\\host\share", true).is_err());
        assert!(checked("//host/share", true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
