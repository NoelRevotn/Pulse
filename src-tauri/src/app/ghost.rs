//! The snap point's placeholder: the pill's outline at the nearest snap
//! point while the pill is dragged near it, lit when a drop would snap.
//! A window of its own, since the point is outside the pill's window.

use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Listener, Manager, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

const LABEL: &str = "ghost";

/// What is on screen (position, size, lit), so a drag only calls the window
/// APIs when something changes. `None`: hidden.
type Shown = ((i32, i32), (i32, i32), bool);
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// Builds it hidden; it never takes the mouse or the focus. Made when the
/// pill is pressed and closed after the drop (`close`): a WebView kept for
/// the whole session would hold a process of its own.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    // Lit or not before the page listened: told again once it does.
    let handle = app.clone();
    app.once("ghost-ready", move |_| {
        let shown = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, near)) = shown {
            let _ = handle.emit_to(LABEL, "ghost", near);
        }
    });
    let window =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html?view=ghost".into()))
            .title("Pulse snap point")
            .inner_size(300.0, 32.0)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .visible_on_all_workspaces(true)
            .visible(false)
            .build()?;
    window.set_ignore_cursor_events(true)
}

/// Shows it at `pos` (physical px), `size` big; `near`: a drop snaps here.
pub fn show(app: &AppHandle, pos: (i32, i32), size: (i32, i32), near: bool) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let before = *shown;
    if before == Some((pos, size, near)) {
        return;
    }
    *shown = Some((pos, size, near));
    if before.map(|(p, s, _)| (p, s)) != Some((pos, size)) {
        let _ = window.set_size(PhysicalSize::new(
            size.0.max(1) as u32,
            size.1.max(1) as u32,
        ));
        let _ = window.set_position(PhysicalPosition::new(pos.0, pos.1));
    }
    let _ = app.emit_to(LABEL, "ghost", near);
    if before.is_none() {
        let _ = window.show();
        behind_pill(app, &window);
    }
}

/// Gone with its WebView, once the pill has landed.
pub fn close(app: &AppHandle) {
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
}

pub fn hide(app: &AppHandle) {
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if shown.take().is_some()
        && let Some(window) = app.get_webview_window(LABEL)
    {
        let _ = window.hide();
    }
}

/// Both windows are always on top, and the one shown last is drawn over the
/// other: put the placeholder right under the pill.
#[cfg(windows)]
fn behind_pill(app: &AppHandle, ghost: &WebviewWindow) {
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
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    let Some(pill) = app.get_webview_window("main") else {
        return;
    };
    if let (Ok(g), Ok(p)) = (ghost.hwnd(), pill.hwnd()) {
        // Placed after the pill in the z-order: just below it.
        unsafe {
            SetWindowPos(
                g.0,
                p.0,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            );
        }
    }
}
/// shortcut: off Windows the placeholder is never shown (`CAN_SNAP`); order
/// it below the pill (NSWindow orderWindow) when snapping comes there.
#[cfg(not(windows))]
fn behind_pill(_: &AppHandle, _: &WebviewWindow) {}
