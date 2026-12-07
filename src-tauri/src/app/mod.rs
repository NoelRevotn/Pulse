//! The bar window: a pill at the top center, always on top, that never takes
//! focus and shows the session that most needs the user. It follows
//! `~/.pulse/sessions` with a file watcher and remembers where it was dragged.
//! The automatic lifecycle (#11) and visibility controls (#12) come later.

pub mod details;
mod ghost;
pub mod launch;
mod memory;
pub mod visibility;

use crate::settings::{self, Settings, ThemeMode};
use crate::state::{self, Shown};
use crate::theme::{self, Theme};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
/// Further from the top, where the pill bounces back in from: clear of the
/// edge, so the bounce shows. Logical px.
const TOP_EDGE: f64 = 24.0;
/// The window's frame around the pill (`.frame` in App.svelte), logical px.
const FRAME_TOP: f64 = 16.0;
const FRAME_SIDE: f64 = 22.0;
const FRAME_BOTTOM: f64 = 34.0;
const PILL_HEIGHT: f64 = 32.0;
/// Writes wait for the drag to settle.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// Time for the pill's exit animation (0.6 s in App.svelte) before quitting.
const LEAVE_ANIMATION: Duration = Duration::from_millis(650);
/// Moves before this time (Unix ms) are Pulse's own, not a drag: not saved,
/// so the pill only sticks to a place the user chose.
static OWN_MOVE_UNTIL: AtomicU64 = AtomicU64::new(0);
/// When a move last came with a mouse button held (ms).
static LAST_HELD_MOVE: AtomicU64 = AtomicU64::new(0);
/// How the window sits around the pill, as `canvas` last left it.
static FRAME: Mutex<Frame> = Mutex::new(Frame {
    shift: 0,
    room: 0,
    pill_w: 0,
    card_w: 0,
    open: false,
});
/// A drop's glide is moving the window: `canvas` leaves it alone.
static GLIDING: AtomicBool = AtomicBool::new(false);
/// The card is open (`canvas` is told): its WebView is not trimmed then.
static CARD_OPEN: AtomicBool = AtomicBool::new(false);
/// The part of the window that shows and takes the mouse (`canvas`):
/// left, top, right, bottom, physical px from the window's top left.
static REGION: Mutex<Option<[i32; 4]>> = Mutex::new(None);

/// The window around the pill (physical px): a canvas with room for the
/// card above and below the pill, which sits at its center, so the card
/// opens and closes inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    /// The card's center minus the pill's: non-zero where a card is shifted
    /// to stay on the screen next to an edge.
    shift: i32,
    /// From the window's top to the pill's `Place`: the room for an upward card.
    room: i32,
    /// The pill's width; 0 before the first `canvas`.
    pill_w: i32,
    /// The open card's frame's width, what `shift` keeps on the screen; 0
    /// before the first `canvas`.
    card_w: i32,
    /// The card is open.
    open: bool,
}

