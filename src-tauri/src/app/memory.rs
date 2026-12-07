//! Keeps the bar's WebView small. WebView2 holds on to memory the pill no
//! longer uses; asked to (`MemoryUsageTargetLevel` Low) it gives it back.
//! Asked again every minute: once, the page grows back within minutes. The
//! shared browser and GPU processes shrink too, but only while every WebView
//! of the bar is Low: the snap placeholder exists only during a drag, and
//! Details (when open) keeps them as they are.
//! Measured on Windows: ~92 MB → 25–40 MB, with the same CPU and animations.

use tauri::WebviewWindow;

/// How often the pill's WebView is trimmed.
#[cfg(windows)]
const EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Trims the pill's WebView now and every `EVERY`, never while its card is
/// open: memory given back must not be fetched back while the user reads.
pub fn start(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        let window = window.clone();
        // Never stopped: it ends with the process; once the window is gone
        // `with_webview` fails and is ignored.
        std::thread::spawn(move || {
            loop {
                if !super::CARD_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = window.with_webview(trim);
                }
                std::thread::sleep(EVERY);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window; // WebKit has no such request.
}

/// Normal then Low: setting Low again when it already is would do nothing.
#[cfg(windows)]
fn trim(webview: tauri::webview::PlatformWebview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows_core::Interface;
    // SAFETY: COM calls on the WebView's own controller, which Tauri runs on
    // the main thread; a runtime without ICoreWebView2_19 is skipped.
    unsafe {
        if let Ok(core) = webview.controller().CoreWebView2()
            && let Ok(core) = core.cast::<ICoreWebView2_19>()
        {
            let _ = core.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            let _ = core.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
    }
}
