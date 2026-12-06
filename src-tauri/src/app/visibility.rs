//! Whether the pill is on screen: the user can hide it (button or
//! Ctrl+Alt+P), and on Windows it steps aside while a fullscreen app is in front.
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

fn shortcut(app: &AppHandle) {
    use tauri_plugin_global_shortcut::{
        Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
    };
    #[cfg(target_os = "macos")]
    let mods = Modifiers::SUPER | Modifiers::ALT;
    #[cfg(not(target_os = "macos"))]
    let mods = Modifiers::CONTROL | Modifiers::ALT;
    let toggle = Shortcut::new(Some(mods), Code::KeyP);
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |app, shortcut, event| {
            if *shortcut == toggle && event.state() == ShortcutState::Pressed {
                update(app, |s| s.user = toggled(s.user, s.fullscreen));
            }
        })
        .build();
    // Taken by another app: the bar works without it (configurable in #16).
    if app.plugin(plugin).is_ok() {
        let _ = app.global_shortcut().register(toggle);
    }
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
            loop {
                std::thread::sleep(Duration::from_secs(1));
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
