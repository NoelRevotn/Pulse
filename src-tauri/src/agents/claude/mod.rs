//! Claude Code adapter: hooks, statusLine, transcript and settings.
//! Hooks live here (#6), the statusLine in `statusline.rs` (#7); the transcript comes in #8.
//! Payload fields are documented in `docs/payloads.md`.

mod statusline;
mod transcript;
pub use statusline::statusline;

use crate::state::{self, Event, Session, models};
use serde::Deserialize;
use serde_json::Value;
use std::io::{self, Read};
use std::path::Path;

pub const AGENT: &str = "claude";

/// The fields Pulse reads from a hook payload. Prompts, replies and tool
/// output are never deserialized, so they cannot end up in a session file.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Payload {
    session_id: String,
    cwd: Option<String>,
    transcript_path: Option<String>,
    model: Option<String>,
    tool_name: Option<String>,
    tool_input: Option<Value>,
    notification_type: Option<String>,
}

/// `pulse hook claude <Event>`: reads the payload from stdin and updates the
/// session file. Never prints and never fails: hook output can reach the
/// model's context, and a failing hook would interrupt the user.
pub fn hook(event_name: &str) {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    if let (Some(dir), Some(pulse_dir)) = (state::sessions_dir(), state::pulse_dir()) {
        let _ = handle(event_name, &input, &dir, &pulse_dir, state::now_ms());
    }
}

fn handle(
    event_name: &str,
    input: &str,
    dir: &Path,
    pulse_dir: &Path,
    now_ms: u64,
) -> io::Result<()> {
    let p: Payload = serde_json::from_str(input)?;
    let Some(event) = to_event(event_name, &p) else {
        return Ok(());
    };
    // Read before taking the lock, to keep the lock short.
    let latest = p
        .transcript_path
        .as_deref()
        .map(Path::new)
        .and_then(transcript::latest);
    let model_id = latest.as_ref().and_then(|l| l.model_id.clone()).or(p.model);
    let ctx_pct = latest.as_ref().zip(model_id.as_deref()).map(|(l, m)| {
        let t = &l.tokens;
        models::estimate(pulse_dir, m, t.input + t.cache_read + t.cache_write)
    });
    state::update(dir, AGENT, &p.session_id, now_ms, |s| {
        set_location(s, p.cwd, p.transcript_path);
        if model_id.is_some() {
            s.model_id = model_id;
        }
        if let Some(latest) = latest {
            s.tokens = Some(latest.tokens);
        }
        // Only the statusLine sets `model`: with it, Claude's own % is kept.
        // Without it (desktop app), new tokens make an old % stale, so an
        // untrusted estimate clears it rather than leaving a wrong number.
        if let (None, Some(pct)) = (&s.model, ctx_pct) {
            s.ctx_pct = pct;
        }
        s.apply(event, now_ms);
    })
}

/// Fields both hooks and the statusLine report.
fn set_location(s: &mut Session, cwd: Option<String>, transcript_path: Option<String>) {
    if let Some(cwd) = cwd {
        s.project = Path::new(&cwd)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        s.cwd = Some(cwd);
    }
    if transcript_path.is_some() {
        s.transcript_path = transcript_path;
    }
}

/// Claude Code hook name → normalized event. `None` = ignore.
fn to_event(event_name: &str, p: &Payload) -> Option<Event> {
    Some(match event_name {
        "SessionStart" => Event::SessionStart,
        "UserPromptSubmit" => Event::PromptSubmitted,
        "PreToolUse" => Event::ToolStart {
            tool: p.tool_name.clone()?,
            detail: p.tool_input.as_ref().and_then(detail),
        },
        "PostToolUse" | "PostToolUseFailure" => Event::ToolEnd,
        "PermissionRequest" => Event::WaitingForUser,
        "Notification" if p.notification_type.as_deref() == Some("permission_prompt") => {
            Event::WaitingForUser
        }
        "PreCompact" => Event::Compacting,
        "Stop" => Event::Stop,
        "SessionEnd" => Event::SessionEnd,
        // SubagentStop: the main agent keeps working. Other notifications are not states.
        _ => return None,
    })
}

