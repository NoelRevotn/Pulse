//! `pulse setup` and `pulse uninstall`: the only code that writes Claude
//! Code's settings. Setup copies the user's file first, adds Pulse's hooks and
//! statusLine without touching anything else, and remembers how to undo it.
//! Uninstall removes only what Pulse added; if nothing else changed since
//! setup, the file comes back byte for byte.

pub mod window;

use crate::agents::claude::statusline::PREVIOUS_FILE;
use crate::state;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The hook events Pulse listens to (see `agents::claude`).
pub const EVENTS: [&str; 10] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "PreCompact",
    "SessionEnd",
];
/// In `~/.pulse`: where the user's original file was copied, to undo setup.
const MANIFEST: &str = "setup.json";

/// Where everything lives.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `~/.claude/settings.json` (or under `CLAUDE_CONFIG_DIR`).
    pub settings: PathBuf,
    /// `~/.pulse`.
    pub pulse_dir: PathBuf,
}

impl Paths {
    pub fn find() -> Option<Paths> {
        let home = std::env::home_dir()?;
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        Some(Paths {
            settings: claude.join("settings.json"),
            pulse_dir: home.join(".pulse"),
        })
    }

    /// The installed copy of Pulse.
    pub fn bin(&self) -> PathBuf {
        self.pulse_dir
            .join("bin")
            .join(if cfg!(windows) { "pulse.exe" } else { "pulse" })
    }
}

/// How Claude Code runs the installed copy. Forward slashes: valid on
/// Windows too, and readable in the JSON.
fn command(bin: &Path, args: &str) -> String {
    format!(
        "\"{}\" {args}",
        bin.display().to_string().replace('\\', "/")
    )
}

/// A command Pulse added: one of its hooks or its statusLine.
fn is_ours(command: &str) -> bool {
    let c = command.to_ascii_lowercase();
    c.contains("pulse") && (c.contains(" hook claude ") || c.ends_with(" statusline claude"))
}

fn hook_entry(bin: &Path, event: &str) -> Value {
    json!({ "hooks": [{ "type": "command", "command": command(bin, &format!("hook claude {event}")) }] })
}

fn entry_is_ours(entry: &Value) -> bool {
    entry["hooks"].as_array().is_some_and(|hooks| {
        !hooks.is_empty()
            && hooks
                .iter()
                .all(|h| h["command"].as_str().is_some_and(is_ours))
    })
}

fn statusline_is_ours(v: &Value) -> bool {
    v["command"].as_str().is_some_and(is_ours)
}

/// Adds Pulse's hooks (where missing) and its statusLine. Returns the
/// statusLine it replaced, if it was the user's own.
pub fn merge(settings: &mut Map<String, Value>, bin: &Path) -> Option<Value> {
    let hooks = settings
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    // Not an object: someone else's format, never overwritten.
    if let Some(hooks) = hooks.as_object_mut() {
        add_hooks(hooks, bin);
    }
    let ours = json!({ "type": "command", "command": command(bin, "statusline claude") });
    match settings.insert("statusLine".into(), ours) {
        Some(previous) if !statusline_is_ours(&previous) => Some(previous),
        _ => None,
    }
}

fn add_hooks(hooks: &mut Map<String, Value>, bin: &Path) {
    for event in EVENTS {
        let list = hooks
            .entry(event)
            .or_insert_with(|| Value::Array(Vec::new()));
        // Not a list: someone else's format, left alone.
        if let Some(list) = list.as_array_mut()
            && !list.iter().any(entry_is_ours)
        {
            list.push(hook_entry(bin, event));
        }
    }
}

