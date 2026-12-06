//! `pulse log <label>`: spike for issue #4. Appends each raw payload read from
//! stdin to `~/.pulse/logs/<label>.jsonl`, to study real hook and statusLine
//! payloads. Raw logs can contain prompts: they stay local, never commit them.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn run(label: &str) {
    // A hook must never print or fail (output can cost tokens), so errors are swallowed.
    let _ = append(label);
    if label == "statusline" {
        // statusLine stdout is only shown in the terminal UI, never sent to the model.
        println!("pulse log");
    }
}

fn append(label: &str) -> io::Result<()> {
    // The label becomes a file name: allow only safe characters.
    if label.is_empty()
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut payload = String::new();
    io::stdin().read_to_string(&mut payload)?;
    let dir = std::env::home_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join(".pulse")
        .join("logs");
    fs::create_dir_all(&dir)?;
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{label}.jsonl")))?
        .write_all(line(ts_ms, &payload).as_bytes()) // one write per line so parallel hooks don't interleave
}

/// One JSON Lines record. Raw newlines are only whitespace in valid JSON, so
/// flattening them keeps the payload intact and on a single line.
fn line(ts_ms: u128, payload: &str) -> String {
    let payload = payload.trim().replace(['\r', '\n'], " ");
    let payload = if payload.is_empty() { "null" } else { &payload };
    format!("{{\"ts_ms\":{ts_ms},\"payload\":{payload}}}\n")
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn line_is_single_json_record() {
        assert_eq!(
            line(5, "{\n  \"a\": \"x\\ny\"\n}\r\n"),
            "{\"ts_ms\":5,\"payload\":{   \"a\": \"x\\ny\" }}\n"
        );
        assert_eq!(line(5, "  "), "{\"ts_ms\":5,\"payload\":null}\n");
    }
}
