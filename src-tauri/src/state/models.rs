//! Context % where no statusLine runs (the desktop app), as Claude Code itself
//! computes it: `round(100 × tokens / window)`, where the window is the
//! session's auto-compact window (v2.1.336+, like `/context`).
//!
//! Claude Code resolves that window from env, settings and a server-tuned
//! `auto` value, and can raise it to the model's full window for a single
//! conversation (e.g. a resume past 400K). Pulse reads the same files, read-only,
//! and says how sure it is ([`Source`]). When `auto` could still be either the
//! tuned window or the full one, Pulse needs evidence of which one this surface
//! uses; without it, no % is given (only tokens). Evidence and the statusLine
//! self-check live in `~/.pulse/models.json`.

use super::{Lock, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "models.json";
/// Claude Code ignores auto-compact windows below this.
const MIN_WINDOW: u64 = 100_000;
/// Versions before this run every session at the model's full window.
const AUTO_WINDOW_SINCE: (u32, u32, u32) = (2, 1, 334);
/// An `auto` session this far past the tuned window cannot be a turn that
/// overshot before compacting: it runs at a raised (full) window.
const RAISED_MARGIN: f64 = 1.25;
/// From this version the statusLine % counts against the auto-compact window.
pub const STATUSLINE_AUTO_SINCE: (u32, u32, u32) = (2, 1, 336);

/// How a context % was obtained.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Claude's own `used_percentage` (terminal).
    Statusline,
    /// Fixed by configuration or version: exact.
    Rule,
    /// `auto`, with evidence of which window this surface uses.
    Evidence,
}

/// Which window an `auto` session uses on a surface.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Regime {
    /// The server-tuned auto window (400K on current 1M models).
    Auto,
    /// The model's full window.
    Full,
}

/// Everything the window depends on, as read by [`gather`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// The model's full context window (model catalog).
    pub full: Option<u64>,
    /// A window fixed by env or settings.
    pub configured: Option<u64>,
    pub compact_disabled: bool,
    /// Claude Code before v2.1.334: always the full window.
    pub legacy: bool,
    /// The cached server-tuned `auto` window for this model.
    pub auto: Option<u64>,
    /// Hash of Claude Code's one-time "auto now 400K" prompt state.
    pub notice: u64,
}

/// Claude Code's formula (`Mws`): rounded, clamped to 0–100.
fn pct(tokens: u64, window: u64) -> f64 {
    (100.0 * tokens as f64 / window as f64)
        .round()
        .clamp(0.0, 100.0)
}

/// The context % for `tokens`, or `None` when it cannot be known for sure.
/// `peak` is the most tokens this conversation has had: once past the tuned
/// window it may run raised (Claude Code keeps a raise for the conversation),
/// even after compacting back under it.
pub fn resolve(f: &Facts, tokens: u64, peak: u64, regime: Option<Regime>) -> Option<(f64, Source)> {
    let full = f.full?;
    if f.compact_disabled {
        return Some((pct(tokens, full), Source::Rule));
    }
    if let Some(window) = f.configured {
        let window = window.min(full);
        // Past it, Claude Code raised the window to an unknown size.
        return (tokens <= window).then(|| (pct(tokens, window), Source::Rule));
    }
    // Before v2.1.334 `auto` was the full window; a configured one still applied.
    if f.legacy {
        return Some((pct(tokens, full), Source::Rule));
    }
    let auto = f.auto?.min(full);
    let far_past = tokens as f64 > auto as f64 * RAISED_MARGIN;
    let window = match regime {
        _ if auto == full || far_past => full,
        Some(Regime::Full) => full,
        Some(Regime::Auto) if peak.max(tokens) <= auto => auto,
        // Past the tuned window at some point: compacting, or raised. Unknown.
        _ => return None,
    };
    Some((pct(tokens, window), Source::Evidence))
}