/// Removes what [`merge`] added, and puts back the user's statusLine.
pub fn unmerge(settings: &mut Map<String, Value>, previous_statusline: Option<Value>) {
    // A list or `hooks` left empty goes only if Pulse emptied it: one the
    // user had empty stays.
    let mut emptied = false;
    if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        let had = hooks.len();
        for event in EVENTS {
            if let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) {
                let n = list.len();
                list.retain(|e| !entry_is_ours(e));
                if list.is_empty() && n > 0 {
                    hooks.remove(event);
                }
            }
        }
        emptied = hooks.is_empty() && had > 0;
    }
    if emptied {
        settings.remove("hooks");
    }
    if settings.get("statusLine").is_some_and(statusline_is_ours) {
        match previous_statusline {
            Some(previous) => {
                settings.insert("statusLine".into(), previous);
            }
            None => {
                settings.remove("statusLine");
            }
        }
    }
}

/// True if any of Pulse's hooks or its statusLine is there.
fn has_any(settings: &Map<String, Value>) -> bool {
    settings.get("statusLine").is_some_and(statusline_is_ours)
        || settings
            .get("hooks")
            .and_then(Value::as_object)
            .is_some_and(|h| {
                h.values()
                    .filter_map(Value::as_array)
                    .any(|l| l.iter().any(entry_is_ours))
            })
}

/// True if Pulse's hooks and statusLine are all there.
pub fn is_set_up(settings: &Map<String, Value>) -> bool {
    settings.get("statusLine").is_some_and(statusline_is_ours)
        && EVENTS.iter().all(|e| {
            settings
                .get("hooks")
                .and_then(|h| h.get(e))
                .and_then(Value::as_array)
                .is_some_and(|list| list.iter().any(entry_is_ours))
        })
}

/// Claude Code does not use Pulse yet (or its settings cannot be read).
pub fn needs_setup() -> bool {
    Paths::find().is_some_and(|p| match read(&p.settings) {
        Ok(Some((_, map))) => !is_set_up(&map),
        Ok(None) => true,
        Err(_) => true,
    })
}

/// The settings file, read: `None` if it does not exist yet. The bytes are
/// kept to restore them exactly.
type Read = Option<(Vec<u8>, Map<String, Value>)>;

fn read(path: &Path) -> Result<Read, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} could not be read: {e}", path.display())),
    };
    match parse(&bytes) {
        Ok(map) => Ok(Some((bytes, map))),
        Err(Some(line)) => Err(format!(
            "Line {line} of {} is not valid JSON",
            path.display()
        )),
        Err(None) => Err(format!("{} is not a JSON object", path.display())),
    }
}

/// An empty file is an empty object, as Claude Code reads it; a BOM is
/// skipped. Err: the line of a syntax error, if that is the problem.
fn parse(bytes: &[u8]) -> Result<Map<String, Value>, Option<usize>> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(None),
        Err(e) => Err(Some(e.line())),
    }
}

