//! The snap point's placeholder: the pill's outline at the nearest snap
//! point while the pill is dragged near it, lit when a drop would snap.
//! A window of its own, since the point is outside the pill's window.

use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};

const LABEL: &str = "ghost";

/// Builds it hidden; it never takes the mouse or the focus.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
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
    let _ = window.set_size(PhysicalSize::new(
        size.0.max(1) as u32,
        size.1.max(1) as u32,
    ));
    let _ = window.set_position(PhysicalPosition::new(pos.0, pos.1));
    let _ = app.emit_to(LABEL, "ghost", near);
    let _ = window.show();
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}
