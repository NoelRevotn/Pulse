//! One bar at a time, started by the hooks. Only `std`: hooks run this, and
//! they must stay fast.
//!
//! The bar holds an exclusive lock on `~/.pulse/bar.lock` while it runs. The
//! OS drops the lock when the process ends, even on a crash, so it is never
//! left stale the way a PID file can be.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::process::{Command, Stdio};

const LOCK_FILE: &str = "bar.lock";
/// The running bar's process id, so uninstall can close it. Apart from the
/// lock: a locked file cannot be read on Windows.
const PID_FILE: &str = "bar.pid";
/// Set by tests that run the hooks: they must not open a window.
const NO_BAR_ENV: &str = "PULSE_NO_BAR";

/// Takes the bar's lock; `None` if another bar holds it (or it cannot be
/// opened). Keep the file alive as long as the bar runs.
pub fn lock(pulse_dir: &Path) -> Option<File> {
    lock_file(pulse_dir, LOCK_FILE)
}

/// An exclusive lock on `name` in `dir`, held while the file lives.
pub fn lock_file(pulse_dir: &Path, name: &str) -> Option<File> {
    std::fs::create_dir_all(pulse_dir).ok()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pulse_dir.join(name))
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Starts the bar, detached, unless one is running. Errors are ignored: a
/// hook never fails. If two hooks race, the second bar loses the lock and exits.
pub fn ensure_running(pulse_dir: &Path) {
    if std::env::var_os(NO_BAR_ENV).is_some() {
        return;
    }
    let Some(probe) = lock(pulse_dir) else {
        return; // a bar is running
    };
    drop(probe);
    if let Ok(exe) = std::env::current_exe() {
        let _ = spawn_detached(&exe);
    }
}

/// The argument of a bar opened by `relaunch`: it waits for the old one's lock.
pub const AFTER_RESTART: &str = "--after-restart";

/// A new bar that takes over once this one exits (Settings' Restart now).
pub fn relaunch() -> std::io::Result<()> {
    spawn_detached_with(&std::env::current_exe()?, &[AFTER_RESTART])
}

/// The bar's lock, waiting up to `tries` × 100 ms (a restart: the old bar
/// holds it until it has left).
pub fn lock_waiting(pulse_dir: &Path, tries: u32) -> Option<File> {
    (0..tries.max(1)).find_map(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        lock(pulse_dir)
    })
}

/// After a restart the old bar's WebView2 may still be closing, and a new
/// one made with other arguments (low-end mode) would fail to start.
/// Chromium holds `lockfile` in its data folder while it runs: up to 5 s.
#[cfg(windows)]
pub fn wait_webview_gone(identifier: &str) {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let file = Path::new(&local)
        .join(identifier)
        .join("EBWebView")
        .join("lockfile");
    for _ in 0..50 {
        match OpenOptions::new().write(true).open(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => return,
        }
    }
}

/// Called by the bar once it holds the lock.
pub fn write_pid(pulse_dir: &Path) {
    let _ = std::fs::write(pulse_dir.join(PID_FILE), std::process::id().to_string());
}

/// Closes a running bar (uninstall). Waits up to 3 s for it to go.
pub fn stop_bar(pulse_dir: &Path) {
    if lock(pulse_dir).is_some() {
        return; // none running
    }
    let Some(pid) = std::fs::read_to_string(pulse_dir.join(PID_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    // The file may be stale (a bar from before it existed, or a reused id):
    // only a process that is Pulse is closed.
    if !is_pulse(pid) {
        return;
    }
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/F"])
            .creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(unix)]
    let mut cmd = {
        let mut c = Command::new("kill");
        c.arg(pid.to_string());
        c
    };
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
    for _ in 0..30 {
        if lock(pulse_dir).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// After an update: a bar still running the old copy closes, and `exe`
/// (the new one) opens it again. Nothing if no bar was running.
pub fn restart_bar(pulse_dir: &Path, exe: &Path) {
    if lock(pulse_dir).is_some() {
        return; // none running
    }
    stop_bar(pulse_dir);
    let _ = spawn_detached(exe);
}

/// True if process `pid` runs a program named pulse.
fn is_pulse(pid: u32) -> bool {
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    };
    #[cfg(unix)]
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output();
    out.is_ok_and(|o| {
        let text = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
        // CSV: "pulse.exe","1234",...; ps: /path/to/pulse
        text.starts_with("\"pulse.exe\"")
            || text.trim_end().ends_with("/pulse")
            || text.trim() == "pulse"
    })
}

fn spawn_detached(exe: &Path) -> std::io::Result<()> {
    spawn_detached_with(exe, &[])
}

fn spawn_detached_with(exe: &Path, extra: &[&str]) -> std::io::Result<()> {
    let mut cmd = Command::new(exe);
    // The bar itself; with no argument, an unset-up Pulse opens setup instead.
    cmd.arg("--bar").args(extra);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        // Out of Claude Code's job, so the bar outlives the hook; a job that
        // forbids breakaway refuses the flag, so retry without it.
        let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        keep_std_handles_from_children();
        cmd.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB);
        if cmd.spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(base);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // signals to the hook's group do not reach the bar
    }
    cmd.spawn().map(drop)
}

/// Windows children inherit every inheritable handle, and the hook's stdout
/// and stderr are the pipes Claude Code reads until they close. A bar holding
/// them would make Claude Code wait on the hook for as long as the bar runs.
#[cfg(windows)]
fn keep_std_handles_from_children() {
    use std::os::windows::io::AsRawHandle;
    unsafe extern "system" {
        fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: only clears a flag on this process's own std handles; a
        // null or invalid handle makes the call fail, which is ignored.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holder_of_the_bar_lock() {
        let dir = std::env::temp_dir().join(format!("pulse-test-lock-{}", std::process::id()));
        let first = lock(&dir).expect("free lock");
        assert!(lock(&dir).is_none(), "a second bar must not start");
        drop(first);
        assert!(lock(&dir).is_some(), "released when the bar ends");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_restarted_bar_waits_for_the_old_ones_lock() {
        let dir = std::env::temp_dir().join(format!("pulse-test-wait-{}", std::process::id()));
        let old = lock(&dir).expect("free lock");
        assert!(
            lock_waiting(&dir, 1).is_none(),
            "a plain start does not wait"
        );
        let leaving = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            drop(old);
        });
        assert!(
            lock_waiting(&dir, 20).is_some(),
            "taken once the old one leaves"
        );
        leaving.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