/// The file to write: a symlinked settings.json (dotfile managers) is written
/// through, not replaced by a plain file.
fn target(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The file as text, for the diff (line ends as `\n`).
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn pretty(map: &Map<String, Value>) -> String {
    let mut s = serde_json::to_string_pretty(map).unwrap_or_default();
    s.push('\n');
    s
}

/// What setup or uninstall would do, for the window.
#[derive(Serialize, Debug)]
pub struct Plan {
    pub settings_path: String,
    /// The file as it is now, and as it will be written: the diff the user
    /// sees is the real change, reformatting included.
    pub before: String,
    pub after: String,
    /// Already as wanted: nothing to write.
    pub done: bool,
    /// Setup: the user's own statusLine, kept and chained. Uninstall: the one
    /// that comes back.
    pub own_statusline: Option<String>,
    /// Setup: this copy of Pulse is already the installed one.
    pub installed: bool,
    pub version: String,
}

fn this_exe_is(target: &Path) -> bool {
    let (Ok(me), Ok(t)) = (std::env::current_exe(), target.canonicalize()) else {
        return false;
    };
    me.canonicalize().is_ok_and(|m| m == t)
}

fn statusline_text(v: &Value) -> Option<String> {
    v["command"].as_str().map(str::to_string)
}

pub fn plan_setup(paths: &Paths) -> Result<Plan, String> {
    let current = read(&paths.settings)?;
    let before = current.as_ref().map(|(b, _)| text(b)).unwrap_or_default();
    let map = current.map(|(_, m)| m).unwrap_or_default();
    let mut after = map.clone();
    let replaced = merge(&mut after, &paths.bin());
    Ok(Plan {
        settings_path: paths.settings.display().to_string(),
        before,
        after: pretty(&after),
        done: is_set_up(&map),
        own_statusline: replaced.as_ref().and_then(statusline_text),
        installed: this_exe_is(&paths.bin()),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

#[derive(Serialize, Deserialize, Debug)]
struct Manifest {
    /// The user's file as it was before setup; `None` if there was none.
    backup: Option<PathBuf>,
}

/// What setup did.
#[derive(Serialize, Debug)]
pub struct Done {
    pub backup: Option<String>,
    /// A new copy of Pulse replaced the installed one.
    pub updated: bool,
}

/// Installs this copy, backs up the settings, and adds Pulse to them.
pub fn apply_setup(paths: &Paths) -> Result<Done, String> {
    // Read first: a broken file stops setup before anything is written.
    let current = read(&paths.settings)?;
    let updated = !this_exe_is(&paths.bin());
    install_binary(&paths.bin())?;
    let (bytes, map) = match current {
        Some((b, m)) => (Some(b), m),
        None => (None, Map::new()),
    };
    if is_set_up(&map) {
        return Ok(Done {
            backup: None,
            updated,
        });
    }
    // The copy first: nothing is written to the settings without it.
    let backup = match &bytes {
        Some(b) => {
            let dir = paths.pulse_dir.join("backups");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = dir.join(format!("settings-{}.json", stamp()));
            state::write_atomic(&file, b).map_err(|e| format!("Backup failed: {e}"))?;
            Some(file)
        }
        None => None,
    };
    // The copy to restore is the last one taken without Pulse in the file:
    // a setup over a half-set-up file keeps the earlier one.
    let manifest_path = paths.pulse_dir.join(MANIFEST);
    if !manifest_path.exists() || !has_any(&map) {
        let m = Manifest {
            backup: backup.clone(),
        };
        let text = serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?;
        state::write_atomic(&manifest_path, &text).map_err(|e| e.to_string())?;
    }
    let mut after = map;
    if let Some(previous) = merge(&mut after, &paths.bin()) {
        let text = serde_json::to_vec_pretty(&previous).map_err(|e| e.to_string())?;
        state::write_atomic(&paths.pulse_dir.join(PREVIOUS_FILE), &text)
            .map_err(|e| e.to_string())?;
    }
    if let Some(dir) = paths.settings.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    state::write_atomic(&target(&paths.settings), pretty(&after).as_bytes())
        .map_err(|e| format!("{} could not be written: {e}", paths.settings.display()))?;
    Ok(Done {
        backup: backup.map(|b| b.display().to_string()),
        updated,
    })
}

fn previous_statusline(paths: &Paths) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(paths.pulse_dir.join(PREVIOUS_FILE)).ok()?).ok()
}

/// What uninstall writes.
enum Undo {
    Keep,
    Delete,
    Write(Vec<u8>),
}

/// Untouched since setup, the original file comes back byte for byte (or
/// goes, if there was none); changed since, only Pulse's part goes.
fn undo(paths: &Paths, map: &Map<String, Value>) -> Undo {
    let mut after = map.clone();
    unmerge(&mut after, previous_statusline(paths));
    let manifest: Option<Manifest> = std::fs::read(paths.pulse_dir.join(MANIFEST))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    // Untouched since setup: the file is exactly what setup made of the copy.
    let untouched = |mut before: Map<String, Value>| {
        merge(&mut before, &paths.bin());
        before == *map
    };
    if let Some(m) = manifest {
        match m.backup.map(|p| std::fs::read(p).ok()) {
            None if untouched(Map::new()) => return Undo::Delete,
            Some(Some(bytes)) if parse(&bytes).is_ok_and(untouched) => {
                return Undo::Write(bytes);
            }
            _ => {}
        }
    }
    if after == *map {
        Undo::Keep
    } else {
        Undo::Write(pretty(&after).into_bytes())
    }
}

pub fn plan_uninstall(paths: &Paths) -> Result<Plan, String> {
    let current = read(&paths.settings)?;
    let previous = previous_statusline(paths);
    let (before, after, done) = match &current {
        None => (String::new(), String::new(), true),
        Some((bytes, map)) => match undo(paths, map) {
            Undo::Keep => (text(bytes), text(bytes), true),
            Undo::Delete => (text(bytes), String::new(), false),
            Undo::Write(new) => (text(bytes), text(&new), false),
        },
    };
    Ok(Plan {
        settings_path: paths.settings.display().to_string(),
        before,
        after,
        done,
        own_statusline: previous.as_ref().and_then(statusline_text),
        installed: false,
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

/// Removes Pulse from the settings (see [`undo`]) and forgets the setup.
pub fn apply_uninstall(paths: &Paths) -> Result<(), String> {
    if let Some((_, map)) = read(&paths.settings)? {
        let file = target(&paths.settings);
        match undo(paths, &map) {
            Undo::Keep => {}
            Undo::Delete => std::fs::remove_file(&file).map_err(|e| e.to_string())?,
            Undo::Write(bytes) => {
                state::write_atomic(&file, &bytes).map_err(|e| e.to_string())?;
            }
        }
    }
    let _ = std::fs::remove_file(paths.pulse_dir.join(PREVIOUS_FILE));
    let _ = std::fs::remove_file(paths.pulse_dir.join(MANIFEST));
    Ok(())
}

/// Copies this program to `~/.pulse/bin`, unless it already runs from there.
/// A running bar locks the old copy on Windows: it is renamed out of the way.
fn install_binary(target: &Path) -> Result<(), String> {
    if this_exe_is(target) {
        return Ok(());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if std::fs::copy(&me, target).is_ok() {
        return Ok(());
    }
    let old = target.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(target, &old)
        .and_then(|()| std::fs::copy(&me, target).map(drop))
        .map_err(|e| format!("Pulse could not be copied to {}: {e}", target.display()))
}

/// Local time is not in `std`: UTC, "2026-12-06-224105".
fn stamp() -> String {
    let secs = state::now_ms() / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("pulse-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::create_dir_all(dir.join(".pulse")).unwrap();
        Paths {
            settings: dir.join(".claude").join("settings.json"),
            pulse_dir: dir.join(".pulse"),
        }
    }

    fn map(text: &str) -> Map<String, Value> {
        parse(text.as_bytes()).unwrap()
    }

    /// The real setup then uninstall.
    fn round_trip(name: &str, original: Option<&[u8]>) {
        let p = temp(name);
        if let Some(b) = original {
            std::fs::write(&p.settings, b).unwrap();
        }
        let done = apply_setup(&p).unwrap();
        assert_eq!(done.backup.is_some(), original.is_some(), "{name}");
        assert!(p.bin().exists(), "{name}: installed");
        assert!(is_set_up(&read(&p.settings).unwrap().unwrap().1), "{name}");
        // A second setup changes nothing and takes no second copy.
        let set = std::fs::read(&p.settings).unwrap();
        assert!(apply_setup(&p).unwrap().backup.is_none());
        assert_eq!(std::fs::read(&p.settings).unwrap(), set);

        apply_uninstall(&p).unwrap();
        match original {
            Some(b) => assert_eq!(std::fs::read(&p.settings).unwrap(), b, "{name}"),
            None => assert!(!p.settings.exists(), "{name}"),
        }
        assert!(!p.pulse_dir.join(MANIFEST).exists());
        assert!(!p.pulse_dir.join(PREVIOUS_FILE).exists());
        let _ = std::fs::remove_dir_all(p.pulse_dir.parent().unwrap());
    }

    #[test]
    fn setup_then_uninstall_leaves_the_file_byte_identical() {
        round_trip("none", None);
        round_trip("empty", Some(b""));
        round_trip("plain", Some(b"{\"model\": \"opus\", \"theme\": \"dark\"}"));
        round_trip(
            "crlf",
            Some(b"{\r\n    \"model\": \"opus\",\r\n    \"hooks\": {\r\n        \"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"say done\"}]}]\r\n    }\r\n}\r\n"),
        );
        round_trip(
            "statusline",
            Some(br#"{"statusLine": {"type": "command", "command": "npx ccusage statusline", "padding": 0}, "z": 1, "a": 2}"#),
        );
        round_trip("empty-hooks", Some(br#"{"hooks": {}, "x": {"Stop": []}}"#));
        round_trip("bom", Some(b"\xEF\xBB\xBF{\"model\": \"opus\"}\n"));
    }

    #[test]
    fn uninstall_shows_the_file_it_will_write() {
        let p = temp("plan");
        let original = b"{\r\n  \"model\":   \"opus\"\r\n}\r\n";
        std::fs::write(&p.settings, original).unwrap();
        let setup = plan_setup(&p).unwrap();
        assert_eq!(
            setup.before, "{\n  \"model\":   \"opus\"\n}\n",
            "the file as it is"
        );
        apply_setup(&p).unwrap();
        let undo = plan_uninstall(&p).unwrap();
        assert_eq!(undo.after, setup.before, "back to the original text");
        let _ = std::fs::remove_dir_all(p.pulse_dir.parent().unwrap());
    }

    #[test]
    fn merge_keeps_the_users_hooks_and_adds_each_event_once() {
        let mut m = map(
            r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}}"#,
        );
        let bin = Path::new("C:/Users/x/.pulse/bin/pulse.exe");
        assert_eq!(merge(&mut m, bin), None);
        let again = m.clone();
        merge(&mut m, bin);
        assert_eq!(m, again, "a second setup adds nothing");
        let stop = m["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "say done");
        assert_eq!(
            stop[1]["hooks"][0]["command"],
            r#""C:/Users/x/.pulse/bin/pulse.exe" hook claude Stop"#
        );
        assert_eq!(m["hooks"].as_object().unwrap().len(), EVENTS.len());
        assert!(is_set_up(&m));
        unmerge(&mut m, None);
        assert_eq!(
            m,
            map(
                r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}}"#
            )
        );
    }

    #[test]
    fn a_users_statusline_is_kept_and_restored() {
        let own = json!({"type": "command", "command": "npx ccusage statusline"});
        let mut m = Map::new();
        m.insert("statusLine".into(), own.clone());
        assert_eq!(merge(&mut m, Path::new("pulse")), Some(own.clone()));
        assert!(statusline_is_ours(&m["statusLine"]));
        unmerge(&mut m, Some(own.clone()));
        assert_eq!(m["statusLine"], own);
    }

    #[test]
    fn changes_made_after_setup_survive_uninstall() {
        let p = temp("later");
        std::fs::write(&p.settings, b"{\"a\": 1}").unwrap();
        let mut m = map("{\"a\": 1}");
        merge(&mut m, &p.bin());
        m.insert("b".into(), json!(2));
        std::fs::create_dir_all(&p.pulse_dir).unwrap();
        std::fs::write(&p.settings, pretty(&m)).unwrap();
        apply_uninstall(&p).unwrap();
        assert_eq!(
            read(&p.settings).unwrap().unwrap().1,
            map("{\"a\": 1, \"b\": 2}")
        );
    }

    #[test]
    fn a_broken_file_is_never_written() {
        let p = temp("broken");
        std::fs::write(&p.settings, b"{\n  \"a\": 1,\n  oops\n}").unwrap();
        let err = plan_setup(&p).unwrap_err();
        assert!(err.starts_with("Line 3"), "{err}");
        assert!(apply_setup(&p).is_err());
        assert_eq!(
            std::fs::read(&p.settings).unwrap(),
            b"{\n  \"a\": 1,\n  oops\n}"
        );
    }

    #[test]
    fn stamp_is_a_date() {
        let s = stamp();
        assert_eq!(s.len(), 17, "{s}");
        assert!(s.starts_with("20"));
    }
}
