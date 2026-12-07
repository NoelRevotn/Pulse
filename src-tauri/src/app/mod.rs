//! The bar window: a pill at the top center, always on top, that never takes
//! focus and shows the session that most needs the user. It follows
//! `~/.pulse/sessions` with a file watcher and remembers where it was dragged.
//! The automatic lifecycle (#11) and visibility controls (#12) come later.

pub mod details;
mod ghost;
pub mod launch;
pub mod visibility;

use crate::state::{self, Shown};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{
    App, AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent,
};

/// Where the pill was left, in `~/.pulse`.
const PLACE_FILE: &str = "bar.json";
/// The pill's distance from the work area's edges, logical px: where it
/// starts (top center) and where its snap points are. Clear of browser tabs.
const PILL_MARGIN: f64 = 48.0;
/// A drop this close to a snap point (pill top center to point) snaps to it;
/// anywhere else the pill stays where it was dropped. Logical px.
const SNAP_RADIUS: f64 = 32.0;
/// Closer than this to a snap point, its placeholder shows. Logical px.
const GHOST_RADIUS: f64 = 96.0;
/// The pill stays at least this far inside the work area. Logical px.
const EDGE: f64 = 8.0;
/// The window's frame around the pill (`.frame` in App.svelte), logical px.
const FRAME_TOP: f64 = 4.0;
const FRAME_SIDE: f64 = 12.0;
const FRAME_BOTTOM: f64 = 34.0;
const PILL_HEIGHT: f64 = 32.0;
/// Writes wait for the drag to settle.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// With no active session, the bar closes after this long.
const CLOSE_AFTER_MS: u64 = 10_000;
/// Time for the pill's exit animation (0.6 s in App.svelte) before quitting.
const LEAVE_ANIMATION: Duration = Duration::from_millis(650);
/// Moves before this time (Unix ms) are Pulse's own, not a drag: not saved,
/// so the pill only sticks to a place the user chose.
static OWN_MOVE_UNTIL: AtomicU64 = AtomicU64::new(0);
/// How far the window's center is from the pill's (physical px): non-zero
/// while an open card is shifted to stay on screen next to an edge.
static SHIFT: AtomicI32 = AtomicI32::new(0);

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
            primary.y + ((PILL_MARGIN - FRAME_TOP) * scale).round() as i32,
        ),
    }
}

/// The snap point nearest to a dropped window (`cx`, `y`: its top center),
/// if within `SNAP_RADIUS`. `width` is the window's.
fn snap(cx: i32, y: i32, area: Area, width: i32, scale: f64) -> Option<(i32, i32)> {
    nearest(cx, y, area, width, scale)
        .filter(|(_, d)| *d <= SNAP_RADIUS * scale)
        .map(|(p, _)| p)
}

