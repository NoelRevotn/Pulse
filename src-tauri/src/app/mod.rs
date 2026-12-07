//! The bar window: a pill at the top center, always on top, that never takes
//! focus and shows the session that most needs the user. It follows
//! `~/.pulse/sessions` with a file watcher and remembers where it was dragged.
//! The automatic lifecycle (#11) and visibility controls (#12) come later.

pub mod details;
pub mod launch;
pub mod visibility;

use crate::state::{self, Shown};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{
    App, AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent,
};

/// Where the pill was left, in `~/.pulse`.
const PLACE_FILE: &str = "bar.json";
/// Gap between the top of the screen's work area and the pill, logical px.
const TOP_GAP: f64 = 4.0; // plus the 4 px frame above the pill: 8 px
/// Writes wait for the drag to settle.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// With no active session, the bar closes after this long.
const CLOSE_AFTER_MS: u64 = 10_000;
/// Time for the pill's exit animation (0.6 s in App.svelte) before quitting.
const LEAVE_ANIMATION: Duration = Duration::from_millis(650);
/// Moves before this time (Unix ms) are Pulse's own, not a drag: not saved,
/// so the pill only sticks to a place the user chose.
static OWN_MOVE_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Moves the window, marking the move as Pulse's own.
fn move_to(window: &WebviewWindow, x: i32, y: i32) -> tauri::Result<()> {
    OWN_MOVE_UNTIL.store(state::now_ms() + 300, Ordering::Relaxed);
    window.set_position(PhysicalPosition::new(x, y))
}

/// The pill's top-center point: it stays centered when its width changes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Place {
    monitor: Option<String>,
    cx: i32,
    y: i32,
}