impl Frame {
    fn now() -> Frame {
        *FRAME.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The pill's width, or the collapsed window's minus its frame.
    fn pill(&self, win_w: i32, scale: f64) -> i32 {
        if self.pill_w > 0 {
            self.pill_w
        } else {
            win_w - (2.0 * FRAME_SIDE * scale).round() as i32
        }
    }

    /// Where the pill is, as its frame's top center (`Place`), from a window
    /// at `(x, y)` that is `w` wide.
    fn place(&self, (x, y): (i32, i32), w: i32) -> (i32, i32) {
        (x + w / 2, y + self.room)
    }

    /// The inverse: where a window `w` wide goes for the pill at `place`.
    fn window(&self, (cx, y): (i32, i32), w: i32) -> (i32, i32) {
        (cx - w / 2, y - self.room)
    }
}

/// Moves the window, marking the move as Pulse's own.
fn move_to(window: &WebviewWindow, x: i32, y: i32) -> tauri::Result<()> {
    OWN_MOVE_UNTIL.store(state::now_ms() + 300, Ordering::Relaxed);
    window.set_position(PhysicalPosition::new(x, y))
}

/// Resizes and moves the window in one step, as Pulse's own move: in two, a
/// card folding upward shows a frame of the pill at the window's old top.
#[cfg(windows)]
fn resize_to(window: &WebviewWindow, x: i32, y: i32, size: PhysicalSize<u32>) -> tauri::Result<()> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowPos(
            hwnd: *mut std::ffi::c_void,
            after: *mut std::ffi::c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    let hwnd = window.hwnd()?;
    OWN_MOVE_UNTIL.store(state::now_ms() + 300, Ordering::Relaxed);
    // SAFETY: a live window of this app; the outer size is the window's own
    // (no decorations).
    let (w, h) = (size.width as i32, size.height as i32);
    if unsafe {
        SetWindowPos(
            hwnd.0,
            std::ptr::null_mut(),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    } == 0
    {
        // Failed: the two-step way still gets there.
        window.set_size(size)?;
        move_to(window, x, y)?;
    }
    Ok(())
}
#[cfg(not(windows))]
fn resize_to(window: &WebviewWindow, x: i32, y: i32, size: PhysicalSize<u32>) -> tauri::Result<()> {
    window.set_size(size)?;
    move_to(window, x, y)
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

/// The snap point nearest to a dropped pill (`cx`, `y`: its `Place`), if
/// within `SNAP_RADIUS`. `pill_w` is the pill's width.
fn snap(cx: i32, y: i32, area: Area, pill_w: i32, scale: f64) -> Option<(i32, i32)> {
    nearest(cx, y, area, pill_w, scale)
        .filter(|(_, d)| *d <= SNAP_RADIUS * scale)
        .map(|(p, _)| p)
}

/// The nearest snap point and its distance: the pill's top center 48 px in
/// from the top or bottom edge, at the left, center or right (as the
/// window's top center, like `cx`, `y`).
fn nearest(cx: i32, y: i32, area: Area, pill_w: i32, scale: f64) -> Option<((i32, i32), f64)> {
    let px = |v: f64| (v * scale).round() as i32;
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

/// A dropped pill moved so that it is whole on the screen, `EDGE` inside
/// the work area (`TOP_EDGE` at the top). `cx`, `y`: its `Place`.
fn inside(cx: i32, y: i32, area: Area, pill_w: i32, scale: f64) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    let top = px(FRAME_TOP);
    let lo = area.y + px(TOP_EDGE);
    // The whole window, hide button included, stays above the bottom edge.
    let hi = area.y + area.h - px(PILL_HEIGHT + FRAME_BOTTOM);
    (
        within(cx, pill_w, area, scale),
        (y + top).clamp(lo, hi.max(lo)) - top,
    )
}

/// The pill (`cx`, `y`: its `Place`) is whole inside the area.
fn whole_on(area: Area, cx: i32, y: i32, pill_w: i32, scale: f64) -> bool {
    let px = |v: f64| (v * scale).round() as i32;
    let (left, top) = (cx - pill_w / 2, y + px(FRAME_TOP));
    left >= area.x
        && left + pill_w <= area.x + area.w
        && top >= area.y
        && top + px(PILL_HEIGHT) <= area.y + area.h
}

/// The pill is not whole on any screen: lost, for the shortcut to bring back.
/// The whole monitor counts, taskbar included: a pill parked over it is not lost.
pub fn lost(window: &WebviewWindow) -> bool {
    let (Ok(pos), Ok(size), Ok(scale), Ok(monitors)) = (
        window.outer_position(),
        window.outer_size(),
        window.scale_factor(),
        window.available_monitors(),
    ) else {
        return false;
    };
    let frame = Frame::now();
    let (cx, y) = frame.place((pos.x, pos.y), size.width as i32);
    let pill_w = frame.pill(size.width as i32, scale);
    !monitors.iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        let area = Area {
            x: p.x,
            y: p.y,
            w: s.width as i32,
            h: s.height as i32,
        };
        whole_on(area, cx, y, pill_w, scale)
    })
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
/// centered on it, slid just as far as it takes to stay `EDGE` inside the
/// screen (so it follows the pill smoothly, never jumps), but never past
/// the pill's side. Returns the window's x and the pill's center.
fn frame_x(pill_cx: i32, pill_w: i32, win_w: i32, area: Area, scale: f64) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    let pill_cx = within(pill_cx, pill_w, area, scale);
    let (side, edge) = (px(FRAME_SIDE), px(EDGE));
    // The card on the screen...
    let screen_lo = area.x + edge - side;
    let screen_hi = area.x + area.w - edge - win_w + side;
    // ...and still over the whole pill.
    let pill_lo = pill_cx + (pill_w - pill_w / 2) + side - win_w;
    let pill_hi = pill_cx - pill_w / 2 - side;
    let x = (pill_cx - win_w / 2)
        .clamp(screen_lo, screen_hi.max(screen_lo))
        .clamp(pill_lo, pill_hi.max(pill_lo));
    (x, pill_cx)
}

/// How far a card `card_w` wide (with its frame) is shifted from the pill
/// to stay on the screen, by `frame_x`, and the pill's center.
fn card_shift(pill_cx: i32, pill_w: i32, card_w: i32, area: Area, scale: f64) -> (i32, i32) {
    let (x, pill_cx) = frame_x(pill_cx, pill_w, card_w, area, scale);
    (x + card_w / 2 - pill_cx, pill_cx)
}

/// Where a pill dropped at `cx` goes so that its open card, `shift` off it
/// and `card_w` wide with its frame, is whole on the screen: the card and
/// the pill come back as one piece, as at the top and bottom.
fn card_inside(cx: i32, shift: i32, card_w: i32, area: Area, scale: f64) -> i32 {
    let px = |v: f64| (v * scale).round() as i32;
    let half = (card_w - 2 * px(FRAME_SIDE)) / 2;
    let lo = area.x + px(EDGE) + half - shift;
    let hi = area.x + area.w - px(EDGE) - half - shift;
    cx.clamp(lo, hi.max(lo))
}

/// The pill's place and the screen it is on: the one under the pill, not
/// the one the canvas covers most, which may be a neighbor.
fn pill_monitor(window: &WebviewWindow) -> Option<((i32, i32), tauri::Monitor)> {
    let (pos, size) = (window.outer_position().ok()?, window.outer_size().ok()?);
    let (cx, y) = Frame::now().place((pos.x, pos.y), size.width as i32);
    let pill_top = f64::from(y) + FRAME_TOP * window.scale_factor().ok()?;
    let m = window
        .monitor_from_point(f64::from(cx), pill_top)
        .ok()
        .flatten()
        .or(window.current_monitor().ok()?)?;
    Some(((cx, y), m))
}

/// The work area and scale of the pill's screen.
fn work_area(window: &WebviewWindow) -> Option<(Area, f64)> {
    let (_, m) = pill_monitor(window)?;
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
    let Some(((_, y), m)) = pill_monitor(&window) else {
        return false;
    };
    let (p, s) = (m.work_area().position, m.work_area().size);
    lower_half(y, p.y, s.height as i32)
}

/// `y` is in the lower half of a work area starting at `top`, `h` high.
fn lower_half(y: i32, top: i32, h: i32) -> bool {
    y > top + h / 2 && y < top + h
}

/// Open sessions, the one that most needs the user first.
#[tauri::command]
pub fn sessions() -> Vec<Shown> {
    state::sessions_dir()
        .map(|d| {
            state::active_sessions(&d, state::now_ms(), settings::current().inactive_after_ms())
        })
        .unwrap_or_default()
}

/// Sets the sessions' order from Details, most important first. The bar
/// sees the change like a session's and sends the new list.
#[tauri::command]
pub fn set_order(ids: Vec<String>) -> Result<(), String> {
    let dir = state::sessions_dir().ok_or("No home folder")?;
    state::set_order(&dir, ids).map_err(|e| e.to_string())
}

/// Whether this bar started in low-end mode: Settings offers a restart when
/// the setting differs.
pub static LOW_END_RUNNING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn low_end_running() -> bool {
    LOW_END_RUNNING.load(Ordering::Relaxed)
}

/// Opens a new bar, then this one leaves as on Quit; the new one waits for
/// its lock and starts with the current settings.
#[tauri::command]
pub fn restart(app: AppHandle) -> Result<(), String> {
    launch::relaunch().map_err(|e| e.to_string())?;
    std::thread::spawn(move || close(&app));
    Ok(())
}

/// The button under an empty pill: closes now, as the countdown would.
/// The next session opens the bar again.
#[tauri::command]
pub fn quit(app: AppHandle) {
    std::thread::spawn(move || close(&app));
}

/// Plays the exit animation, then exits.
fn close(app: &AppHandle) {
    let _ = app.emit("closing", ());
    std::thread::sleep(LEAVE_ANIMATION);
    app.exit(0);
}

/// Hides a session until it shows newer activity.
#[tauri::command]
pub fn dismiss_session(agent: String, session_id: String) -> Result<(), String> {
    let dir = state::sessions_dir().ok_or("No home folder")?;
    state::dismiss(&dir, &agent, &session_id).map_err(|e| e.to_string())
}

/// The settings now.
#[tauri::command]
pub fn get_settings() -> Settings {
    settings::current()
}

/// Saves changed settings and sends them to the bar and Details. A new
/// shortcut is registered first: one already taken is refused, unsaved.
#[tauri::command]
pub fn set_settings(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    let settings = settings.checked();
    let old_theme = settings::current().theme;
    let old = settings::current().shortcut;
    let new_shortcut = settings.shortcut != old;
    if new_shortcut {
        visibility::set_shortcut(&app, &settings.shortcut)?;
    }
    let saved = match settings::save(settings) {
        Ok(saved) => saved,
        Err(e) => {
            // Not saved: the old shortcut comes back, as the file still says.
            if new_shortcut {
                let _ = visibility::set_shortcut(&app, &old);
            }
            return Err(e.to_string());
        }
    };
    let _ = app.emit("settings", &saved);
    if saved.theme != old_theme {
        apply_theme(&app);
    }
    Ok(saved)
}

/// The native side of the windows (title bar, scrollbars): dark, light, or the
/// system's.
pub fn window_theme() -> Option<tauri::Theme> {
    match settings::current().theme {
        ThemeMode::Dark => Some(tauri::Theme::Dark),
        ThemeMode::Light => Some(tauri::Theme::Light),
        ThemeMode::System => None,
    }
}

/// The colors on screen now: dark, light, or with System the system's mode.
fn theme_now(app: &AppHandle) -> Theme {
    // The bar, or the setup window when it runs alone.
    let system = ["main", "setup"]
        .into_iter()
        .find_map(|l| app.get_webview_window(l))
        .and_then(|w| w.theme().ok());
    theme_for(system)
}

/// `system`: the system's mode, if known.
fn theme_for(system: Option<tauri::Theme>) -> Theme {
    let dark = match settings::current().theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => system != Some(tauri::Theme::Light),
    };
    theme::load(dark)
}