/// The nearest snap point and its distance: the pill's top center 48 px in
/// from the top or bottom edge, at the left, center or right (as the
/// window's top center, like `cx`, `y`).
fn nearest(cx: i32, y: i32, area: Area, width: i32, scale: f64) -> Option<((i32, i32), f64)> {
    let px = |v: f64| (v * scale).round() as i32;
    let pill_w = width - px(2.0 * FRAME_SIDE);
    let m = px(PILL_MARGIN);
    let xs = [
        area.x + m + pill_w / 2,
        area.x + area.w / 2,
        area.x + area.w - m - pill_w / 2,
    ];
    let ys = [
        area.y + m - px(FRAME_TOP),
        area.y + area.h - m - px(PILL_HEIGHT) - px(FRAME_TOP),
    ];
    ys.iter()
        .flat_map(|&sy| xs.iter().map(move |&sx| (sx, sy)))
        .map(|(sx, sy)| ((sx, sy), f64::from(sx - cx).hypot(f64::from(sy - y))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// A dropped window moved so that its pill is whole on the screen, `EDGE`
/// inside the work area. `cx`, `y`: the window's top center.
fn inside(cx: i32, y: i32, area: Area, width: i32, scale: f64) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    let pill_w = width - px(2.0 * FRAME_SIDE);
    let (top, edge) = (px(FRAME_TOP), px(EDGE));
    let lo = area.y + edge;
    // The whole window, hide button included, stays above the bottom edge.
    let hi = area.y + area.h - px(PILL_HEIGHT + FRAME_BOTTOM);
    (
        within(cx, pill_w, area, scale),
        (y + top).clamp(lo, hi.max(lo)) - top,
    )
}

/// The pill's center moved so the whole pill is `EDGE` inside the area.
fn within(pill_cx: i32, pill_w: i32, area: Area, scale: f64) -> i32 {
    let edge = (EDGE * scale).round() as i32;
    let lo = area.x + edge + pill_w / 2;
    let hi = area.x + area.w - edge - (pill_w - pill_w / 2);
    pill_cx.clamp(lo, hi.max(lo))
}

/// Where a window `win_w` wide goes for a pill centered at `pill_cx`: the
/// pill stays whole on the screen, and a card wider than the pill is
/// centered on it unless that leaves the screen; then it lines up with the
/// pill's side by that edge. Returns the window's x and the pill's center.
fn frame_x(pill_cx: i32, pill_w: i32, win_w: i32, area: Area, scale: f64) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    let pill_cx = within(pill_cx, pill_w, area, scale);
    let (side, edge) = (px(FRAME_SIDE), px(EDGE));
    let centered = pill_cx - win_w / 2;
    let x = if centered + side < area.x + edge {
        pill_cx - pill_w / 2 - side
    } else if centered + win_w - side > area.x + area.w - edge {
        pill_cx + (pill_w - pill_w / 2) + side - win_w
    } else {
        centered
    };
    (x, pill_cx)
}

/// The work area and scale of the window's screen.
fn work_area(window: &WebviewWindow) -> Option<(Area, f64)> {
    let m = window.current_monitor().ok()??;
    let (p, s) = (m.work_area().position, m.work_area().size);
    let area = Area {
        x: p.x,
        y: p.y,
        w: s.width as i32,
        h: s.height as i32,
    };
    Some((area, m.scale_factor()))
}

/// Whether the card should open upward: the pill is in the lower half of
/// its screen, where a card growing down would leave the screen.
#[tauri::command]
pub fn card_up(window: WebviewWindow) -> bool {
    let (Ok(pos), Ok(Some(m))) = (window.outer_position(), window.current_monitor()) else {
        return false;
    };
    let (p, s) = (m.work_area().position, m.work_area().size);
    lower_half(pos.y, p.y, s.height as i32)
}

/// `y` is in the lower half of a work area starting at `top`, `h` high.
fn lower_half(y: i32, top: i32, h: i32) -> bool {
    y > top + h / 2 && y < top + h
}

/// Open sessions, the one that most needs the user first.
#[tauri::command]
pub fn sessions() -> Vec<Shown> {
    state::sessions_dir()
        .map(|d| state::active_sessions(&d, state::now_ms()))
        .unwrap_or_default()
}

/// Resizes the window to the pill (logical px), keeping the pill where it
/// is: the top stays, or the bottom while the card opens upward (`up`).
/// `pill` is the pill's width. Returns how far the window's center is from
/// the pill's (logical px), so the page keeps the pill in place when an open
/// card is shifted to stay on the screen.
#[tauri::command]
pub fn fit(
    window: WebviewWindow,
    width: f64,
    height: f64,
    up: bool,
    pill: f64,
) -> Result<f64, String> {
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
        return Ok(f64::from(SHIFT.load(Ordering::Relaxed)) / scale);
    }
    let pill_cx = pos.x + size.width as i32 / 2 - SHIFT.load(Ordering::Relaxed);
    let y = if up {
        pos.y + size.height as i32 - new.height as i32
    } else {
        pos.y
    };
    let win_w = new.width as i32;
    let (x, pill_cx) = match work_area(&window) {
        Some((area, s)) => frame_x(pill_cx, (pill * scale).round() as i32, win_w, area, s),
        None => (pill_cx - win_w / 2, pill_cx),
    };
    let shift = x + win_w / 2 - pill_cx;
    SHIFT.store(shift, Ordering::Relaxed);
    window.set_size(new).map_err(|e| e.to_string())?;
    move_to(&window, x, y).map_err(|e| e.to_string())?;
    Ok(f64::from(shift) / scale)
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    // No Dock icon on macOS.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    let window = app.get_webview_window("main").ok_or("no main window")?;
    let pulse_dir = state::pulse_dir().ok_or("no home directory")?;
    place(&window, &pulse_dir)?;
    // The snap points' placeholder: hidden until a drag comes near one. Only
    // a nicety: without it the pill still snaps.
    if CAN_SNAP {
        let _ = ghost::create(app.handle());
    }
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

/// Saves the pill's place after it is dragged, once the drag settles,
/// snapping it to a nearby snap point first.
fn remember_place(window: &WebviewWindow, file: PathBuf) {
    let (tx, rx) = mpsc::channel::<Place>();
    let win = window.clone();
    std::thread::spawn(move || {
        while let Ok(mut place) = rx.recv() {
            // Settled and released: a pause mid-drag is not a drop.
            loop {
                match rx.recv_timeout(SAVE_AFTER) {
                    Ok(newer) => place = newer,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) if !mouse_held() => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            // Only where the drop itself is known (Windows): elsewhere a pause
            // mid-drag would move the window under the user's hand.
            if !CAN_SNAP {
                if let Ok(bytes) = serde_json::to_vec_pretty(&place) {
                    let _ = state::write_atomic(&file, &bytes);
                }
                continue;
            }
            ghost::hide(win.app_handle());
            let _ = win.emit_to("main", "dropped", ());
            // A snap point near, or else whole on the screen.
            if let (Some((area, scale)), Ok(size)) = (work_area(&win), win.outer_size()) {
                let width = size.width as i32;
                let (cx, y) = snap(place.cx, place.y, area, width, scale)
                    .unwrap_or_else(|| inside(place.cx, place.y, area, width, scale));
                if (cx, y) != (place.cx, place.y) && move_to(&win, cx - width / 2, y).is_ok() {
                    place.cx = cx;
                    place.y = y;
                }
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
            // shortcut: a drag with the card open is not saved (the window's
            // top is not the pill's when the card opens upward); save it from
            // the page if people drag by the card.
            if !collapsed(&w) {
                return;
            }
            let width = w.outer_size().map_or(0, |s| s.width as i32);
            if CAN_SNAP {
                show_ghost(&w, pos.x + width / 2, pos.y, width);
            }
            let monitor = w.current_monitor().ok().flatten();
            let _ = tx.send(Place {
                monitor: monitor.and_then(|m| m.name().cloned()),
                cx: pos.x + width / 2,
                y: pos.y,
            });
        }
    });
}

/// The window is just the pill and its frame (no card).
fn collapsed(window: &WebviewWindow) -> bool {
    let (Ok(size), Ok(scale)) = (window.outer_size(), window.scale_factor()) else {
        return false;
    };
    let height = (FRAME_TOP + PILL_HEIGHT + FRAME_BOTTOM) * scale;
    f64::from(size.height) <= height.ceil() + 1.0
}

/// While dragging: the nearest snap point's placeholder, if close enough;
/// lit when a drop would snap to it.
fn show_ghost(window: &WebviewWindow, cx: i32, y: i32, width: i32) {
    let app = window.app_handle();
    let Some((area, scale)) = work_area(window) else {
        return ghost::hide(app);
    };
    match nearest(cx, y, area, width, scale) {
        Some(((sx, sy), d)) if d <= GHOST_RADIUS * scale => {
            let px = |v: f64| (v * scale).round() as i32;
            let pill_w = width - px(2.0 * FRAME_SIDE);
            ghost::show(
                app,
                (sx - pill_w / 2, sy + px(FRAME_TOP)),
                (pill_w, px(PILL_HEIGHT)),
                d <= SNAP_RADIUS * scale,
            );
        }
        _ => ghost::hide(app),
    }
}

/// Snapping and moving inside on drop need to know when the button is
/// released, which only Windows tells here (`mouse_held`).
const CAN_SNAP: bool = cfg!(windows);

/// A mouse button is down (the drag is still going on).
#[cfg(windows)]
fn mouse_held() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    // Physical buttons: left or right, so swapped buttons count too.
    unsafe { GetAsyncKeyState(0x01) < 0 || GetAsyncKeyState(0x02) < 0 }
}
/// shortcut: no button check off Windows, so no snapping there (`CAN_SNAP`);
/// add one (CGEventSource / X11) to enable it.
#[cfg(not(windows))]
fn mouse_held() -> bool {
    false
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
        assert_eq!(initial_place(None, &screens, MAIN, 1.5), (1280, 66));
        assert_eq!(
            initial_place(Some(&left), &screens[1..], MAIN, 1.0),
            (1280, 44)
        );
        // Same name but the point is off it (resolution changed).
        let off = Place { y: 5000, ..left };
        assert_eq!(initial_place(Some(&off), &screens, MAIN, 1.0), (1280, 44));
    }

    #[test]
    fn the_pill_stays_whole_on_the_screen() {
        // 324 px window, 300 px pill; dropped half off the right edge.
        assert_eq!(inside(2560, 300, MAIN, 324, 1.0), (2560 - 8 - 150, 300));
        // Off the left, above the top and below the bottom.
        assert_eq!(inside(-40, -30, MAIN, 324, 1.0), (8 + 150, 8 - 4));
        assert_eq!(
            inside(1280, 1390, MAIN, 324, 1.0),
            (1280, 1400 - 32 - 34 - 4) // the hide button stays on screen too
        );
        // Already inside: unchanged. Left screen at 150 %.
        assert_eq!(inside(1280, 300, MAIN, 324, 1.0), (1280, 300));
        assert_eq!(inside(-1900, 300, LEFT, 486, 1.5), (-1920 + 12 + 225, 300));
    }

    #[test]
    fn an_open_card_lines_up_with_the_pill_by_an_edge() {
        // Pill 300 wide at 200 from the left; the card window 424 wide.
        let (x, cx) = frame_x(200, 300, 424, MAIN, 1.0);
        assert_eq!((x, cx), (200 - 150 - 12, 200)); // card left = pill left
        // By the right edge: card right = pill right.
        let (x, _) = frame_x(2400, 300, 424, MAIN, 1.0);
        assert_eq!(x + 424 - 12, 2400 + 150);
        // In the middle: centered on the pill.
        assert_eq!(frame_x(1280, 300, 424, MAIN, 1.0), (1280 - 212, 1280));
        // The collapsed window is just the pill's frame: centered.
        assert_eq!(frame_x(200, 300, 324, MAIN, 1.0), (200 - 162, 200));
        // A pill that grew past the edge comes back inside.
        assert_eq!(frame_x(2540, 300, 324, MAIN, 1.0).1, 2560 - 8 - 150);
    }

    #[test]
    fn the_card_opens_upward_in_the_lower_half_of_its_own_screen() {
        assert!(!lower_half(100, 0, 1400));
        assert!(lower_half(900, 0, 1400));
        // A screen below the primary one, and one above it.
        assert!(!lower_half(1200, 1080, 1080));
        assert!(lower_half(1700, 1080, 1080));
        assert!(!lower_half(-1000, -1080, 1080));
        assert!(lower_half(-300, -1080, 1080));
    }

    #[test]
    fn a_drop_snaps_only_right_by_a_point() {
        // A 324 px window: a 300 px pill. Top right point: pill right edge 48
        // px in, so its top center is at 2560 - 48 - 150, window top at 44.
        let top_right = (2560 - 48 - 150, 44);
        assert_eq!(snap(2362, 44, MAIN, 324, 1.0), Some(top_right));
        // Within 32 px snaps; 33 px away stays put.
        assert_eq!(snap(2362 - 32, 44, MAIN, 324, 1.0), Some(top_right));
        assert_eq!(snap(2362 - 33, 44, MAIN, 324, 1.0), None);
        assert_eq!(snap(2362 - 20, 44 + 20, MAIN, 324, 1.0), Some(top_right));
        // Bottom center: pill bottom 48 px above the work area's bottom.
        assert_eq!(
            snap(1270, 1300, MAIN, 324, 1.0),
            Some((1280, 1400 - 48 - 32 - 4))
        );
        // The middle of the screen has no point.
        assert_eq!(snap(1280, 700, MAIN, 324, 1.0), None);
        // A screen left of the primary one, at 150 %.
        let pill = (324.0 * 1.5) as i32;
        let left_top = (-1920 + 72 + (pill - 36) / 2, 66);
        assert_eq!(snap(left_top.0 + 40, 66, LEFT, pill, 1.5), Some(left_top));
        assert_eq!(snap(left_top.0 + 49, 66, LEFT, pill, 1.5), None);
    }
}