/// A short, non-sensitive hint of what a tool is doing: the file name for
/// file tools, otherwise the model's own description or search pattern.
/// Raw shell commands are skipped: they can contain secrets.
fn detail(input: &Value) -> Option<String> {
    if let Some(path) = input.get("file_path").and_then(Value::as_str) {
        return Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
    }
    ["description", "pattern"]
        .iter()
        .find_map(|k| input.get(k)?.as_str().map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Status;

    const ID: &str = "00000000-0000-4000-8000-000000000001";

    fn fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude")
            .join(format!("{name}.json"));
        std::fs::read_to_string(path).unwrap()
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pulse-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn real_session_walks_through_every_status() {
        let dir = temp_dir("walk");
        let steps = [
            ("SessionStart", "session-start", Status::Ready),
            ("UserPromptSubmit", "user-prompt-submit", Status::Thinking),
            ("PreToolUse", "pre-tool-use", Status::Running),
            ("PermissionRequest", "permission-request", Status::Waiting),
            ("Notification", "notification", Status::Waiting),
            ("PostToolUse", "post-tool-use", Status::Thinking),
            ("Stop", "stop", Status::Done),
            ("SessionEnd", "session-end", Status::Idle),
        ];
        for (i, (event, file, expected)) in steps.into_iter().enumerate() {
            handle(event, &fixture(file), &dir, &dir, i as u64).unwrap();
            let s = Session::load(&dir, AGENT, ID).unwrap();
            assert_eq!(s.status, expected, "{event}");
        }
        let s = Session::load(&dir, AGENT, ID).unwrap();
        assert_eq!(s.model_id.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(s.project.as_deref(), Some("project"));
        assert_eq!(s.tools[0].name, "Write");
        assert_eq!(s.tools[0].detail.as_deref(), Some("hello.txt"));
        // The file must not contain any redacted (private) text from the payloads.
        let raw = std::fs::read_to_string(dir.join(format!("claude-{ID}.json"))).unwrap();
        assert!(!raw.contains("<redacted>"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hooks_read_tokens_from_the_transcript() {
        let dir = temp_dir("transcript");
        let transcript =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/transcript.jsonl");
        let payload = serde_json::json!({"session_id": "s1", "transcript_path": transcript});
        handle("Stop", &payload.to_string(), &dir, &dir, 1).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.model_id.as_deref(), Some("claude-opus-5-5"));
        let t = s.tokens.unwrap();
        assert_eq!(t.input + t.cache_read + t.cache_write, 52210);
        // Nothing learned about the model yet: no context % is made up.
        assert_eq!(s.ctx_pct, None);
        // Once the statusLine has proven D = 400k, hooks estimate it.
        for t in (40_000..300_000).step_by(3_001) {
            let pct = (100.0 * t as f64 / 400_000.0).round();
            models::observe(&dir, "claude-opus-5-5", t, pct).unwrap();
        }
        handle("Stop", &payload.to_string(), &dir, &dir, 2).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.ctx_pct, Some(13.0));
        // In the terminal the statusLine's own % is never overwritten.
        state::update(&dir, AGENT, "s1", 3, |s| {
            s.model = Some("Opus 5.5".into());
            s.ctx_pct = Some(14.0);
        })
        .unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, 4).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.ctx_pct, Some(14.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignored_events_and_bad_input_write_nothing() {
        let dir = temp_dir("ignored");
        handle("SubagentStop", &fixture("subagent-stop"), &dir, &dir, 0).unwrap();
        let idle = r#"{"session_id":"s1","notification_type":"idle_prompt"}"#;
        handle("Notification", idle, &dir, &dir, 0).unwrap();
        handle("SomeFutureEvent", r#"{"session_id":"s1"}"#, &dir, &dir, 0).unwrap();
        assert!(handle("Stop", "not json", &dir, &dir, 0).is_err());
        assert!(handle("Stop", r#"{"session_id":"../x"}"#, &dir, &dir, 0).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn corrupt_session_file_starts_over() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("claude-s1.json"), "{ broken").unwrap();
        handle("Stop", r#"{"session_id":"s1"}"#, &dir, &dir, 7).unwrap();
        assert_eq!(
            Session::load(&dir, AGENT, "s1").unwrap().status,
            Status::Done
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detail_skips_shell_commands() {
        let bash =
            serde_json::json!({"command": "curl -H 'token: secret'", "description": "Fetch page"});
        assert_eq!(detail(&bash).as_deref(), Some("Fetch page"));
        assert_eq!(detail(&serde_json::json!({"command": "ls"})), None);
        assert_eq!(
            detail(&serde_json::json!({"pattern": "fn main"})).as_deref(),
            Some("fn main")
        );
    }
}
