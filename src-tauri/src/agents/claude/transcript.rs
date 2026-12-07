//! Reads the latest token usage from a Claude Code transcript (JSON Lines).
//! This is the only metrics source in the desktop app, where no statusLine runs.
//! Only the end of the file is read, so hooks stay fast on long sessions.

use crate::state::Tokens;
use serde::Deserialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Tail sizes tried in turn: a single reply with a large tool call can exceed the first.
const TAIL_SIZES: [u64; 3] = [64 * 1024, 512 * 1024, 4 * 1024 * 1024];

#[derive(Debug, PartialEq)]
pub struct Latest {
    pub model_id: Option<String>,
    pub tokens: Tokens,
    /// Claude Code version that wrote the reply, e.g. "2.1.337".
    pub version: Option<String>,
    /// "cli", "claude-desktop", "sdk-cli"...
    pub entrypoint: Option<String>,
}

/// Only these fields are read; message content (prompts, replies) is skipped.
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: bool,
    version: Option<String>,
    entrypoint: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
}

/// The usage of the main agent's latest reply. Its input side (input + cache
/// read + cache write) is the current context size.
pub fn latest(path: &Path) -> Option<Latest> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    for size in TAIL_SIZES {
        let start = len.saturating_sub(size);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        let mut lines: Vec<&[u8]> = tail.split(|b| *b == b'\n').collect();
        if start > 0 {
            lines.remove(0); // starts mid-line
        }
        if let Some(found) = lines.iter().rev().find_map(|l| parse(l)) {
            return Some(found);
        }
        if start == 0 {
            break;
        }
    }
    None
}

fn parse(line: &[u8]) -> Option<Latest> {
    // Cheap check before parsing: most lines are not assistant replies.
    let contains = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
    if !contains(b"\"type\":\"assistant\"") && !contains(b"\"type\": \"assistant\"") {
        return None;
    }
    let entry: Entry = serde_json::from_slice(line).ok()?;
    let message = entry.message?;
    // Subagent replies have their own context; "<synthetic>" marks local error messages.
    if entry.kind != "assistant"
        || entry.is_sidechain
        || message.model.as_deref() == Some("<synthetic>")
    {
        return None;
    }
    let u = message.usage?;
    Some(Latest {
        model_id: message.model,
        tokens: Tokens {
            input: u.input_tokens,
            out: u.output_tokens,
            cache_read: u.cache_read_input_tokens,
            cache_write: u.cache_creation_input_tokens,
        },
        version: entry.version,
        entrypoint: entry.entrypoint,
    })
}

/// The shape of a line, for [`interrupted_at`]: who wrote it and what kind
/// of blocks it holds. Text is skipped by serde, never kept.
#[derive(Deserialize)]
struct Shape {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: bool,
    #[serde(rename = "isMeta", default)]
    is_meta: bool,
    /// Only a prompt the user sent has these.
    #[serde(rename = "permissionMode")]
    permission_mode: Option<serde::de::IgnoredAny>,
    #[serde(rename = "promptSource")]
    prompt_source: Option<serde::de::IgnoredAny>,
    timestamp: Option<String>,
    message: Option<ShapeMessage>,
}

#[derive(Deserialize)]
struct ShapeMessage {
    content: Option<Content>,
}

/// A prompt is plain text (skipped); Claude's own lines are blocks.
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
}

/// When the user cut the turn short (Esc, or a rejected permission), if the
/// main conversation's last line says so; ms since the epoch. Claude sends
/// no `Stop` then, but writes a `user` line of `text` blocks that, unlike a
/// prompt, has no `permissionMode` or `promptSource`. Read by shape only.
// shortcut: Claude's transcript format is not a contract; `idle_prompt`
// covers a change, a minute late. Seen in 2.1.308-2.1.337.
pub fn interrupted_at(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL_SIZES[0]);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    let last = tail
        .split(|b| *b == b'\n')
        .rev()
        .filter(|l| !l.iter().all(u8::is_ascii_whitespace))
        .map(|l| serde_json::from_slice::<Shape>(l).ok())
        // The main conversation's last message; bookkeeping lines are skipped.
        .find(|s| {
            s.as_ref().is_none_or(|s| {
                matches!(s.kind.as_str(), "user" | "assistant") && !s.is_sidechain && !s.is_meta
            })
        })??;
    let blocks = match last.message?.content? {
        Content::Blocks(b) => b,
        Content::Other(_) => return None,
    };
    let cut = last.kind == "user"
        && last.permission_mode.is_none()
        && last.prompt_source.is_none()
        && !blocks.is_empty()
        && blocks.iter().all(|b| b.kind == "text");
    cut.then(|| last.timestamp.as_deref().and_then(epoch_ms))?
}

