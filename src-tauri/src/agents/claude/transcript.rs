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

    #[test]
    fn missing_or_empty_transcript() {
        assert_eq!(latest(Path::new("does-not-exist.jsonl")), None);
        let path = std::env::temp_dir().join(format!("pulse-empty-{}.jsonl", std::process::id()));
        File::create(&path).unwrap();
        assert_eq!(latest(&path), None);
        std::fs::remove_file(&path).unwrap();
    }
}