/// Parses a window as Claude Code accepts it: a token count, or `500k`/`1m`.
fn parse_window(v: &Value) -> Option<u64> {
    let finite = |x: f64| (x.is_finite() && x >= 0.0).then_some(x);
    let n = match v {
        Value::Number(n) => finite(n.as_f64()?)? as u64,
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            let (num, mult) = match s.strip_suffix('k') {
                Some(n) => (n, 1_000.0),
                None => match s.strip_suffix('m') {
                    Some(n) => (n, 1_000_000.0),
                    None => (s.as_str(), 1.0),
                },
            };
            (finite(num.trim().parse::<f64>().ok()?)? * mult) as u64
        }
        _ => return None,
    };
    (n >= MIN_WINDOW).then_some(n)
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// "2.1.337" → (2, 1, 337).
pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

#[cfg(windows)]
const MANAGED: &str = r"C:\Program Files\ClaudeCode\managed-settings.json";
#[cfg(target_os = "macos")]
const MANAGED: &str = "/Library/Application Support/ClaudeCode/managed-settings.json";
#[cfg(not(any(windows, target_os = "macos")))]
const MANAGED: &str = "/etc/claude-code/managed-settings.json";

/// Where Pulse finds Claude Code's files. A struct so tests can point it elsewhere.
pub struct Paths {
    /// `~/.claude`, or `CLAUDE_CONFIG_DIR`: settings.json and cache/.
    pub claude_dir: PathBuf,
    /// `~/.claude.json`, or `.claude.json` inside `CLAUDE_CONFIG_DIR`.
    pub claude_json: PathBuf,
    pub managed: PathBuf,
}

impl Paths {
    pub fn system() -> Option<Self> {
        let (claude_dir, claude_json) =
            match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
                Some(dir) => (PathBuf::from(&dir), PathBuf::from(dir).join(".claude.json")),
                None => {
                    let home = std::env::home_dir()?;
                    (home.join(".claude"), home.join(".claude.json"))
                }
            };
        Some(Self {
            claude_dir,
            claude_json,
            managed: PathBuf::from(MANAGED),
        })
    }
}

/// Reads, never writes, the inputs of Claude Code's window resolution for
/// `model` on `surface` ("cc" terminal, "ccd" desktop). Only the window keys
/// are taken from each file.
pub fn gather(
    paths: &Paths,
    env: &dyn Fn(&str) -> Option<String>,
    cwd: Option<&Path>,
    model: &str,
    surface: &str,
    version: Option<&str>,
) -> Facts {
    // Settings files, highest precedence first.
    let managed = read_json(&paths.managed);
    let mut files = vec![managed.clone()];
    if let Some(cwd) = cwd {
        files.push(read_json(&cwd.join(".claude/settings.local.json")));
        files.push(read_json(&cwd.join(".claude/settings.json")));
    }
    files.push(read_json(&paths.claude_dir.join("settings.json")));
    let files: Vec<Value> = files.into_iter().flatten().collect();
    let per_model = |s: &Value| {
        s.get("modelSettings")?
            .get(model)?
            .get("autoCompactWindow")
            .cloned()
    };
    let top = |s: &Value| s.get("autoCompactWindow").cloned();
    // Managed wins with either key; elsewhere a per-model window beats a top-level one.
    let setting = managed
        .as_ref()
        .and_then(|m| per_model(m).or_else(|| top(m)))
        .or_else(|| files.iter().find_map(per_model))
        .or_else(|| files.iter().find_map(top));
    let configured = env("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
        .and_then(|v| parse_window(&Value::String(v)))
        .or_else(|| setting.as_ref().and_then(parse_window)); // "auto" parses to None

    let claude_json = read_json(&paths.claude_json).unwrap_or_default();
    // Claude Code's own truthy values.
    let truthy = |k: &str| {
        env(k)
            .is_some_and(|v| ["1", "true", "yes", "on"].contains(&v.trim().to_lowercase().as_str()))
    };
    let enabled = files
        .iter()
        .find_map(|s| s.get("autoCompactEnabled")?.as_bool())
        .or_else(|| claude_json.get("autoCompactEnabled")?.as_bool())
        .unwrap_or(true);
    let compact_disabled = !enabled || truthy("DISABLE_COMPACT") || truthy("DISABLE_AUTO_COMPACT");

    let auto = ["cachedGrowthBookFeatures", "cachedFeatureFlags"]
        .iter()
        .find_map(|k| {
            claude_json
                .get(k)?
                .get("tengu_glimmering_blanket")?
                .get("windows")?
                .get(model)?
                .as_u64()
        });
    let notice = ["lowerAutoWindowAskedOf", "lowerAutoWindowToldTo"]
        .iter()
        .map(|k| claude_json.get(k).map(Value::to_string).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("|");

    // A 1M catalog window is only certain for native-1M models, the ones
    // Claude Code tunes an auto window for. Others (e.g. Sonnet 4.6) run at
    // 200K unless opted in with `[1m]`, which transcripts do not show, and
    // CLAUDE_CODE_DISABLE_1M_CONTEXT caps some models at 200K but not others.
    let full = catalog_window(&paths.claude_dir, model, surface).filter(|&w| {
        w < 1_000_000 || (auto.is_some() && !truthy("CLAUDE_CODE_DISABLE_1M_CONTEXT"))
    });

    Facts {
        full,
        configured,
        compact_disabled,
        legacy: version
            .and_then(parse_version)
            .is_some_and(|v| v < AUTO_WINDOW_SINCE),
        auto,
        notice: fnv1a(notice.as_bytes()),
    }
}

/// The model's full window from Claude Code's model catalog for `surface`,
/// newest cache file first.
fn catalog_window(claude_dir: &Path, model: &str, surface: &str) -> Option<u64> {
    let dir = claude_dir.join("cache/model-catalog");
    let suffix = format!("-{surface}.json");
    let mut files: Vec<_> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(&suffix))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.iter().find_map(|(_, path)| {
        read_json(path)?
            .pointer("/catalog/config/models")?
            .as_array()?
            .iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(model))?
            .pointer("/runtime/max_input_tokens")?
            .as_u64()
    })
}