/// "2026-12-07T08:30:00.123Z" (UTC, as Claude writes it) in ms since the epoch.
fn epoch_ms(t: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, min, sec) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let ms = match t.get(19..20) {
        Some(".") => n(20..23).unwrap_or(0),
        _ => 0,
    };
    // Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(((days * 24 + h) * 60 + min) * 60 + sec)
        .ok()?
        .checked_mul(1000)?
        .checked_add(ms as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/transcript.jsonl")
    }

    #[test]
    fn latest_main_reply_matches_statusline() {
        let l = latest(&fixture()).unwrap();
        assert_eq!(l.model_id.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(l.version.as_deref(), Some("2.1.337"));
        assert_eq!(l.entrypoint.as_deref(), Some("cli"));
        assert_eq!(
            l.tokens,
            Tokens {
                input: 2,
                out: 145,
                cache_read: 51755,
                cache_write: 453
            }
        );
        // Same context size the statusLine reported (`total_input_tokens`).
        assert_eq!(
            l.tokens.input + l.tokens.cache_read + l.tokens.cache_write,
            52210
        );
    }

    #[test]
    fn finds_reply_before_a_huge_last_line() {
        let path =
            std::env::temp_dir().join(format!("pulse-transcript-{}.jsonl", std::process::id()));
        let mut f = File::create(&path).unwrap();
        f.write_all(&std::fs::read(fixture()).unwrap()).unwrap();
        // A 300 KB user line after the reply: larger than the first tail size.
        writeln!(
            f,
            r#"{{"type":"user","message":{{"content":"{}"}}}}"#,
            "x".repeat(300_000)
        )
        .unwrap();
        drop(f);
        assert_eq!(latest(&path).unwrap().tokens.out, 145);
        std::fs::remove_file(&path).unwrap();
    }

    /// A transcript of these lines (anonymized shapes of real ones).
    fn lines(name: &str, lines: &[&str]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("pulse-cut-{name}-{}.jsonl", std::process::id()));
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    const PROMPT: &str = r#"{"type":"user","message":{"content":"a prompt"},"timestamp":"2026-12-07T08:00:00.000Z"}"#;
    const REPLY: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use"}]},"timestamp":"2026-12-07T08:00:05.000Z"}"#;
    const REJECTED: &str = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]},"toolUseResult":"User rejected tool use","timestamp":"2026-12-07T08:00:06.000Z"}"#;
    const CUT: &str = r#"{"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]},"isSidechain":false,"timestamp":"2026-12-07T08:00:07.250Z"}"#;
    const NOISE: &str = r#"{"type":"queue-operation","operation":"x"}"#;

    #[test]
    fn an_interrupt_is_seen_by_its_shape() {
        let at = Some(epoch_ms("2026-12-07T08:00:07.250Z").unwrap());
        // Esc while thinking, and a rejected permission; bookkeeping after it.
        for (name, ls) in [
            ("esc", vec![PROMPT, REPLY, CUT, NOISE, NOISE]),
            ("reject", vec![PROMPT, REPLY, REJECTED, CUT]),
        ] {
            let p = lines(name, &ls);
            assert_eq!(interrupted_at(&p), at, "{name}");
            std::fs::remove_file(&p).unwrap();
        }
        // Not cut: a reply, a tool result, a new prompt after the interrupt,
        // a desktop prompt (text blocks, but with promptSource), a meta line.
        let desktop = r#"{"type":"user","permissionMode":"default","promptSource":"x","message":{"content":[{"type":"text","text":"hi"}]},"timestamp":"2026-12-07T08:00:09.000Z"}"#;
        let meta =
            r#"{"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":"x"}]}}"#;
        for (name, ls) in [
            ("reply", vec![PROMPT, REPLY]),
            ("result", vec![PROMPT, REPLY, REJECTED]),
            ("again", vec![CUT, PROMPT]),
            ("desktop", vec![REPLY, desktop]),
            ("meta", vec![PROMPT, REPLY, meta]),
        ] {
            let p = lines(name, &ls);
            assert_eq!(interrupted_at(&p), None, "{name}");
            std::fs::remove_file(&p).unwrap();
        }
        // After a meta line, the interrupt before it still counts.
        let p = lines("meta-after", &[PROMPT, CUT, meta]);
        assert_eq!(interrupted_at(&p), at);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn timestamps_in_ms() {
        assert_eq!(epoch_ms("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(epoch_ms("2000-03-01T00:00:01.500Z"), Some(951_868_801_500));
        assert_eq!(
            epoch_ms("2024-02-29T23:59:59.999Z"),
            Some(1_709_251_199_999)
        );
        assert_eq!(
            epoch_ms("2026-12-07T08:00:07.250Z"),
            Some(1_796_630_407_250)
        );
        assert_eq!(epoch_ms("2026-12-07T08:00:07Z"), Some(1_796_630_407_000));
        assert_eq!(epoch_ms("garbage"), None);
    }

    #[test]
    fn missing_or_empty_transcript() {
        assert_eq!(latest(Path::new("does-not-exist.jsonl")), None);
        let path = std::env::temp_dir().join(format!("pulse-empty-{}.jsonl", std::process::id()));
        File::create(&path).unwrap();
        assert_eq!(latest(&path), None);
        std::fs::remove_file(&path).unwrap();
    }
}
