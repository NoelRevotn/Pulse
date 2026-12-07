//! Claude Code adapter: hooks, statusLine, transcript and settings.
//! Hooks live here (#6), the statusLine in `statusline.rs` (#7); the transcript comes in #8.
//! Payload fields are documented in `docs/payloads.md`.

pub(crate) mod statusline;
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
    tool_use_id: Option<String>,
    tool_input: Option<Value>,
    notification_type: Option<String>,
    /// SessionStart: "startup", "resume"...
    source: Option<String>,
    /// PreCompact: "auto" or "manual".
    trigger: Option<String>,
    effort: Option<Effort>,
}

/// `effort: {"level": "medium"}` in hook and statusLine payloads.
#[derive(Deserialize)]
struct Effort {
    level: Option<String>,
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
        let paths = models::Paths::system();
        let handled = handle(
            event_name,
            &input,
            &dir,
            &pulse_dir,
            paths.as_ref(),
            state::now_ms(),
        );
        // Any sign of life makes sure the bar is up: it may have closed while
        // every session was inactive (say, a permission prompt left for a while).
        // The check is a lock attempt, well under a millisecond.
        if handled.is_ok() && event_name != "SessionEnd" {
            crate::app::launch::ensure_running(&pulse_dir);
        }
    }
}

fn handle(
    event_name: &str,
    input: &str,
    dir: &Path,
    pulse_dir: &Path,
    paths: Option<&models::Paths>,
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
    let prior = Session::load(dir, AGENT, &p.session_id).ok();
    // Only cuts a turn short: a session Pulse never saw is not made up.
    if matches!(event, Event::Idle) && prior.is_none() {
        return Ok(());
    }
    let start = (event_name == "SessionStart")
        .then_some(p.source.as_deref())
        .flatten();
    let new_conversation = matches!(start, Some("startup" | "clear"));
    let fresh =
        new_conversation || (start != Some("resume") && prior.as_ref().is_some_and(|s| s.fresh));
    let tokens = latest.as_ref().map(|l| {
        let t = &l.tokens;
        t.input
            .saturating_add(t.cache_read)
            .saturating_add(t.cache_write)
    });
    // A new conversation has no reply yet: a transcript's tokens are the old one's.
    let peak = if new_conversation {
        0
    } else {
        let prior_peak = prior.as_ref().map_or(0, |s| s.peak_tokens);
        prior_peak.max(tokens.unwrap_or(0))
    };
    // Only the statusLine sets `model`: with it, Claude's own % is kept.
    let has_statusline = prior.as_ref().is_some_and(|s| s.model.is_some());
    let (ctx, at_auto) = match (&latest, model_id.as_deref(), paths, has_statusline) {
        _ if new_conversation => (None, false), // no reply yet, so no tokens of its own
        (Some(l), Some(model), Some(paths), false) => context(
            pulse_dir,
            paths,
            p.cwd.as_deref(),
            l,
            model,
            peak,
            fresh,
            event_name == "PreCompact" && p.trigger.as_deref() == Some("auto"),
        ),
        _ => (None, false),
    };
    state::update(dir, AGENT, &p.session_id, now_ms, |s| {
        set_location(s, p.cwd, p.transcript_path);
        if model_id.is_some() {
            s.model_id = model_id;
        }
        if let Some(level) = p.effort.and_then(|e| e.level) {
            s.effort = Some(level);
        }
        if let (false, Some(latest)) = (new_conversation, latest) {
            s.tokens = Some(latest.tokens);
        }
        // Under the lock: a concurrent hook may have raised the peak meanwhile.
        match start {
            Some("startup" | "clear") => (s.fresh, s.peak_tokens) = (true, 0),
            Some("resume") => s.fresh = false,
            _ => {}
        }
        if !new_conversation {
            // Only this hook's own reading: a stale prior peak would undo a reset.
            s.peak_tokens = s.peak_tokens.max(tokens.unwrap_or(0));
        }
        // Compacting at the tuned window proves this conversation is not raised.
        if at_auto {
            s.peak_tokens = 0;
        }
        // Without a statusLine (desktop app) new tokens make an old % stale,
        // so an unknown % clears it rather than leaving a wrong number.
        if s.model.is_none() {
            (s.ctx_pct, s.ctx_source) = ctx.unzip();
        }
        s.apply(event, now_ms);
    })
}

