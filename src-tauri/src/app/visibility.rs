//! Whether the pill is on screen: the user can hide it (button or
//! Ctrl+Alt+P, which also brings back a pill lost off the screens), and on
//! Windows it steps aside while a fullscreen app is in front.
//! Hiding is not saved: a new bar starts visible.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager};

/// What the user asked for last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum User {
    /// Follow the screen: hidden only behind a fullscreen app.
    Auto,
    Hidden,
    /// Shown with the shortcut, even over a fullscreen app.
    Shown,
}

struct State {
    user: User,
    fullscreen: bool,
    /// What the window is showing (or animating towards).
    shown: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    user: User::Auto,
    fullscreen: false,
    shown: false,
});
/// Bumped on every change, so a hide still animating can tell it was overtaken.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn wanted(user: User, fullscreen: bool) -> bool {
    match user {
        User::Auto => !fullscreen,
        User::Hidden => false,
        User::Shown => true,
    }
}

/// The shortcut flips what is on screen now.
pub fn toggled(user: User, fullscreen: bool) -> User {
    if wanted(user, fullscreen) {
        User::Hidden
    } else {
        User::Shown
    }
}

/// A session newly waiting on the user undoes a manual hide (not a
/// fullscreen one: a game or a presentation comes first).
pub fn after_new_waiting(user: User) -> User {
    if user == User::Hidden {
        User::Auto
    } else {
        user
    }
}

/// Entering or leaving fullscreen ends a "show anyway": the next fullscreen
/// app hides the pill again.
pub fn after_fullscreen_change(user: User) -> User {
    if user == User::Shown {
        User::Auto
    } else {
        user
    }
}

/// Updates the state and brings the window in line with it.
fn update(app: &AppHandle, change: impl FnOnce(&mut State)) {
    // The generation is taken under the lock, so it follows the order of the
    // state changes even when two threads update at once.
    let (show, generation) = {
        let Ok(mut s) = STATE.lock() else { return };
        change(&mut s);
        let want = wanted(s.user, s.fullscreen);
        if want == s.shown {
            return;
        }
        s.shown = want;
        (want, GENERATION.fetch_add(1, Ordering::SeqCst) + 1)
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if show {
        let _ = window.show();
        let _ = app.emit("showing", ());
    } else {
        let _ = app.emit("hiding", ());
        std::thread::spawn(move || {
            std::thread::sleep(super::LEAVE_ANIMATION);
            // Shown again meanwhile: leave it.
            if GENERATION.load(Ordering::SeqCst) == generation {
                let _ = window.hide();
            }
        });
    }
}

/// First show, unless a fullscreen app is already in front; then the
/// fullscreen watch (Windows) and the shortcut.
pub fn start(app: &AppHandle) {
    update(app, |s| s.fullscreen = fullscreen::now());
    fullscreen::watch(app.clone());
    shortcut(app);
}

/// The hide button.
#[tauri::command]
pub fn hide(app: AppHandle) {
    update(&app, |s| s.user = User::Hidden);
}

pub fn on_new_waiting(app: &AppHandle) {
    update(app, |s| s.user = after_new_waiting(s.user));
}

/// The show/hide shortcut, from settings, and the fixed one that opens the
/// settings. Show/hide brings a pill lost off the screens back instead.
fn shortcut(app: &AppHandle) {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |app, pressed, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            if Some(*pressed) == settings_shortcut() {
                let app = app.clone();
                tauri::async_runtime::spawn(super::details::open_details(app, None, Some(true)));
                return;
            }
            let lost = app
                .get_webview_window("main")
                .is_some_and(|w| super::lost(&w));
            if lost && super::reset_position(app.clone()).is_ok() {
                update(app, |s| s.user = User::Shown);
            } else {
                update(app, |s| s.user = toggled(s.user, s.fullscreen));
            }
        })
        .build();
    if app.plugin(plugin).is_err() {
        return;
    }
    // Taken by another app: Pulse works without it.
    if let Some(open) = settings_shortcut() {
        let _ = app.global_shortcut().register(open);
    }
    // Taken by another app, or unreadable: the default; failing that, none.
    // The bar works without it.
    let current = crate::settings::current();
    if set_shortcut(app, &current.shortcut).is_err() {
        // The saved one is unusable now: the default, and settings say so.
        let default = crate::settings::default_shortcut();
        if set_shortcut(app, &default).is_ok() && default != current.shortcut {
            let _ = crate::settings::save(crate::settings::Settings {
                shortcut: default,
                ..current
            });
        }
    }
}

fn settings_shortcut() -> Option<tauri_plugin_global_shortcut::Shortcut> {
    crate::settings::SETTINGS_SHORTCUT.parse().ok()
}

/// The registered shortcut, if any.
static SHORTCUT: std::sync::Mutex<Option<tauri_plugin_global_shortcut::Shortcut>> =
    std::sync::Mutex::new(None);

/// Replaces the shortcut. On failure (unreadable, no modifier, or taken)
/// the old one stays.
pub fn set_shortcut(app: &AppHandle, text: &str) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Modifiers, Shortcut};
    let new: Shortcut = text
        .parse()
        .map_err(|_| format!("Not a shortcut: {text}"))?;
    // A plain key would be taken from every app.
    if new.mods.difference(Modifiers::SHIFT).is_empty() {
        return Err("Add Ctrl, Alt or Cmd".into());
    }
    if Some(new) == settings_shortcut() {
        return Err(format!("{text} opens the settings"));
    }
    let gs = app.global_shortcut();
    let mut current = SHORTCUT.lock().unwrap_or_else(|e| e.into_inner());
    if *current == Some(new) {
        return Ok(());
    }
    if let Some(old) = *current {
        let _ = gs.unregister(old);
    }
    if gs.register(new).is_err() {
        if let Some(old) = *current {
            let _ = gs.register(old);
        }
        return Err(format!("{text} is taken by another app"));
    }
    *current = Some(new);
    Ok(())
}

