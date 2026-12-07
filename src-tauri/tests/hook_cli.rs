//! Runs the real `pulse` binary as Claude Code would: every hook must print
//! nothing (output can cost tokens) and exit 0, even with bad input.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn run_hook(home: &Path, args: &[&str], stdin: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(args)
        // `home_dir` reads USERPROFILE on Windows and HOME elsewhere.
        .env("USERPROFILE", home)
        .env("HOME", home)
        .env("PULSE_NO_BAR", "1") // the bar's own launch is tested by hand
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn every_hook_is_silent_and_exits_zero() {
    let home = std::env::temp_dir().join(format!("pulse-hook-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude");
    let cases = [
        ("SessionStart", "session-start"),
        ("SessionStart", "session-start-desktop"),
        ("UserPromptSubmit", "user-prompt-submit"),
        ("PreToolUse", "pre-tool-use"),
        ("PermissionRequest", "permission-request"),
        ("Notification", "notification"),
        ("Notification", "notification-idle"),
        ("PostToolUse", "post-tool-use"),
        ("SubagentStop", "subagent-stop"),
        ("Stop", "stop"),
        ("SessionEnd", "session-end"),
    ];
    let mut runs: Vec<(String, Vec<&str>, String)> = cases
        .iter()
        .map(|(event, file)| {
            let payload = std::fs::read_to_string(fixtures.join(format!("{file}.json"))).unwrap();
            (event.to_string(), vec!["hook", "claude", event], payload)
        })
        .collect();
    // Payloads that reach the context-% resolver: resume, auto compaction.
    let transcript = fixtures.join("transcript.jsonl");
    for (event, extra) in [
        ("SessionStart", serde_json::json!({"source": "resume"})),
        ("PreCompact", serde_json::json!({"trigger": "auto"})),
    ] {
        let mut payload = serde_json::json!({"session_id": "s1", "transcript_path": transcript});
        payload
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        runs.push((
            event.into(),
            vec!["hook", "claude", event],
            payload.to_string(),
        ));
    }
    // Idle at the prompt in a session Pulse never saw: nothing to cut short.
    runs.push((
        "idle, unknown session".into(),
        vec!["hook", "claude", "Notification"],
        r#"{"session_id":"s-unseen","notification_type":"idle_prompt"}"#.into(),
    ));
    // Bad input must be just as quiet.
    runs.push((
        "bad json".into(),
        vec!["hook", "claude", "Stop"],
        "not json".into(),
    ));
    runs.push((
        "empty stdin".into(),
        vec!["hook", "claude", "Stop"],
        String::new(),
    ));
    runs.push((
        "unknown agent".into(),
        vec!["hook", "codex", "Stop"],
        "{}".into(),
    ));

    for (name, args, stdin) in &runs {
        let out = run_hook(&home, args, stdin);
        assert_eq!(out.status.code(), Some(0), "{name}: exit code");
        assert!(
            out.stdout.is_empty(),
            "{name}: stdout {:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            out.stderr.is_empty(),
            "{name}: stderr {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let session = home
        .join(".pulse/sessions")
        .join("claude-00000000-0000-4000-8000-000000000001.json");
    let json = std::fs::read_to_string(session).unwrap();
    assert!(json.contains(r#""status": "idle""#), "{json}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn statusline_prints_minimal_line_or_chains_previous() {
    let home = std::env::temp_dir().join(format!("pulse-sl-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let payload = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/statusline.json"),
    )
    .unwrap();
    let args = ["statusline", "claude"];

    let out = run_hook(&home, &args, &payload);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "pulse · Opus 5.5 · ctx 13% · 5h 5%"
    );

    // With a saved statusLine, its output replaces the minimal line.
    std::fs::write(
        home.join(".pulse/statusline-previous.json"),
        r#"{"type":"command","command":"echo mine"}"#,
    )
    .unwrap();
    let out = run_hook(&home, &args, &payload);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "mine");
    std::fs::remove_dir_all(&home).unwrap();
}
