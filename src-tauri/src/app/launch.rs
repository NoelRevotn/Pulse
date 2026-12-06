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
/// Set by tests that run the hooks: they must not open a window.
const NO_BAR_ENV: &str = "PULSE_NO_BAR";

/// Takes the bar's lock; `None` if another bar holds it (or it cannot be
/// opened). Keep the file alive as long as the bar runs.
pub fn lock(pulse_dir: &Path) -> Option<File> {
    std::fs::create_dir_all(pulse_dir).ok()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pulse_dir.join(LOCK_FILE))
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

fn spawn_detached(exe: &Path) -> std::io::Result<()> {
    let mut cmd = Command::new(exe);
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
}