/// For a window that opens later.
#[tauri::command]
pub fn get_theme(app: AppHandle) -> Theme {
    theme_now(&app)
}

/// Brings every window in line with the theme setting and sends them the colors.
fn apply_theme(app: &AppHandle) {
    let native = window_theme();
    for window in app.webview_windows().values() {
        let _ = window.set_theme(native);
    }
    let _ = app.emit("theme", theme_now(app));
}

/// The snap points' placeholder, made when the pill is pressed (`on`) so it
/// is ready when a drag comes near one, and closed after a click. Only a
/// nicety: without it the pill still snaps. Async: building a window in a
/// synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn snap_ghost(app: AppHandle, on: bool) {
    if !CAN_SNAP {
        return;
    }
    if on {
        let _ = ghost::create(&app);
    } else {
        ghost::close(&app);
    }
}

/// Forgets where the pill was dragged: back to the top center of the main
/// screen.
#[tauri::command]
pub fn reset_position(app: AppHandle) -> Result<(), String> {
    let dir = state::pulse_dir().ok_or("no home directory")?;
    match std::fs::remove_file(dir.join(PLACE_FILE)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    let window = app.get_webview_window("main").ok_or("no bar")?;
    place(&window, &dir).map_err(|e| e.to_string())
}

/// Sizes the window as the bar's canvas and cuts it to `region`, the part
/// that shows and takes the mouse: the pill, or the open card (logical px
/// from the window's top left). The canvas has room for the card above and
/// below the pill and only grows, so the card opens, closes and turns over
/// inside it: WebView2 repaints a resized window late (a frame of the pill
/// elsewhere, or of nothing), most of all while the pill is still.
/// `width`: the canvas's; `above`, `below`: the room it needs over and
/// under the pill's place; `pill`: the pill's width; `card`: the card's
/// frame's; `open`: the card shows. Returns `shift` (the card's center minus
/// the pill's) and the room above, logical px, for the page to lay out by.
// The page's call, named field by field.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn canvas(
    window: WebviewWindow,
    width: f64,
    above: f64,
    below: f64,
    pill: f64,
    card: f64,
    open: bool,
    region: [f64; 4],
) -> Result<(f64, f64), String> {
    CARD_OPEN.store(open, Ordering::Relaxed);
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let (pos, size) = (
        window.outer_position().map_err(|e| e.to_string())?,
        window.outer_size().map_err(|e| e.to_string())?,
    );
    // Before the lock: it reads the frame too.
    let area = work_area(&window);
    let px = |v: f64| (v * scale).ceil() as i32;
    let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let before = *frame;
    let old = (size.width as i32, size.height as i32);
    let (pill_cx, pill_y) = frame.place((pos.x, pos.y), old.0);
    // shortcut: grows when a wider pill or taller card needs it, which shows
    // the late repaint once; the page asks for enough room that it rarely does.
    let room = frame.room.max(px(above));
    let win_w = old.0.max(px(width));
    let win_h = room + (old.1 - frame.room).max(px(below));
    let (pill_w, card_w) = ((pill * scale).round() as i32, px(card));
    // While the card shows, held or gliding, the pill and its card stay as
    // they are: an open card never jumps, and a drag or a drop's glide moves
    // the window alone. Otherwise on every call, so a pill that grew by an
    // edge comes back inside, and the card's shift changes where it is hidden.
    let hold = open || GLIDING.load(Ordering::Relaxed) || (CAN_SNAP && mouse_held());
    let (shift, pill_cx) = match area {
        Some((area, s)) if !hold => card_shift(pill_cx, pill_w, card_w, area, s),
        _ => (frame.shift, pill_cx),
    };
    *frame = Frame {
        shift,
        room,
        pill_w,
        card_w,
        open,
    };
    let after = *frame;
    let (x, y) = frame.window((pill_cx, pill_y), win_w);
    drop(frame);
    let new = PhysicalSize::new(win_w as u32, win_h as u32);
    if new != size || (x, y) != (pos.x, pos.y) {
        resize_to(&window, x, y, new).map_err(|e| e.to_string())?;
    }
    // `region` is laid out for the old canvas: until the page lays out for
    // this one and calls again, the whole canvas shows.
    let cut = if new == size && (after.shift, after.room) == (before.shift, before.room) {
        region.map(|v| (v * scale).round() as i32)
    } else {
        [0, 0, win_w, win_h]
    };
    set_region(&window, cut);
    Ok((f64::from(after.shift) / scale, f64::from(room) / scale))
}