#[cfg(windows)]
mod fullscreen {
    use std::time::Duration;
    use tauri::AppHandle;

    /// Windows' own answer to "may I show a notification?": busy means a
    /// fullscreen app, a Direct3D game or presentation mode is in front.
    pub fn now() -> bool {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHQueryUserNotificationState(state: *mut i32) -> i32;
        }
        const QUNS_BUSY: i32 = 2;
        const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;
        const QUNS_PRESENTATION_MODE: i32 = 4;
        let mut state = 0;
        // SAFETY: writes one i32 into `state`; a failure leaves it 0 (not fullscreen).
        let ok = unsafe { SHQueryUserNotificationState(&mut state) } >= 0;
        ok && matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        )
    }

    pub fn watch(app: AppHandle) {
        std::thread::spawn(move || {
            let mut last = now();
            let mut front = super::foreground();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                // Another window came to the front: one that is always on top
                // too would sit over the pill until it was clicked.
                let now_front = super::foreground();
                if now_front != front {
                    front = now_front;
                    // Start, search, Alt+Tab and the like stay over the pill.
                    if !super::shell_surface(now_front) {
                        super::raise(&app);
                    }
                }
                let full = now();
                if full != last {
                    last = full;
                    super::update(&app, |s| {
                        s.fullscreen = full;
                        s.user = super::after_fullscreen_change(s.user);
                    });
                }
            }
        });
    }
}

/// The foreground window's handle, as a number.
#[cfg(windows)]
fn foreground() -> usize {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> *mut std::ffi::c_void;
    }
    // SAFETY: no arguments; returns a handle or null.
    unsafe { GetForegroundWindow() as usize }
}

/// Windows' own panels (Start, search, notifications, Alt+Tab, the
/// taskbar): they belong over everything, the pill included.
#[cfg(windows)]
fn shell_surface(hwnd: usize) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClassNameW(hwnd: *mut std::ffi::c_void, name: *mut u16, max: i32) -> i32;
    }
    let mut buf = [0u16; 64];
    // SAFETY: writes at most 64 UTF-16 units into `buf`; 0 on failure.
    let n = unsafe { GetClassNameW(hwnd as *mut _, buf.as_mut_ptr(), 64) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    matches!(
        class.as_str(),
        "Windows.UI.Core.CoreWindow"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            | "MultitaskingViewFrame"
            | "TopLevelWindowForOverflowXamlIsland"
            | "NotifyIconOverflowWindow"
    )
}

/// A shown pill back on top of the always-on-top windows, without taking
/// the focus. Not mid-drag: the OS is moving it.
#[cfg(windows)]
fn raise(app: &tauri::AppHandle) {
    use std::ffi::c_void;
    use tauri::Manager;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowPos(
            hwnd: *mut c_void,
            after: *mut c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    const HWND_TOPMOST: isize = -1;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_NOOWNERZORDER: u32 = 0x0200;
    let shown = STATE.lock().is_ok_and(|s| s.shown);
    if !shown || super::mouse_held() {
        return;
    }
    let Some(Ok(hwnd)) = app.get_webview_window("main").map(|w| w.hwnd()) else {
        return;
    };
    // SAFETY: a live window of this app; only its z-order changes.
    unsafe {
        SetWindowPos(
            hwnd.0,
            HWND_TOPMOST as *mut c_void,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    };
}

/// macOS: expected to keep the pill out of a fullscreen app's Space by
/// itself, since the window is not `fullScreenAuxiliary` (untested; CI only).
/// There the shortcut cannot show it over a fullscreen app.
#[cfg(not(windows))]
mod fullscreen {
    pub fn now() -> bool {
        false
    }
    pub fn watch(_app: tauri::AppHandle) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_by_the_user_or_behind_a_fullscreen_app() {
        assert!(wanted(User::Auto, false));
        assert!(!wanted(User::Auto, true));
        assert!(!wanted(User::Hidden, false));
        assert!(wanted(User::Shown, true), "the shortcut shows it anyway");
    }

    #[test]
    fn the_shortcut_flips_what_is_on_screen() {
        assert_eq!(toggled(User::Auto, false), User::Hidden);
        assert_eq!(toggled(User::Hidden, false), User::Shown);
        assert_eq!(toggled(User::Auto, true), User::Shown);
        assert_eq!(toggled(User::Shown, true), User::Hidden);
    }

    #[test]
    fn a_new_wait_undoes_only_a_manual_hide() {
        assert_eq!(after_new_waiting(User::Hidden), User::Auto);
        // Behind a fullscreen app it stays hidden.
        assert!(!wanted(after_new_waiting(User::Hidden), true));
        assert_eq!(after_new_waiting(User::Shown), User::Shown);
    }

    #[test]
    fn leaving_fullscreen_ends_a_show_anyway() {
        assert_eq!(after_fullscreen_change(User::Shown), User::Auto);
        assert_eq!(after_fullscreen_change(User::Hidden), User::Hidden);
    }
}