/// A screen's work area, physical px.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Area {
    fn contains(&self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// The saved place if its monitor is still connected and the point is on it;
/// otherwise the top center of the primary screen.
fn initial_place(
    saved: Option<&Place>,
    monitors: &[(Option<String>, Area)],
    primary: Area,
    scale: f64,
) -> (i32, i32) {
    let still_there = saved.filter(|p| {
        monitors
            .iter()
            .any(|(name, area)| *name == p.monitor && area.contains(p.cx, p.y))
    });
    match still_there {
        Some(p) => (p.cx, p.y),
        None => (
            primary.x + primary.w / 2,
            primary.y + (TOP_GAP * scale).round() as i32,
        ),
    }
}

/// Open sessions, the one that most needs the user first.
#[tauri::command]
pub fn sessions() -> Vec<Shown> {
    state::sessions_dir()
        .map(|d| state::active_sessions(&d, state::now_ms()))
        .unwrap_or_default()
}

/// Resizes the window to the pill (logical px), keeping its top center.
#[tauri::command]
pub fn fit(window: WebviewWindow, width: f64, height: f64) -> Result<(), String> {
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let (pos, size) = (
        window.outer_position().map_err(|e| e.to_string())?,
        window.outer_size().map_err(|e| e.to_string())?,
    );
    let new = PhysicalSize::new(
        (width * scale).ceil() as u32,
        (height * scale).ceil() as u32,
    );
    if new == size {
        return Ok(());
    }
    let cx = pos.x + size.width as i32 / 2;
    window.set_size(new).map_err(|e| e.to_string())?;
    move_to(&window, cx - new.width as i32 / 2, pos.y).map_err(|e| e.to_string())
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    // No Dock icon on macOS.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    let window = app.get_webview_window("main").ok_or("no main window")?;
    let pulse_dir = state::pulse_dir().ok_or("no home directory")?;
    place(&window, &pulse_dir)?;
    remember_place(&window, pulse_dir.join(PLACE_FILE));
    // Visibility first: it reads the fullscreen state before a waiting
    // session can ask to show the pill.
    visibility::start(app.handle());
    watch_sessions(app.handle().clone(), pulse_dir.join("sessions"))?;
    Ok(())
}

fn place(window: &WebviewWindow, pulse_dir: &Path) -> tauri::Result<()> {
    let saved: Option<Place> = std::fs::read(pulse_dir.join(PLACE_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let area = |m: &tauri::Monitor| {
        let (p, s) = (m.work_area().position, m.work_area().size);
        Area {
            x: p.x,
            y: p.y,
            w: s.width as i32,
            h: s.height as i32,
        }
    };
    let monitors: Vec<_> = window
        .available_monitors()?
        .iter()
        .map(|m| (m.name().cloned(), area(m)))
        .collect();
    let Some(primary) = window.primary_monitor()?.or(window.current_monitor()?) else {
        return Ok(()); // no screen info: leave it where the OS put it
    };
    let (cx, y) = initial_place(
        saved.as_ref(),
        &monitors,
        area(&primary),
        primary.scale_factor(),
    );
    // Moving to a screen with another DPI resizes the window: center it again after.
    for _ in 0..2 {
        let width = window.outer_size()?.width as i32;
        move_to(window, cx - width / 2, y)?;
    }
    Ok(())
}

/// Saves the pill's place after it is dragged, once the drag settles.
fn remember_place(window: &WebviewWindow, file: PathBuf) {
    let (tx, rx) = mpsc::channel::<Place>();
    std::thread::spawn(move || {
        while let Ok(mut place) = rx.recv() {
            while let Ok(newer) = rx.recv_timeout(SAVE_AFTER) {
                place = newer;
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&place) {
                let _ = state::write_atomic(&file, &bytes);
            }
        }
    });
    let w = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Moved(pos) = event {
            if state::now_ms() < OWN_MOVE_UNTIL.load(Ordering::Relaxed) {
                return;
            }
            let width = w.outer_size().map_or(0, |s| s.width as i32);
            let monitor = w.current_monitor().ok().flatten();
            let _ = tx.send(Place {
                monitor: monitor.and_then(|m| m.name().cloned()),
                cx: pos.x + width / 2,
                y: pos.y,
            });
        }
    });
}

/// When the bar should close: `idle_since` is when the last active session
/// went away. Returns the new `idle_since` and whether to exit now.
fn countdown(any_active: bool, idle_since: Option<u64>, now_ms: u64) -> (Option<u64>, bool) {
    if any_active {
        return (None, false);
    }
    let since = idle_since.unwrap_or(now_ms);
    (Some(since), now_ms.saturating_sub(since) >= CLOSE_AFTER_MS)
}

/// Sends the open sessions to the UI whenever a session file changes, and on
/// a timer, since a session turns inactive with no file event. Closes the
/// app once no session has been active for `CLOSE_AFTER_MS`.
fn watch_sessions(app: AppHandle, dir: PathBuf) -> notify::Result<()> {
    use notify::Watcher;
    std::fs::create_dir_all(&dir)?;
    let (tx, rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(tx)?;
    watcher.watch(&dir, notify::RecursiveMode::NonRecursive)?;
    std::thread::spawn(move || {
        let _watcher = watcher; // lives as long as this thread
        let mut idle_since = None;
        let mut waiting = std::collections::HashSet::new();
        loop {
            let now = state::now_ms();
            let shown = state::active_sessions(&dir, now);
            // A session that starts waiting on the user brings a hidden pill back.
            let now_waiting: std::collections::HashSet<String> = shown
                .iter()
                .filter(|s| !s.inactive && s.session.status == state::Status::Waiting)
                .map(|s| s.session.session_id.clone())
                .collect();
            if now_waiting.difference(&waiting).next().is_some() {
                visibility::on_new_waiting(&app);
            }
            waiting = now_waiting;
            let close;
            // An open Details window keeps the app up: the user is reading it.
            let in_use = app.get_webview_window("details").is_some();
            (idle_since, close) =
                countdown(in_use || shown.iter().any(|s| !s.inactive), idle_since, now);
            if close {
                let _ = app.emit("closing", ());
                std::thread::sleep(LEAVE_ANIMATION);
                app.exit(0);
                return;
            }
            let _ = app.emit("sessions", shown);
            // Every second while counting down, so the exit is on time.
            let wait = Duration::from_secs(if idle_since.is_some() { 1 } else { 30 });
            match rx.recv_timeout(wait) {
                // One save is several file events (temp file, rename, lock): send once.
                Ok(_) => while rx.recv_timeout(Duration::from_millis(15)).is_ok() {},
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Area = Area {
        x: -1920,
        y: 0,
        w: 1920,
        h: 1040,
    };
    const MAIN: Area = Area {
        x: 0,
        y: 0,
        w: 2560,
        h: 1400,
    };

    #[test]
    fn the_bar_closes_after_a_quiet_grace_period() {
        assert_eq!(countdown(true, None, 100), (None, false));
        // The last session ends: the countdown starts.
        assert_eq!(countdown(false, None, 100), (Some(100), false));
        assert_eq!(
            countdown(false, Some(100), 100 + CLOSE_AFTER_MS - 1),
            (Some(100), false)
        );
        assert_eq!(
            countdown(false, Some(100), 100 + CLOSE_AFTER_MS),
            (Some(100), true)
        );
        // A new session meanwhile cancels it.
        assert_eq!(countdown(true, Some(100), 5_000), (None, false));
    }

    #[test]
    fn the_pill_returns_where_it_was_left_while_that_screen_exists() {
        let screens = [(Some("LEFT".into()), LEFT), (Some("MAIN".into()), MAIN)];
        let left = Place {
            monitor: Some("LEFT".into()),
            cx: -960,
            y: 300,
        };
        assert_eq!(initial_place(Some(&left), &screens, MAIN, 1.5), (-960, 300));
        // First run, or the screen is gone: top center of the primary screen.
        assert_eq!(initial_place(None, &screens, MAIN, 1.5), (1280, 6));
        assert_eq!(
            initial_place(Some(&left), &screens[1..], MAIN, 1.0),
            (1280, 4)
        );
        // Same name but the point is off it (resolution changed).
        let off = Place { y: 5000, ..left };
        assert_eq!(initial_place(Some(&off), &screens, MAIN, 1.0), (1280, 4));
    }
}