/// The real cursor is on the part of the window that shows: the page's
/// `:hover` waits for the mouse to move after the window moved under it.
#[tauri::command]
pub fn pointer_on(window: WebviewWindow) -> bool {
    on_region(&window).unwrap_or(false)
}

/// Whether the cursor is on the region; `None` while either is unknown.
fn on_region(window: &WebviewWindow) -> Option<bool> {
    let (c, pos) = (
        window.cursor_position().ok()?,
        window.outer_position().ok()?,
    );
    let region = (*REGION.lock().unwrap_or_else(|e| e.into_inner()))?;
    Some(inside_region(
        region,
        c.x as i32 - pos.x,
        c.y as i32 - pos.y,
    ))
}

fn inside_region([l, t, r, b]: [i32; 4], x: i32, y: i32) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}

/// Cuts the window to `region`: elsewhere it neither shows nor takes the
/// mouse, which goes to whatever is under it.
fn set_region(window: &WebviewWindow, region: [i32; 4]) {
    let mut kept = REGION.lock().unwrap_or_else(|e| e.into_inner());
    if *kept == Some(region) {
        return;
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> *mut c_void;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetWindowRgn(hwnd: *mut c_void, rgn: *mut c_void, redraw: i32) -> i32;
        }
        let [l, t, r, b] = region;
        let Ok(hwnd) = window.hwnd() else { return };
        // SAFETY: a live window of this app; on success the system owns
        // the region, on failure it is a small leak and the window stays whole.
        if unsafe { SetWindowRgn(hwnd.0, CreateRectRgn(l, t, r, b), 1) } == 0 {
            return; // kept as it was: the next call tries again
        }
    }
    #[cfg(not(windows))]
    let _ = window;
    *kept = Some(region);
}