/// A hash that stays the same across Rust versions, unlike `DefaultHasher`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The catalog surface of a transcript's `entrypoint`.
pub fn surface(entrypoint: Option<&str>) -> &'static str {
    if entrypoint == Some("claude-desktop") {
        "ccd"
    } else {
        "cc"
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Evidence {
    pub regime: Regime,
    /// Both regimes seen with the same version and prompt state (a scheduled
    /// task or a huge system prompt raises one conversation): unknown until
    /// either changes.
    #[serde(default)]
    pub conflict: bool,
    /// Evidence only holds for the Claude Code version and prompt state it was seen with.
    pub version: Option<String>,
    pub notice: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Check {
    /// Counts restart with each Claude Code version: one disagreement must
    /// not switch the tier off for good once Claude Code changes again.
    pub version: Option<String>,
    pub checked: u32,
    pub mismatches: u32,
    /// Last (tokens, %) checked, so idle repaints are not counted again.
    pub last: Option<(u64, f64)>,
}

/// `~/.pulse/models.json`. Files from older versions do not parse and start over.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Store {
    /// Keyed "surface|model".
    pub evidence: BTreeMap<String, Evidence>,
    /// statusLine self-check per model.
    pub checks: BTreeMap<String, Check>,
}

pub fn load(pulse_dir: &Path) -> Store {
    read_json(&pulse_dir.join(FILE))
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Changes the store under its lock; writes only if `change` returns true.
fn update(pulse_dir: &Path, change: impl FnOnce(&mut Store) -> bool) -> io::Result<()> {
    fs::create_dir_all(pulse_dir)?;
    let path = pulse_dir.join(FILE);
    let _lock = Lock::acquire(path.with_extension("lock"))?;
    let mut store = load(pulse_dir);
    if change(&mut store) {
        write_atomic(&path, &serde_json::to_vec_pretty(&store)?)?;
    }
    Ok(())
}

impl Store {
    /// The regime known for `surface|model`, if seen with this version and prompt state.
    pub fn regime(
        &self,
        surface: &str,
        model: &str,
        version: Option<&str>,
        f: &Facts,
    ) -> Option<Regime> {
        let e = self.evidence.get(&format!("{surface}|{model}"))?;
        (e.version.as_deref() == version && e.notice == f.notice && !e.conflict).then_some(e.regime)
    }

    /// The `auto` tier stays off for a model while the self-check on this
    /// Claude Code version has disagreed with Claude. Checks from another
    /// version (terminal vs desktop can differ) do not block it.
    pub fn trusted(&self, model: &str, version: Option<&str>) -> bool {
        self.checks
            .get(model)
            .is_none_or(|c| c.version.as_deref() != version || c.mismatches == 0)
    }
}

/// What a session's tokens prove about its surface's regime, if anything.
/// Only a conversation Pulse saw start fresh (not resumed, not joined midway)
/// can prove the full window: a resumed one can run raised.
pub fn evidence(f: &Facts, tokens: u64, fresh: bool, auto_compacting: bool) -> Option<Regime> {
    if f.configured.is_some() || f.compact_disabled || f.legacy {
        return None;
    }
    let (auto, full) = (f.auto?, f.full?);
    if auto >= full {
        return None;
    }
    if tokens as f64 > auto as f64 * RAISED_MARGIN {
        fresh.then_some(Regime::Full) // with the tuned window it would have compacted long before
    } else if auto_compacting {
        Some(Regime::Auto) // compacting below the tuned window
    } else {
        None
    }
}

/// Stores `regime` as the evidence for `surface|model`, if it is new.
pub fn record_evidence(
    pulse_dir: &Path,
    surface: &str,
    model: &str,
    version: Option<&str>,
    f: &Facts,
    regime: Regime,
) -> io::Result<()> {
    let e = Evidence {
        regime,
        conflict: false,
        version: version.map(String::from),
        notice: f.notice,
    };
    let key = format!("{surface}|{model}");
    // The stored evidence after this observation.
    let merged = |old: Option<&Evidence>| match old {
        Some(o) if o.version == e.version && o.notice == e.notice => Evidence {
            conflict: o.conflict || o.regime != e.regime,
            ..o.clone()
        },
        _ => e.clone(),
    };
    let current = load(pulse_dir).evidence.get(&key).cloned();
    if current.is_some() && current == Some(merged(current.as_ref())) {
        return Ok(()); // most hooks: nothing new, no lock, no write
    }
    update(pulse_dir, |s| {
        let new = merged(s.evidence.get(&key));
        s.evidence.insert(key, new.clone()) != Some(new)
    })
}

/// The statusLine self-check: can Pulse's resolution explain Claude's own `pct`?
/// A mismatch means Claude Code changed its rules, and turns the `auto` tier off.
pub fn self_check(
    pulse_dir: &Path,
    model: &str,
    version: Option<&str>,
    f: &Facts,
    tokens: u64,
    pct_claude: f64,
) -> io::Result<()> {
    if tokens == 0 {
        return Ok(());
    }
    let candidates = match (resolve(f, tokens, tokens, None), f.full) {
        (Some((p, Source::Rule)), _) => vec![p],
        (_, Some(full)) if f.configured.is_none() && !f.compact_disabled && !f.legacy => {
            let mut c = vec![pct(tokens, full)];
            c.extend(f.auto.map(|a| pct(tokens, a.min(full))));
            c
        }
        _ => return Ok(()), // nothing to check against (e.g. raised past a configured window)
    };
    let ok = candidates.contains(&pct_claude);
    let seen = |s: &Store| s.checks.get(model).and_then(|c| c.last) == Some((tokens, pct_claude));
    if seen(&load(pulse_dir)) {
        return Ok(());
    }
    update(pulse_dir, |s| {
        if seen(s) {
            return false;
        }
        let c = s.checks.entry(model.to_string()).or_default();
        if c.version.as_deref() != version {
            *c = Check {
                version: version.map(String::from),
                ..Check::default()
            };
        }
        c.checked += 1;
        c.mismatches += u32::from(!ok);
        c.last = Some((tokens, pct_claude));
        true
    })
}

/// Writes JSON, creating folders.
#[cfg(test)]
pub(crate) fn test_write(path: &Path, json: Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, json.to_string()).unwrap();
}

/// A home in `dir` with Claude Code's model catalog (Opus 5.5, 1M) and cached
/// auto windows (400K), and no personal data.
#[cfg(test)]
pub(crate) fn fake_home(dir: &Path) -> Paths {
    let model = "claude-opus-5-5";
    let catalog = serde_json::json!({"catalog": {"config": {"models": [
        {"id": model, "runtime": {"max_input_tokens": 1_000_000}}]}}});
    for surface in ["cc", "ccd"] {
        let file = format!(".claude/cache/model-catalog/org-x-{surface}.json");
        test_write(&dir.join(file), catalog.clone());
    }
    test_write(
        &dir.join(".claude.json"),
        serde_json::json!({"cachedGrowthBookFeatures": {"tengu_glimmering_blanket": {"windows": {model: 400_000}}}}),
    );
    Paths {
        claude_dir: dir.join(".claude"),
        claude_json: dir.join(".claude.json"),
        managed: dir.join("managed-settings.json"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "claude-opus-5-5";

    fn auto_facts() -> Facts {
        Facts {
            full: Some(1_000_000),
            auto: Some(400_000),
            ..Facts::default()
        }
    }

    #[test]
    fn rules_are_exact() {
        let off = Facts {
            compact_disabled: true,
            ..auto_facts()
        };
        assert_eq!(
            resolve(&off, 103_700, 103_700, None),
            Some((10.0, Source::Rule))
        );
        let legacy = Facts {
            legacy: true,
            ..auto_facts()
        };
        assert_eq!(
            resolve(&legacy, 103_700, 103_700, None),
            Some((10.0, Source::Rule))
        );
        // A configured window applied before v2.1.334 too.
        let legacy_set = Facts {
            configured: Some(500_000),
            ..legacy
        };
        assert_eq!(
            resolve(&legacy_set, 103_700, 103_700, None),
            Some((21.0, Source::Rule))
        );
        let set = Facts {
            configured: Some(500_000),
            ..auto_facts()
        };
        assert_eq!(
            resolve(&set, 250_000, 250_000, None),
            Some((50.0, Source::Rule))
        );
        // Raised past the configured window: size unknown.
        assert_eq!(resolve(&set, 600_000, 600_000, None), None);
        // Above the model's window it is capped, as Claude Code does.
        let big = Facts {
            configured: Some(2_000_000),
            ..auto_facts()
        };
        assert_eq!(
            resolve(&big, 500_000, 500_000, None),
            Some((50.0, Source::Rule))
        );
    }

    #[test]
    fn auto_needs_evidence_unless_past_the_tuned_window() {
        let f = auto_facts();
        // Real numbers: terminal /context 168.3K / 400K = 42%, desktop 103.7K / 1M = 10%.
        assert_eq!(resolve(&f, 103_700, 103_700, None), None);
        assert_eq!(
            resolve(&f, 168_300, 168_300, Some(Regime::Auto)),
            Some((42.0, Source::Evidence))
        );
        assert_eq!(
            resolve(&f, 103_700, 103_700, Some(Regime::Full)),
            Some((10.0, Source::Evidence))
        );
        assert_eq!(
            resolve(&f, 792_890, 792_890, None),
            Some((79.0, Source::Evidence))
        );
        // One turn that overshot 400K before compacting is not a raised window.
        assert_eq!(resolve(&f, 430_000, 430_000, None), None);
        assert_eq!(resolve(&f, 430_000, 430_000, Some(Regime::Auto)), None);
        // Once past the tuned window, compacting back under it proves no lower window.
        assert_eq!(resolve(&f, 100_000, 950_000, Some(Regime::Auto)), None);
        assert_eq!(
            resolve(&f, 100_000, 950_000, Some(Regime::Full)),
            Some((10.0, Source::Evidence))
        );
        assert_eq!(
            resolve(&f, 430_000, 430_000, Some(Regime::Full)),
            Some((43.0, Source::Evidence))
        );
        // Unknown model, or no cached auto window: nothing.
        assert_eq!(
            resolve(&Facts::default(), 1000, 1000, Some(Regime::Auto)),
            None
        );
        let no_auto = Facts {
            auto: None,
            ..auto_facts()
        };
        assert_eq!(resolve(&no_auto, 1000, 1000, Some(Regime::Auto)), None);
        // A model whose tuned window is its full window needs no evidence.
        let small = Facts {
            full: Some(200_000),
            auto: Some(400_000),
            ..Facts::default()
        };
        assert_eq!(
            resolve(&small, 100_000, 100_000, None),
            Some((50.0, Source::Evidence))
        );
    }

    #[test]
    fn evidence_rules() {
        let f = auto_facts();
        assert_eq!(evidence(&f, 792_890, true, false), Some(Regime::Full));
        assert_eq!(evidence(&f, 792_890, false, false), None); // not seen starting fresh
        assert_eq!(evidence(&f, 367_867, false, true), Some(Regime::Auto));
        assert_eq!(evidence(&f, 367_867, true, true), Some(Regime::Auto));
        assert_eq!(evidence(&f, 200_000, false, false), None);
        assert_eq!(evidence(&f, 430_000, true, false), None); // overshoot, not proof
        let set = Facts {
            configured: Some(500_000),
            ..auto_facts()
        };
        assert_eq!(evidence(&set, 792_890, true, false), None);
    }

    #[test]
    fn parses_windows_like_claude_code() {
        assert_eq!(parse_window(&Value::from(200_000)), Some(200_000));
        assert_eq!(parse_window(&Value::from("500k")), Some(500_000));
        assert_eq!(parse_window(&Value::from("1M")), Some(1_000_000));
        assert_eq!(parse_window(&Value::from("auto")), None);
        assert_eq!(parse_window(&Value::from(50_000)), None);
        assert_eq!(parse_window(&Value::from(500_000.0)), Some(500_000));
        assert_eq!(parse_window(&Value::from("inf")), None);
        assert_eq!(parse_window(&Value::from("nan")), None);
        assert_eq!(parse_window(&Value::from("-500k")), None);
        assert_eq!(parse_version("2.1.333"), Some((2, 1, 333)));
        assert!(parse_version("2.1.333").unwrap() < AUTO_WINDOW_SINCE);
        assert_eq!(parse_version("garbage"), None);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pulse-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn gather_reads_claude_code_files_with_precedence() {
        let dir = temp("gather");
        let paths = fake_home(&dir);
        let none = |_: &str| None;
        let f = gather(&paths, &none, None, M, "ccd", Some("2.1.337"));
        assert_eq!(
            (f.full, f.auto, f.configured, f.legacy, f.compact_disabled),
            (Some(1_000_000), Some(400_000), None, false, false)
        );
        assert!(gather(&paths, &none, None, M, "ccd", Some("2.1.330")).legacy);
        assert_eq!(
            gather(&paths, &none, None, "unknown", "ccd", None).full,
            None
        );
        // 1M is only certain for native-1M models (those with an auto window).
        let catalog = serde_json::json!({"catalog": {"config": {"models": [
            {"id": M, "runtime": {"max_input_tokens": 1_000_000}},
            {"id": "claude-sonnet-4-6", "runtime": {"max_input_tokens": 1_000_000}},
            {"id": "claude-haiku-4-5", "runtime": {"max_input_tokens": 200_000}}]}}});
        test_write(
            &dir.join(".claude/cache/model-catalog/org-x-cc.json"),
            catalog,
        );
        assert_eq!(
            gather(&paths, &none, None, "claude-sonnet-4-6", "cc", None).full,
            None
        );
        assert_eq!(
            gather(&paths, &none, None, "claude-haiku-4-5", "cc", None).full,
            Some(200_000)
        );
        let no_1m = |k: &str| (k == "CLAUDE_CODE_DISABLE_1M_CONTEXT").then(|| "1".to_string());
        assert_eq!(gather(&paths, &no_1m, None, M, "cc", None).full, None);

        // User top-level < project per-model < managed < env.
        test_write(
            &dir.join(".claude/settings.json"),
            serde_json::json!({"autoCompactWindow": 200_000}),
        );
        assert_eq!(
            gather(&paths, &none, None, M, "cc", None).configured,
            Some(200_000)
        );
        let project = dir.join("project");
        test_write(
            &project.join(".claude/settings.json"),
            serde_json::json!({"modelSettings": {M: {"autoCompactWindow": "500k"}}}),
        );
        let in_project = |env: &dyn Fn(&str) -> Option<String>| {
            gather(&paths, env, Some(&project), M, "cc", None).configured
        };
        assert_eq!(in_project(&none), Some(500_000));
        test_write(
            &paths.managed,
            serde_json::json!({"autoCompactWindow": 300_000}),
        );
        assert_eq!(in_project(&none), Some(300_000));
        let env = |k: &str| (k == "CLAUDE_CODE_AUTO_COMPACT_WINDOW").then(|| "600k".to_string());
        assert_eq!(in_project(&env), Some(600_000));

        // Auto-compaction off, in settings or by env.
        test_write(
            &dir.join(".claude/settings.json"),
            serde_json::json!({"autoCompactEnabled": false}),
        );
        assert!(gather(&paths, &none, None, M, "cc", None).compact_disabled);
        fs::remove_file(dir.join(".claude/settings.json")).unwrap();
        let off = |k: &str| (k == "DISABLE_COMPACT").then(|| "1".to_string());
        assert!(gather(&paths, &off, None, M, "cc", None).compact_disabled);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn evidence_expires_with_version_or_prompt_state() {
        let dir = temp("evidence");
        let f = auto_facts();
        record_evidence(&dir, "ccd", M, Some("2.1.335"), &f, Regime::Full).unwrap();
        let store = load(&dir);
        assert_eq!(
            store.regime("ccd", M, Some("2.1.335"), &f),
            Some(Regime::Full)
        );
        assert_eq!(store.regime("ccd", M, Some("2.1.336"), &f), None);
        assert_eq!(store.regime("cc", M, Some("2.1.335"), &f), None);
        let answered = Facts {
            notice: 7,
            ..auto_facts()
        };
        assert_eq!(store.regime("ccd", M, Some("2.1.335"), &answered), None);
        // The opposite regime on the same version makes it ambiguous...
        record_evidence(&dir, "ccd", M, Some("2.1.335"), &f, Regime::Auto).unwrap();
        assert_eq!(load(&dir).regime("ccd", M, Some("2.1.335"), &f), None);
        record_evidence(&dir, "ccd", M, Some("2.1.335"), &f, Regime::Full).unwrap();
        assert_eq!(load(&dir).regime("ccd", M, Some("2.1.335"), &f), None);
        // ...until the version changes.
        record_evidence(&dir, "ccd", M, Some("2.1.336"), &f, Regime::Auto).unwrap();
        assert_eq!(
            load(&dir).regime("ccd", M, Some("2.1.336"), &f),
            Some(Regime::Auto)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn self_check_counts_disagreements_once() {
        let dir = temp("check");
        let f = auto_facts();
        let v = Some("2.1.337");
        self_check(&dir, M, v, &f, 168_300, 42.0).unwrap(); // 400K: explained
        self_check(&dir, M, v, &f, 168_300, 42.0).unwrap(); // idle repaint
        self_check(&dir, M, v, &f, 103_700, 10.0).unwrap(); // 1M: explained
        assert!(load(&dir).trusted(M, v));
        assert_eq!(load(&dir).checks[M].checked, 2);
        self_check(&dir, M, v, &f, 100_000, 33.0).unwrap(); // a window Pulse cannot explain
        assert!(!load(&dir).trusted(M, v));
        // Another version is not blocked, and its checks start over.
        assert!(load(&dir).trusted(M, Some("2.1.338")));
        self_check(&dir, M, Some("2.1.338"), &f, 168_300, 42.0).unwrap();
        assert!(load(&dir).trusted(M, Some("2.1.338")));
        assert_eq!(load(&dir).checks[M].checked, 1);
        // Older models.json formats are ignored, not fatal.
        fs::write(dir.join(FILE), r#"{"claude-opus-5-5":{"d_lo":1.0}}"#).unwrap();
        assert_eq!(load(&dir), Store::default());
        fs::remove_dir_all(&dir).unwrap();
    }
}
