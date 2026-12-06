//! `pulse statusline claude`: Claude Code's statusLine command. Records
//! model, cost, context and usage limits, then prints the user's previous
//! statusLine (chained) or a minimal line. Unlike hooks, its output is only
//! drawn in the terminal UI and never reaches the model.

use super::{AGENT, set_location};
use crate::state::{self, Limit, Limits, Session, models};
use serde::Deserialize;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// Where `pulse setup` (#18) keeps the user's original `statusLine` object,
/// verbatim, to chain it here and restore it on uninstall.
pub const PREVIOUS_FILE: &str = "statusline-previous.json";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Payload {
    session_id: String,
    /// `null` in the render after a session ends, which divides by the full window.
    prompt_id: Option<String>,
    /// Claude Code version, e.g. "2.1.337".
    version: Option<String>,
    cwd: Option<String>,
    transcript_path: Option<String>,
    model: Model,
    effort: Option<super::Effort>,
    cost: Cost,
    context_window: ContextWindow,
    rate_limits: RateLimits,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Model {
    id: Option<String>,
    display_name: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Cost {
    total_cost_usd: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ContextWindow {
    /// `null` until the first reply.
    used_percentage: Option<f64>,
    /// Context size: equals the transcript's input + cache read + cache write.
    total_input_tokens: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RateLimits {
    five_hour: Option<RateLimit>,
    seven_day: Option<RateLimit>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RateLimit {
    used_percentage: Option<f64>,
    resets_at: Option<u64>,
}

impl RateLimit {
    fn to_limit(&self) -> Option<Limit> {
        Some(Limit {
            pct: self.used_percentage?,
            resets_at: self.resets_at,
        })
    }
}

pub fn statusline() {
    let mut input = Vec::new();
    if io::stdin().read_to_end(&mut input).is_err() {
        return;
    }
    let session = state::sessions_dir().and_then(|dir| record(&input, &dir).ok());
    let pulse_dir = state::pulse_dir();
    let previous = pulse_dir.as_deref().and_then(previous_command);
    let line = match previous {
        Some(command) => run_previous(&command, &input).unwrap_or_default(),
        None => session
            .map(|s| minimal_line(&s))
            .unwrap_or_default()
            .into_bytes(),
    };
    let mut out = io::stdout();
    let _ = out.write_all(&line);
    let _ = out.flush();
    // After printing, so a busy models.json lock never delays the line.
    if let Some(dir) = pulse_dir {
        let _ = check(&input, &dir);
    }
}

/// Saves the statusLine metrics into the session. Never touches the status:
/// that belongs to hooks.
fn record(input: &[u8], dir: &Path) -> io::Result<Session> {
    let p: Payload = serde_json::from_slice(input)?;
    let mut saved = None;
    state::update(dir, AGENT, &p.session_id, state::now_ms(), |s| {
        set_location(s, p.cwd, p.transcript_path);
        if p.model.display_name.is_some() {
            s.model = p.model.display_name;
        }
        if p.model.id.is_some() {
            s.model_id = p.model.id;
        }
        if let Some(level) = p.effort.and_then(|e| e.level) {
            s.effort = Some(level);
        }
        if p.cost.total_cost_usd.is_some() {
            s.cost_usd = p.cost.total_cost_usd;
        }
        if p.context_window.used_percentage.is_some() {
            s.ctx_pct = p.context_window.used_percentage;
            s.ctx_source = Some(models::Source::Statusline);
        }
        let limits = Limits {
            five_h: p
                .rate_limits
                .five_hour
                .as_ref()
                .and_then(RateLimit::to_limit),
            seven_d: p
                .rate_limits
                .seven_day
                .as_ref()
                .and_then(RateLimit::to_limit),
        };
        if limits.five_h.is_some() || limits.seven_d.is_some() {
            s.limits = Some(limits);
        }
        saved = Some(s.clone());
    })?;
    saved.ok_or_else(|| io::ErrorKind::Other.into())
}

/// Checks Pulse's window resolution, the one the desktop app relies on,
/// against Claude's own %. Only from v2.1.336, when the statusLine started
/// counting against the auto-compact window.
fn check(input: &[u8], pulse_dir: &Path) -> io::Result<()> {
    let p: Payload = serde_json::from_slice(input)?;
    let cw = &p.context_window;
    let modern = p
        .version
        .as_deref()
        .and_then(models::parse_version)
        .is_some_and(|v| v >= models::STATUSLINE_AUTO_SINCE);
    if let (true, Some(_), Some(model), Some(tokens), Some(pct), Some(paths)) = (
        modern,
        &p.prompt_id,
        &p.model.id,
        cw.total_input_tokens,
        cw.used_percentage,
        models::Paths::system(),
    ) {
        let env = |k: &str| std::env::var(k).ok();
        let cwd = p.cwd.as_deref().map(Path::new);
        let facts = models::gather(&paths, &env, cwd, model, "cc", p.version.as_deref());
        models::self_check(pulse_dir, model, p.version.as_deref(), &facts, tokens, pct)?;
    }
    Ok(())
}

/// The `command` of the user's previous statusLine, if `pulse setup` saved one.
fn previous_command(pulse_dir: &Path) -> Option<String> {
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(pulse_dir.join(PREVIOUS_FILE)).ok()?).ok()?;
    let command = saved.get("command")?.as_str()?.trim();
    (!command.is_empty()).then(|| command.to_string())
}

/// Runs the user's own statusLine command (the only command Pulse ever runs,
/// and it comes from the user's settings, never from a payload) with the same
/// stdin Claude Code gave us, and returns its stdout.
fn run_previous(command: &str, input: &[u8]) -> Option<Vec<u8>> {
    let mut child = shell(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = input.to_vec();
    // Written from a thread so a child that never reads stdin cannot block us.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let output = child.wait_with_output().ok()?;
    let _ = writer.join();
    Some(output.stdout)
}

/// The shell Claude Code itself uses for statusLine commands.
#[cfg(not(windows))]
fn shell(command: &str) -> Command {
    let mut c = Command::new("sh");
    c.arg("-c").arg(command);
    c
}

/// On Windows Claude Code runs commands in Git Bash (`CLAUDE_CODE_GIT_BASH_PATH`
/// or the one next to git.exe); `cmd` is the fallback.
#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // the release exe has no console to share
    let mut c = match git_bash() {
        Some(bash) => {
            let mut c = Command::new(bash);
            c.arg("-c").arg(command);
            c
        }
        None => {
            let mut c = Command::new("cmd");
            c.arg("/C").raw_arg(command); // raw: cmd does its own quote parsing
            c
        }
    };
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

#[cfg(windows)]
fn git_bash() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH") {
        return Some(path.into());
    }
    // Not `bash` from PATH: on Windows that can be WSL's bash.exe.
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
        if !dir.join("git.exe").is_file() {
            return None;
        }
        let bash = dir.parent()?.join("bin").join("bash.exe");
        bash.is_file().then_some(bash)
    })
}

/// Shown when the user had no statusLine of their own, e.g.
/// `pulse · Opus 5.5 · ctx 13% · 5h 5%`.
fn minimal_line(s: &Session) -> String {
    let mut parts = vec!["pulse".to_string()];
    parts.extend(s.model.clone().or_else(|| s.model_id.clone()));
    parts.extend(s.ctx_pct.map(|p| format!("ctx {p:.0}%")));
    let five_h = s.limits.as_ref().and_then(|l| l.five_h.as_ref());
    parts.extend(five_h.map(|l| format!("5h {:.0}%", l.pct)));
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude")
            .join(format!("{name}.json"));
        std::fs::read(path).unwrap()
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pulse-sl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn records_metrics_without_touching_status() {
        let dir = temp_dir("record");
        let id = "00000000-0000-4000-8000-000000000001";
        state::update(&dir, AGENT, id, 0, |s| s.status = state::Status::Running).unwrap();
        let s = record(&fixture("statusline"), &dir).unwrap();
        assert_eq!(s.status, state::Status::Running);
        assert_eq!(s.model.as_deref(), Some("Opus 5.5"));
        assert_eq!(s.effort.as_deref(), Some("medium"));
        assert_eq!(s.ctx_pct, Some(13.0));
        assert_eq!(s.ctx_source, Some(state::models::Source::Statusline));
        assert!(s.cost_usd.unwrap() > 0.3);
        let limits = s.limits.as_ref().unwrap();
        assert_eq!(limits.five_h.as_ref().unwrap().pct, 5.0);
        assert_eq!(limits.seven_d.as_ref().unwrap().resets_at, Some(1797008400));
        assert_eq!(minimal_line(&s), "pulse · Opus 5.5 · ctx 13% · 5h 5%");
        // At session start the percentages are null: earlier values are kept.
        let s = record(&fixture("statusline-start"), &dir).unwrap();
        assert_eq!(s.ctx_pct, Some(13.0));
        assert_eq!(Session::load(&dir, AGENT, id).unwrap(), s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn minimal_line_hides_missing_metrics() {
        assert_eq!(minimal_line(&Session::new(AGENT, "s1", 0)), "pulse");
    }

    #[test]
    fn previous_command_reads_saved_statusline() {
        let dir = temp_dir("previous");
        assert_eq!(previous_command(&dir), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(PREVIOUS_FILE),
            r#"{"type":"command","command":" echo hi "}"#,
        )
        .unwrap();
        assert_eq!(previous_command(&dir).as_deref(), Some("echo hi"));
        std::fs::write(
            dir.join(PREVIOUS_FILE),
            r#"{"type":"command","command":""}"#,
        )
        .unwrap();
        assert_eq!(previous_command(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn previous_command_gets_the_same_stdin() {
        let out = run_previous("cat", b"{\"a\":1}").unwrap();
        assert_eq!(out, b"{\"a\":1}");
    }
}