/// The context % of a session without a statusLine, resolved the way Claude
/// Code resolves its auto-compact window (see `state::models`). Also records
/// what this session proves about its surface's window, and whether it just
/// proved that it runs at the tuned window.
#[allow(clippy::too_many_arguments)] // all plain inputs of one resolution
fn context(
    pulse_dir: &Path,
    paths: &models::Paths,
    cwd: Option<&str>,
    latest: &transcript::Latest,
    model: &str,
    peak: u64,
    fresh: bool,
    auto_compacting: bool,
) -> (Option<(f64, models::Source)>, bool) {
    let env = |k: &str| std::env::var(k).ok();
    let surface = models::surface(latest.entrypoint.as_deref());
    let version = latest.version.as_deref();
    let facts = models::gather(paths, &env, cwd.map(Path::new), model, surface, version);
    let t = &latest.tokens;
    let tokens = t
        .input
        .saturating_add(t.cache_read)
        .saturating_add(t.cache_write);
    let proved = models::evidence(&facts, tokens, fresh, auto_compacting);
    if let Some(regime) = proved {
        let _ = models::record_evidence(pulse_dir, surface, model, version, &facts, regime);
    }
    let at_auto = proved == Some(models::Regime::Auto);
    // Proven not raised: an older peak no longer matters.
    let peak = if at_auto { tokens } else { peak };
    let store = models::load(pulse_dir);
    let regime = store.regime(surface, model, version, &facts);
    let ctx = models::resolve(&facts, tokens, peak, regime)
        .filter(|&(_, source)| source != models::Source::Evidence || store.trusted(model, version));
    (ctx, at_auto)
}