/// Without window regions (macOS, Linux), the canvas lets the mouse through
/// while the cursor is off the region, checked 30 times a second.
// shortcut: untested on macOS (CI only); verify with #48.
#[cfg(not(windows))]
fn pass_clicks_off_region(window: &WebviewWindow) {
    let w = window.clone();
    std::thread::spawn(move || {
        let mut ignoring = None;
        loop {
            std::thread::sleep(Duration::from_millis(33));
            // Unknown cursor or region (e.g. Wayland): it keeps taking clicks.
            let ignore = on_region(&w) == Some(false);
            if ignoring != Some(ignore) && w.set_ignore_cursor_events(ignore).is_ok() {
                ignoring = Some(ignore);
            }
        }
    });
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    // No Dock icon on macOS.
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    let window = app.get_webview_window("main").ok_or("no main window")?;
    let pulse_dir = state::pulse_dir().ok_or("no home directory")?;
    place(&window, &pulse_dir)?;
    memory::start(&window);
    remember_place(&window, pulse_dir.join(PLACE_FILE));
    keep_where_dropped(&window);
    #[cfg(not(windows))]
    pass_clicks_off_region(&window);
    // Visibility first: it reads the fullscreen state before a waiting
    // session can ask to show the pill.
    visibility::start(app.handle());
    apply_theme(app.handle());
    // The system switching light and dark: with System, the colors follow.
    let handle = app.handle().clone();
    window.on_window_event(move |event| {
        // The event's own theme: the window's may not have caught up yet.
        if let WindowEvent::ThemeChanged(system) = event
            && settings::current().theme == ThemeMode::System
        {
            let _ = handle.emit("theme", theme_for(Some(*system)));
        }
    });
    state::prune(&pulse_dir.join("sessions"), state::now_ms());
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
    // Moving to a screen with another DPI resizes the window: place it again after.
    for _ in 0..2 {
        let (x, wy) = Frame::now().window((cx, y), window.outer_size()?.width as i32);
        move_to(window, x, wy)?;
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
            // Windows tells the release (`mouse_held`), so a short quiet is
            // enough; keyboard moves hold no button and still gather up.
            let quiet = if CAN_SNAP {
                Duration::from_millis(120)
            } else {
                SAVE_AFTER
            };
            loop {
                match rx.recv_timeout(quiet) {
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
            // A snap point near, or else whole on the screen: it glides there,
            // a magnet's click onto a point, a bounce back onto the screen.
            if let (Some((area, scale)), Ok(size)) = (work_area(&win), win.outer_size()) {
                let frame = Frame::now();
                let win_w = size.width as i32;
                let pill_w = frame.pill(win_w, scale);
                let snapped = snap(place.cx, place.y, area, pill_w, scale);
                let (cx, y) =
                    snapped.unwrap_or_else(|| inside(place.cx, place.y, area, pill_w, scale));
                // Landing in the other half: an open card folds now, and opens
                // the other way once the pill is in place (`dropped`).
                let _ = win.emit_to("main", "landing", lower_half(y, area.y, area.h));
                // An open card comes back whole with the pill, as one piece.
                let cx = if frame.open {
                    card_inside(cx, frame.shift, frame.card_w, area, scale)
                } else {
                    cx
                };
                let (x, wy) = frame.window((cx, y), win_w);
                let (ms, overshoot) = if snapped.is_some() {
                    (240, 1.2)
                } else {
                    (380, 1.7)
                };
                GLIDING.store(true, Ordering::Relaxed);
                let landed = match win.outer_position() {
                    Ok(p) if (p.x, p.y) == (x, wy) => true,
                    Ok(p) => glide(&win, (p.x, p.y), (x, wy), ms, overshoot),
                    Err(_) => false,
                };
                GLIDING.store(false, Ordering::Relaxed);
                if landed {
                    place.cx = cx;
                    place.y = y;
                }
            }
            // After landing, so the pill drops into its lit placeholder.
            ghost::close(win.app_handle());
            // After the move: the page fits again (an open card by an edge).
            let _ = win.emit_to("main", "dropped", ());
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
            if CAN_SNAP && mouse_held() {
                LAST_HELD_MOVE.store(state::now_ms(), Ordering::Relaxed);
            } else if pulled_back() {
                return;
            }
            let (Ok(size), Ok(scale)) = (w.outer_size(), w.scale_factor()) else {
                return;
            };
            // The pill's place, also when dragged by the open card.
            let frame = Frame::now();
            let (cx, y) = frame.place((pos.x, pos.y), size.width as i32);
            if CAN_SNAP {
                show_ghost(&w, cx, y, frame.pill(size.width as i32, scale));
            }
            let monitor = pill_monitor(&w).map(|(_, m)| m);
            let _ = tx.send(Place {
                monitor: monitor.and_then(|m| m.name().cloned()),
                cx,
                y,
            });
        }
    });
}

