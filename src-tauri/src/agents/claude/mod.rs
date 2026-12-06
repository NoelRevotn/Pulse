//! Claude Code adapter: hooks, statusLine, transcript and settings.
//! Hooks are implemented here (#6); statusLine and transcript come in #7 and #8.
//! Payload fields are documented in `docs/payloads.md`.

use crate::state::{Event, Session};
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
    if let Some(dir) = crate::state::sessions_dir() {
        let _ = handle(event_name, &input, &dir, crate::state::now_ms());
    }
}

fn handle(event_name: &str, input: &str, dir: &Path, now_ms: u64) -> io::Result<()> {
    let p: Payload = serde_json::from_str(input)?;
    let Some(event) = to_event(event_name, &p) else {
        return Ok(());
    };
    // shortcut: read-modify-write without a lock; concurrent hooks of one session can drop an update. Upgrade if #19 shows flicker.
    let mut s = match Session::load(dir, AGENT, &p.session_id) {
        Ok(s) => s,
        // Unsafe ids must not fall through to a new session file.
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Err(e),
        // Missing or unreadable file: start over rather than stay stuck.
        Err(_) => Session::new(AGENT, &p.session_id, now_ms),
    };
    if let Some(cwd) = p.cwd {
        s.project = Path::new(&cwd)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        s.cwd = Some(cwd);
    }
    if p.transcript_path.is_some() {
        s.transcript_path = p.transcript_path;
    }
    if p.model.is_some() {
        s.model = p.model;
    }
    s.apply(event, now_ms);
    s.save(dir)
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
            handle(event, &fixture(file), &dir, i as u64).unwrap();
            let s = Session::load(&dir, AGENT, ID).unwrap();
            assert_eq!(s.status, expected, "{event}");
        }
        let s = Session::load(&dir, AGENT, ID).unwrap();
        assert_eq!(s.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(s.project.as_deref(), Some("project"));
        assert_eq!(s.tools[0].name, "Write");
        assert_eq!(s.tools[0].detail.as_deref(), Some("hello.txt"));
        // The file must not contain any redacted (private) text from the payloads.
        let raw = std::fs::read_to_string(dir.join(format!("claude-{ID}.json"))).unwrap();
        assert!(!raw.contains("<redacted>"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignored_events_and_bad_input_write_nothing() {
        let dir = temp_dir("ignored");
        handle("SubagentStop", &fixture("subagent-stop"), &dir, 0).unwrap();
        let idle = r#"{"session_id":"s1","notification_type":"idle_prompt"}"#;
        handle("Notification", idle, &dir, 0).unwrap();
        handle("SomeFutureEvent", r#"{"session_id":"s1"}"#, &dir, 0).unwrap();
        assert!(handle("Stop", "not json", &dir, 0).is_err());
        assert!(handle("Stop", r#"{"session_id":"../x"}"#, &dir, 0).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn corrupt_session_file_starts_over() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("claude-s1.json"), "{ broken").unwrap();
        handle("Stop", r#"{"session_id":"s1"}"#, &dir, 7).unwrap();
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