/// A working session whose turn the user cut short (Esc, a rejected
/// permission) turns Done: Claude sends no hook then, so the bar checks the
/// transcript when it changes. True if it turned Done.
pub fn catch_interrupt(dir: &Path, s: &Session, now_ms: u64) -> bool {
    if s.agent != AGENT || !s.status.working() {
        return false;
    }
    let Some(at) = s
        .transcript_path
        .as_deref()
        .and_then(|p| transcript::interrupted_at(Path::new(p)))
    else {
        return false;
    };
    // An interrupt from before this turn's prompt is old news. A second of
    // slack: the hook stamps the turn a moment after Claude writes the prompt.
    let this_turn = |s: &Session| s.turn_started_at.is_none_or(|t| at + 1000 >= t);
    if !this_turn(s) {
        return false;
    }
    let mut cut = false;
    let saved = state::update(dir, AGENT, &s.session_id, now_ms, |s| {
        // Under the lock: a new prompt may have started a turn meanwhile.
        if this_turn(s) && s.status.working() {
            s.apply(Event::Interrupted, now_ms);
            cut = true;
        }
    });
    saved.is_ok() && cut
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
            id: p.tool_use_id.clone(),
        },
        "PostToolUse" | "PostToolUseFailure" => Event::ToolEnd {
            id: p.tool_use_id.clone(),
        },
        "PermissionRequest" => Event::WaitingForUser,
        "Notification" if p.notification_type.as_deref() == Some("permission_prompt") => {
            Event::WaitingForUser
        }
        // Idle at the prompt for a minute: a turn still "working" was cut short.
        "Notification" if p.notification_type.as_deref() == Some("idle_prompt") => Event::Idle,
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
            handle(event, &fixture(file), &dir, &dir, None, i as u64).unwrap();
            let s = Session::load(&dir, AGENT, ID).unwrap();
            assert_eq!(s.status, expected, "{event}");
        }
        let s = Session::load(&dir, AGENT, ID).unwrap();
        assert_eq!(s.model_id.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(s.effort.as_deref(), Some("medium")); // kept when later events lack it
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
        const V: Option<&str> = Some("2.1.337"); // the fixture transcript's version
        let transcript =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/transcript.jsonl");
        let payload = serde_json::json!({"session_id": "s1", "transcript_path": transcript});
        handle("Stop", &payload.to_string(), &dir, &dir, None, 1).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.model_id.as_deref(), Some("claude-opus-5-5"));
        let t = s.tokens.unwrap();
        assert_eq!(t.input + t.cache_read + t.cache_write, 52210);
        // No Claude Code files (catalog, cached windows): no context % is made up.
        assert_eq!(s.ctx_pct, None);
        // With them, an auto session needs evidence of its surface's window.
        let home = dir.join("home");
        let paths = models::fake_home(&home);
        handle("Stop", &payload.to_string(), &dir, &dir, Some(&paths), 2).unwrap();
        assert_eq!(Session::load(&dir, AGENT, "s1").unwrap().ctx_pct, None);
        // A session past 400K without compacting proves this surface runs at 1M...
        let facts = models::gather(&paths, &|_| None, None, "claude-opus-5-5", "cc", V);
        let regime = models::evidence(&facts, 792_890, true, false).unwrap();
        models::record_evidence(&dir, "cc", "claude-opus-5-5", V, &facts, regime).unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, Some(&paths), 3).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.ctx_pct, Some(5.0)); // 52,210 / 1M
        assert_eq!(s.ctx_source, Some(models::Source::Evidence));
        // An auto compaction on the same version contradicts it: ambiguous, no %.
        let regime = models::evidence(&facts, 367_867, true, true).unwrap();
        models::record_evidence(&dir, "cc", "claude-opus-5-5", V, &facts, regime).unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, Some(&paths), 4).unwrap();
        assert_eq!(Session::load(&dir, AGENT, "s1").unwrap().ctx_pct, None);
        // Alone, an auto compaction below 400K proves the tuned window.
        std::fs::remove_file(dir.join("models.json")).unwrap();
        models::record_evidence(&dir, "cc", "claude-opus-5-5", V, &facts, regime).unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, Some(&paths), 4).unwrap();
        assert_eq!(
            Session::load(&dir, AGENT, "s1").unwrap().ctx_pct,
            Some(13.0)
        ); // / 400K
        // A conversation that once went past 400K may still run raised after
        // compacting: no % rather than one against the wrong window.
        state::update(&dir, AGENT, "s1", 4, |s| s.peak_tokens = 950_000).unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, Some(&paths), 4).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!((s.ctx_pct, s.peak_tokens), (None, 950_000));
        // A PreCompact hook with trigger "auto" records that evidence by itself.
        std::fs::remove_file(dir.join("models.json")).unwrap();
        let mut compact = payload.clone();
        compact["trigger"] = "auto".into();
        handle(
            "PreCompact",
            &compact.to_string(),
            &dir,
            &dir,
            Some(&paths),
            5,
        )
        .unwrap();
        assert_eq!(
            models::load(&dir).regime("cc", "claude-opus-5-5", V, &facts),
            Some(models::Regime::Auto)
        );
        // ...and proves this conversation is not raised: its old peak is cleared.
        assert_eq!(Session::load(&dir, AGENT, "s1").unwrap().peak_tokens, 0);
        // In the terminal the statusLine's own % is never overwritten.
        state::update(&dir, AGENT, "s1", 3, |s| {
            s.model = Some("Opus 5.5".into());
            s.ctx_pct = Some(14.0);
        })
        .unwrap();
        handle("Stop", &payload.to_string(), &dir, &dir, None, 4).unwrap();
        let s = Session::load(&dir, AGENT, "s1").unwrap();
        assert_eq!(s.ctx_pct, Some(14.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_sessions_seen_starting_are_fresh() {
        let dir = temp_dir("fresh");
        let fresh = |id: &str| Session::load(&dir, AGENT, id).unwrap().fresh;
        let stop = |id: &str| format!(r#"{{"session_id":"{id}"}}"#);
        handle(
            "SessionStart",
            r#"{"session_id":"a","source":"startup"}"#,
            &dir,
            &dir,
            None,
            1,
        )
        .unwrap();
        handle("Stop", &stop("a"), &dir, &dir, None, 2).unwrap();
        assert!(fresh("a"));
        handle(
            "SessionStart",
            r#"{"session_id":"a","source":"resume"}"#,
            &dir,
            &dir,
            None,
            3,
        )
        .unwrap();
        assert!(!fresh("a"));
        // A /clear reading the previous conversation's transcript starts at peak 0.
        let transcript =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/transcript.jsonl");
        let clear = serde_json::json!({"session_id": "a", "source": "clear", "transcript_path": transcript});
        handle("SessionStart", &clear.to_string(), &dir, &dir, None, 3).unwrap();
        let s = Session::load(&dir, AGENT, "a").unwrap();
        assert_eq!((s.fresh, s.peak_tokens, s.ctx_pct), (true, 0, None));
        let stop_t = serde_json::json!({"session_id": "a", "transcript_path": transcript});
        handle("Stop", &stop_t.to_string(), &dir, &dir, None, 3).unwrap();
        assert_eq!(Session::load(&dir, AGENT, "a").unwrap().peak_tokens, 52_210);
        handle("Stop", &stop("b"), &dir, &dir, None, 4).unwrap(); // joined midway
        assert!(!fresh("b"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignored_events_and_bad_input_write_nothing() {
        let dir = temp_dir("ignored");
        handle(
            "SubagentStop",
            &fixture("subagent-stop"),
            &dir,
            &dir,
            None,
            0,
        )
        .unwrap();
        let idle = r#"{"session_id":"s1","notification_type":"idle_prompt"}"#;
        handle("Notification", idle, &dir, &dir, None, 0).unwrap();
        handle(
            "SomeFutureEvent",
            r#"{"session_id":"s1"}"#,
            &dir,
            &dir,
            None,
            0,
        )
        .unwrap();
        assert!(handle("Stop", "not json", &dir, &dir, None, 0).is_err());
        assert!(handle("Stop", r#"{"session_id":"../x"}"#, &dir, &dir, None, 0).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn an_idle_prompt_ends_only_a_turn_left_working() {
        let dir = temp_dir("idle");
        let idle = |dir: &Path| {
            let p = format!(r#"{{"session_id":"{ID}","notification_type":"idle_prompt"}}"#);
            handle("Notification", &p, dir, dir, None, 9).unwrap();
            Session::load(dir, AGENT, ID).unwrap()
        };
        for (from, to, detail) in [
            (Status::Thinking, Status::Done, Some(state::INTERRUPTED)),
            (Status::Running, Status::Done, Some(state::INTERRUPTED)),
            // A permission prompt is a wait, not a cut; nor is a finished turn.
            (Status::Waiting, Status::Waiting, None),
            (Status::Done, Status::Done, None),
            (Status::Ready, Status::Ready, None),
        ] {
            state::update(&dir, AGENT, ID, 0, |s| {
                (s.status, s.status_detail) = (from, None)
            })
            .unwrap();
            let s = idle(&dir);
            assert_eq!(
                (s.status, s.status_detail.as_deref()),
                (to, detail),
                "{from:?}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_interrupt_in_the_transcript_ends_the_turn() {
        let dir = temp_dir("cut");
        std::fs::create_dir_all(&dir).unwrap();
        let t = dir.join("t.jsonl");
        let cut = r#"{"type":"user","message":{"content":[{"type":"text","text":"x"}]},"timestamp":"2026-12-07T08:00:07.000Z"}"#;
        std::fs::write(&t, cut).unwrap();
        let at = 1_796_630_407_000;
        let session = |status, started| {
            state::update(&dir, AGENT, ID, 0, |s| {
                s.status = status;
                s.turn_started_at = Some(started);
                s.transcript_path = Some(t.display().to_string());
            })
            .unwrap();
            Session::load(&dir, AGENT, ID).unwrap()
        };
        // An interrupt from an earlier turn: this one goes on.
        assert!(!catch_interrupt(
            &dir,
            &session(Status::Thinking, at + 1001),
            at + 1005
        ));
        assert_eq!(
            Session::load(&dir, AGENT, ID).unwrap().status,
            Status::Thinking
        );
        // Esc right after the prompt, before the hook stamped the turn: counts.
        assert!(catch_interrupt(
            &dir,
            &session(Status::Thinking, at + 300),
            at + 305
        ));
        // In this turn, also while waiting on a rejected permission.
        for status in [Status::Running, Status::Waiting] {
            assert!(catch_interrupt(&dir, &session(status, at - 1), at + 5));
            let s = Session::load(&dir, AGENT, ID).unwrap();
            assert_eq!(
                (s.status, s.status_detail.as_deref()),
                (Status::Done, Some(state::INTERRUPTED))
            );
        }
        // Not working any more: left alone.
        assert!(!catch_interrupt(
            &dir,
            &session(Status::Done, at - 1),
            at + 5
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_session_file_starts_over() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("claude-s1.json"), "{ broken").unwrap();
        handle("Stop", r#"{"session_id":"s1"}"#, &dir, &dir, None, 7).unwrap();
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