/// While dragging: the nearest snap point's placeholder, if close enough;
/// lit when a drop would snap to it.
fn show_ghost(window: &WebviewWindow, cx: i32, y: i32, pill_w: i32) {
    let app = window.app_handle();
    let Some((area, scale)) = work_area(window) else {
        return ghost::hide(app);
    };
    match nearest(cx, y, area, pill_w, scale) {
        Some(((sx, sy), d)) if d <= GHOST_RADIUS * scale => {
            let px = |v: f64| (v * scale).round() as i32;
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

/// A move with no button held right after a mouse drag, not Pulse's own:
/// Windows itself, which on release pulls a window back below the top edge.
/// The drop glides it in from where the user left it instead. Touch, pen
/// and keyboard moves hold no button and still count after that second.
fn pulled_back() -> bool {
    let now = state::now_ms();
    CAN_SNAP
        && now >= OWN_MOVE_UNTIL.load(Ordering::Relaxed)
        && !mouse_held()
        && now < LAST_HELD_MOVE.load(Ordering::Relaxed) + 1000
}

/// Stops Windows' pull back (`pulled_back`) before it happens, so the window
/// never jumps: the drop's glide brings it in, bouncing.
#[cfg(windows)]
fn keep_where_dropped(window: &WebviewWindow) {
    use std::ffi::c_void;
    #[repr(C)]
    struct WindowPos {
        hwnd: *mut c_void,
        after: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    }
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(hwnd: *mut c_void, proc: Proc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize;
    }
    type Proc = unsafe extern "system" fn(*mut c_void, u32, usize, isize, usize, usize) -> isize;
    const WM_WINDOWPOSCHANGING: u32 = 0x0046;
    const SWP_NOMOVE: u32 = 0x0002;
    unsafe extern "system" fn proc(
        hwnd: *mut c_void,
        msg: u32,
        w: usize,
        l: isize,
        _: usize,
        _: usize,
    ) -> isize {
        if msg == WM_WINDOWPOSCHANGING && l != 0 && pulled_back() {
            // SAFETY: for this message `l` points to the WINDOWPOS being applied.
            unsafe { (*(l as *mut WindowPos)).flags |= SWP_NOMOVE };
        }
        // SAFETY: passes the message on to the window's own procedure.
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }
    if let Ok(hwnd) = window.hwnd() {
        // SAFETY: a live window of this thread's app; without it Windows still
        // pulls the window back and the drop glides from there.
        unsafe { SetWindowSubclass(hwnd.0, proc, 0x5055, 0) };
    }
}
#[cfg(not(windows))]
fn keep_where_dropped(_: &WebviewWindow) {}

/// Moves the window from `from` to `to` over `ms`, easing out past it by
/// `overshoot` and settling back. Stops if the pill is grabbed again; one
/// jump when the system's animations are off. Whether it got to `to`.
fn glide(
    window: &WebviewWindow,
    from: (i32, i32),
    to: (i32, i32),
    ms: u64,
    overshoot: f64,
) -> bool {
    const STEP: Duration = Duration::from_millis(16);
    if animations_on() {
        let start = std::time::Instant::now();
        loop {
            let t = start.elapsed().as_millis() as f64 / ms as f64;
            if t >= 1.0 {
                break;
            }
            if mouse_held() {
                return false;
            }
            let e = ease_out_back(t, overshoot);
            let at = |a: i32, b: i32| a + (f64::from(b - a) * e).round() as i32;
            if move_to(window, at(from.0, to.0), at(from.1, to.1)).is_err() {
                break;
            }
            std::thread::sleep(STEP);
        }
    }
    move_to(window, to.0, to.1).is_ok()
}

/// 0 at `t` 0 and 1 at 1, past 1 on the way (more with a bigger `s`).
fn ease_out_back(t: f64, s: f64) -> f64 {
    let u = t - 1.0;
    1.0 + u * u * ((s + 1.0) * u + s)
}

/// The system's animations are on (Windows: "Animation effects", what the
/// page sees as `prefers-reduced-motion`).
#[cfg(windows)]
fn animations_on() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, out: *mut i32, ini: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on = 1;
    // A failed query keeps them on.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on, 0) };
    on != 0
}
#[cfg(not(windows))]
fn animations_on() -> bool {
    true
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
fn countdown(
    any_active: bool,
    idle_since: Option<u64>,
    now_ms: u64,
    close_after_ms: u64,
) -> (Option<u64>, bool) {
    if any_active {
        return (None, false);
    }
    let since = idle_since.unwrap_or(now_ms);
    (Some(since), now_ms.saturating_sub(since) >= close_after_ms)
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
        let mut watcher = watcher; // lives as long as this thread
        let mut idle_since = None;
        let mut waiting = std::collections::HashSet::new();
        // What the page last got: a transcript line that changes nothing sends nothing.
        let mut sent = String::new();
        // The transcripts of working sessions: an interrupt shows only there.
        let mut transcripts = std::collections::HashSet::<PathBuf>::new();
        loop {
            let now = state::now_ms();
            let set = settings::current();
            let mut shown = state::active_sessions(&dir, now, set.inactive_after_ms());
            let working: Vec<&state::Shown> = shown
                .iter()
                .filter(|s| !s.inactive && s.session.status.working())
                .collect();
            let cut = working
                .iter()
                .filter(|s| crate::agents::claude::catch_interrupt(&dir, &s.session, now))
                .count();
            if cut > 0 {
                shown = state::active_sessions(&dir, now, set.inactive_after_ms());
            }
            let want: std::collections::HashSet<PathBuf> = shown
                .iter()
                .filter(|s| !s.inactive && s.session.status.working())
                .filter_map(|s| s.session.transcript_path.as_deref().map(PathBuf::from))
                .collect();
            for gone in transcripts.difference(&want) {
                let _ = watcher.unwatch(gone);
            }
            // Not watchable yet (no file): retried on the next pass, within 30 s.
            transcripts = want
                .into_iter()
                .filter(|p| {
                    transcripts.contains(p)
                        || watcher
                            .watch(p, notify::RecursiveMode::NonRecursive)
                            .is_ok()
                })
                .collect();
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
            (idle_since, close) = countdown(
                in_use || shown.iter().any(|s| !s.inactive),
                idle_since,
                now,
                set.close_after_ms(),
            );
            if close {
                self::close(&app);
                return;
            }
            let json = serde_json::to_string(&shown).unwrap_or_default();
            if json != sent {
                let _ = app.emit("sessions", &shown);
                sent = json;
            }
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
        const C: u64 = 10_000;
        assert_eq!(countdown(true, None, 100, C), (None, false));
        // The last session ends: the countdown starts.
        assert_eq!(countdown(false, None, 100, C), (Some(100), false));
        assert_eq!(
            countdown(false, Some(100), 100 + C - 1, C),
            (Some(100), false)
        );
        assert_eq!(countdown(false, Some(100), 100 + C, C), (Some(100), true));
        // A new session meanwhile cancels it; a shorter setting closes sooner.
        assert_eq!(countdown(true, Some(100), 5_000, C), (None, false));
        assert_eq!(countdown(false, Some(100), 5_100, 5_000), (Some(100), true));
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
        assert_eq!(initial_place(None, &screens, MAIN, 1.5), (1280, 48));
        assert_eq!(
            initial_place(Some(&left), &screens[1..], MAIN, 1.0),
            (1280, 32)
        );
        // Same name but the point is off it (resolution changed).
        let off = Place { y: 5000, ..left };
        assert_eq!(initial_place(Some(&off), &screens, MAIN, 1.0), (1280, 32));
    }

    #[test]
    fn the_pill_stays_whole_on_the_screen() {
        // A 300 px pill dropped half off the right edge.
        assert_eq!(inside(2560, 300, MAIN, 300, 1.0), (2560 - 8 - 150, 300));
        // Off the left, above the top and below the bottom.
        // Further from the top: 24 px.
        assert_eq!(inside(-40, -30, MAIN, 300, 1.0), (8 + 150, 24 - 16));
        assert_eq!(
            inside(1280, 1390, MAIN, 300, 1.0),
            (1280, 1400 - 32 - 34 - 16) // the hide button stays on screen too
        );
        // Already inside: unchanged. Left screen at 150 %.
        assert_eq!(inside(1280, 300, MAIN, 300, 1.0), (1280, 300));
        assert_eq!(inside(-1900, 300, LEFT, 450, 1.5), (-1920 + 12 + 225, 300));
    }

    #[test]
    fn an_open_card_slides_along_an_edge_without_jumping() {
        // Card window 444 wide, pill 300: centered, its card left is at
        // cx - 222 + 22 = cx - 200; on screen it must be >= 8.
        assert_eq!(frame_x(208, 300, 444, MAIN, 1.0).0, 208 - 222); // just fits
        // 1 px closer: slid by 1 px, not lined up with the pill.
        assert_eq!(frame_x(207, 300, 444, MAIN, 1.0).0, 207 - 222 + 1);
        // Same on the right: card right = cx + 200 <= 2552.
        assert_eq!(frame_x(2352, 300, 444, MAIN, 1.0).0, 2352 - 222);
        assert_eq!(frame_x(2353, 300, 444, MAIN, 1.0).0, 2353 - 222 - 1);
    }

    #[test]
    fn an_open_card_lines_up_with_the_pill_by_an_edge() {
        // Pill 300 wide at 200 from the left; the card window 444 wide:
        // the card keeps EDGE from the screen's side.
        let (x, cx) = frame_x(200, 300, 444, MAIN, 1.0);
        assert_eq!((x + 22, cx), (8, 200));
        // The pill as far left as it goes: card left = pill left.
        assert_eq!(frame_x(0, 300, 444, MAIN, 1.0).0, 8 - 22);
        // By the right edge: card right = screen right - EDGE, and with the
        // pill as far right as it goes, card right = pill right.
        let (x, _) = frame_x(2400, 300, 444, MAIN, 1.0);
        assert_eq!(x + 444 - 22, 2560 - 8);
        let (x, cx) = frame_x(2560, 300, 444, MAIN, 1.0);
        assert_eq!(x + 444 - 22, cx + 150);
        // In the middle: centered on the pill.
        assert_eq!(frame_x(1280, 300, 444, MAIN, 1.0), (1280 - 222, 1280));
        // The collapsed window is just the pill's frame: centered.
        assert_eq!(frame_x(200, 300, 344, MAIN, 1.0), (200 - 172, 200));
        // A pill that grew past the edge comes back inside.
        assert_eq!(frame_x(2540, 300, 344, MAIN, 1.0).1, 2560 - 8 - 150);
    }

    #[test]
    fn the_pill_sits_in_the_canvas_at_a_fixed_offset() {
        // A canvas 640 wide with 400 px of room above the pill's place.
        let frame = Frame {
            shift: 0,
            room: 400,
            pill_w: 300,
            card_w: 444,
            open: false,
        };
        assert_eq!(frame.place((1000, 200), 640), (1320, 600));
        // By the right edge only the card is shifted: the pill stays at the
        // canvas's center, so a new shift never moves the window.
        let shifted = Frame {
            shift: -50,
            ..frame
        };
        assert_eq!(shifted.place((1000, 200), 640), (1320, 600));
        // The inverse puts the window back where it was.
        assert_eq!(shifted.window((1320, 600), 640), (1000, 200));
        // Before the first canvas: the pill is the window minus its frame.
        assert_eq!(
            Frame {
                shift: 0,
                room: 0,
                pill_w: 0,
                card_w: 0,
                open: false
            }
            .pill(344, 1.0),
            300
        );
    }

    #[test]
    fn a_card_by_an_edge_is_shifted_by_its_own_width_not_the_canvas() {
        // Pill 300 wide at 2400 on a 2560 screen; the card's frame 444 wide.
        let (shift, cx) = card_shift(2400, 300, 444, MAIN, 1.0);
        assert_eq!((shift, cx), (-48, 2400));
        // The card (inside its 22 px frame) is on the screen and over the
        // whole pill, whatever the canvas around it.
        let card_left = cx + shift - 222 + 22;
        assert_eq!(card_left + 400, 2560 - 8);
        assert!(card_left <= 2400 - 150 && 2400 + 150 <= card_left + 400);
    }

    #[test]
    fn an_open_card_dropped_off_a_side_comes_back_whole_with_the_pill() {
        // Card frame 444 wide (card 400), centered on the pill.
        // Off the right: the card's right edge ends 8 px inside.
        assert_eq!(card_inside(2600, 0, 444, MAIN, 1.0), 2560 - 8 - 200);
        // Off the left, the card shifted 48 px right of the pill.
        assert_eq!(card_inside(-100, 48, 444, MAIN, 1.0), 8 + 200 - 48);
        // Whole on the screen already: it stays where it was dropped.
        assert_eq!(card_inside(1280, 0, 444, MAIN, 1.0), 1280);
    }

    #[test]
    fn the_region_is_what_takes_the_mouse() {
        let r = [100, 400, 444, 482];
        assert!(inside_region(r, 100, 400));
        assert!(inside_region(r, 443, 481));
        assert!(!inside_region(r, 444, 450)); // right edge excluded
        assert!(!inside_region(r, 200, 399)); // above: the canvas's empty room
    }

    #[test]
    fn a_pill_off_every_screen_is_lost() {
        // Pill top at y + 16, 32 high; 300 wide around cx.
        assert!(whole_on(MAIN, 1280, 100, 300, 1.0));
        assert!(whole_on(MAIN, 150, -16, 300, 1.0)); // touching the corner
        assert!(!whole_on(MAIN, 149, 100, 300, 1.0)); // 1 px off the left
        assert!(!whole_on(MAIN, 2411, 100, 300, 1.0)); // off the right
        assert!(!whole_on(MAIN, 1280, -17, 300, 1.0)); // off the top
        assert!(!whole_on(MAIN, 1280, 1400 - 48 + 1, 300, 1.0)); // off the bottom
        // Whole on the left screen, not on the main one.
        assert!(whole_on(LEFT, -960, 100, 300, 1.0));
        assert!(!whole_on(MAIN, -960, 100, 300, 1.0));
    }

    #[test]
    fn the_glide_ends_on_its_target_after_a_small_overshoot() {
        assert!(ease_out_back(0.0, 1.7).abs() < 1e-9);
        assert_eq!(ease_out_back(1.0, 1.7), 1.0);
        let peak = (1..100)
            .map(|i| ease_out_back(f64::from(i) / 100.0, 1.7))
            .fold(0.0, f64::max);
        assert!(peak > 1.0 && peak < 1.15, "{peak}");
        // A gentler overshoot passes it by less.
        assert!(ease_out_back(0.7, 1.2) < ease_out_back(0.7, 1.7));
        // None at 0: easeOutCubic.
        for i in 0..=100 {
            let t = f64::from(i) / 100.0;
            assert!((ease_out_back(t, 0.0) - (1.0 - (1.0 - t).powi(3))).abs() < 1e-9);
        }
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
        // A 300 px pill. Top right point: pill right edge 48
        // px in, so its top center is at 2560 - 48 - 150, window top at 32.
        let top_right = (2560 - 48 - 150, 32);
        assert_eq!(snap(2362, 32, MAIN, 300, 1.0), Some(top_right));
        // Within 32 px snaps; 33 px away stays put.
        assert_eq!(snap(2362 - 32, 32, MAIN, 300, 1.0), Some(top_right));
        assert_eq!(snap(2362 - 33, 32, MAIN, 300, 1.0), None);
        assert_eq!(snap(2362 - 20, 32 + 20, MAIN, 300, 1.0), Some(top_right));
        // Bottom center: pill bottom 48 px above the work area's bottom.
        assert_eq!(
            snap(1270, 1300, MAIN, 300, 1.0),
            Some((1280, 1400 - 48 - 32 - 16))
        );
        // The middle of the screen has no point.
        assert_eq!(snap(1280, 700, MAIN, 300, 1.0), None);
        // A screen left of the primary one, at 150 %.
        let pill = 450;
        let left_top = (-1920 + 72 + pill / 2, 48);
        assert_eq!(snap(left_top.0 + 40, 48, LEFT, pill, 1.5), Some(left_top));
        assert_eq!(snap(left_top.0 + 49, 48, LEFT, pill, 1.5), None);
    }
}
