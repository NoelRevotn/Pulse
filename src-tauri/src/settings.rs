//! The user's settings, in `~/.pulse/settings.json`. Changed from Details;
//! read by the bar, Details and the app. A missing, corrupt or partly wrong
//! file never stops Pulse: each value that cannot be read takes its default.

use crate::state::{self, CostMode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

const FILE: &str = "settings.json";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    pub font: Font,
    pub cost: CostMode,
    pub text_size: TextSize,
    pub card_layout: CardLayout,
    pub card_unfold: CardUnfold,
    pub alerts: Alerts,
    pub sound: Sound,
    /// A sound when the bar opens and when the last session ends.
    pub presence_sound: bool,
    /// Context %: amber from `ctx_warn`, red and an alert from `ctx_high`.
    pub ctx_warn: u8,
    pub ctx_high: u8,
    /// Usage limit %: the same for the 5 h and 7 d limits.
    pub limit_warn: u8,
    pub limit_high: u8,
    /// The bar closes this long after the last active session.
    pub close_after_s: u32,
    /// A session with no sign of life for this long is inactive.
    pub inactive_after_min: u32,
    /// Shows or hides the bar, as `global-hotkey` reads it ("Ctrl+Alt+P").
    pub shortcut: String,
    /// Windows: WebView2 draws without the GPU (less memory), from the bar's
    /// next start.
    pub low_end: bool,
}

/// The text and number fonts: bundled, or the system's.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Font {
    /// Inter + JetBrains Mono.
    #[default]
    Inter,
    /// Geist + Geist Mono.
    Geist,
    /// IBM Plex Sans + IBM Plex Mono.
    Plex,
    /// Segoe UI + Cascadia Code on Windows, SF Pro + SF Mono on macOS.
    System,
}

/// Dark or light always, or follow the system's light or dark mode.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CardLayout {
    #[default]
    Sections,
    Bars,
    TilesFirst,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CardUnfold {
    #[default]
    Morph,
    Cascade,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    Chord,
    Soft,
    Low,
    Off,
}

/// Which events glow and sound on the pill.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct Alerts {
    pub waiting: bool,
    pub done: bool,
    pub over: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            waiting: true,
            done: true,
            over: true,
        }
    }
}

/// The fixed shortcut that opens the settings, for when the pill is out of
/// sight: ⇧⌥⌘P on macOS, Ctrl+Alt+Shift+P elsewhere.
pub const SETTINGS_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Cmd+Alt+Shift+P"
} else {
    "Ctrl+Alt+Shift+P"
};

/// The shortcut on this system: ⌥⌘P on macOS, Ctrl+Alt+P elsewhere.
pub fn default_shortcut() -> String {
    if cfg!(target_os = "macos") {
        "Cmd+Alt+P"
    } else {
        "Ctrl+Alt+P"
    }
    .into()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeMode::default(),
            font: Font::default(),
            cost: CostMode::default(),
            text_size: TextSize::default(),
            card_layout: CardLayout::default(),
            card_unfold: CardUnfold::default(),
            alerts: Alerts::default(),
            sound: Sound::default(),
            presence_sound: true,
            ctx_warn: 60,
            ctx_high: 85,
            limit_warn: 70,
            limit_high: 90,
            close_after_s: 10,
            inactive_after_min: 15,
            shortcut: default_shortcut(),
            low_end: false,
        }
    }
}

impl Settings {
    /// Reads settings from JSON, value by value: one that is wrong takes its
    /// default and the rest are kept.
    pub fn from_json(bytes: &[u8]) -> Settings {
        let Ok(serde_json::Value::Object(file)) = serde_json::from_slice(bytes) else {
            return Settings::default();
        };
        let serde_json::Value::Object(mut merged) =
            serde_json::to_value(Settings::default()).unwrap_or_default()
        else {
            return Settings::default();
        };
        for (key, value) in file {
            let Some(before) = merged.get(&key).cloned() else {
                continue; // not a setting: dropped
            };
            merged.insert(key.clone(), value);
            if serde_json::from_value::<Settings>(merged.clone().into()).is_err() {
                merged.insert(key, before);
            }
        }
        serde_json::from_value::<Settings>(merged.into())
            .unwrap_or_default()
            .checked()
    }

    /// Values in range; a pair of thresholds out of order goes back to its
    /// defaults.
    pub fn checked(mut self) -> Settings {
        let d = Settings::default();
        let pct = |v: u8| v.clamp(1, 100);
        (self.ctx_warn, self.ctx_high) = (pct(self.ctx_warn), pct(self.ctx_high));
        if self.ctx_warn >= self.ctx_high {
            (self.ctx_warn, self.ctx_high) = (d.ctx_warn, d.ctx_high);
        }
        (self.limit_warn, self.limit_high) = (pct(self.limit_warn), pct(self.limit_high));
        if self.limit_warn >= self.limit_high {
            (self.limit_warn, self.limit_high) = (d.limit_warn, d.limit_high);
        }
        self.close_after_s = self.close_after_s.clamp(1, 3600);
        self.inactive_after_min = self.inactive_after_min.clamp(1, 24 * 60);
        if self.shortcut.trim().is_empty() {
            self.shortcut = d.shortcut;
        }
        self
    }

    pub fn close_after_ms(&self) -> u64 {
        u64::from(self.close_after_s) * 1000
    }

    pub fn inactive_after_ms(&self) -> u64 {
        u64::from(self.inactive_after_min) * 60 * 1000
    }
}

static CURRENT: RwLock<Option<Settings>> = RwLock::new(None);

fn path() -> Option<PathBuf> {
    Some(state::pulse_dir()?.join(FILE))
}

fn read(path: &Path) -> Settings {
    std::fs::read(path)
        .map(|b| Settings::from_json(&b))
        .unwrap_or_default()
}

/// The settings now: read from the file the first time.
pub fn current() -> Settings {
    if let Some(s) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return s.clone();
    }
    let s = path().map(|p| read(&p)).unwrap_or_default();
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
    s
}

/// Checks, saves and makes them current. Returns what was kept.
pub fn save(settings: Settings) -> std::io::Result<Settings> {
    let settings = settings.checked();
    let path = path().ok_or_else(|| std::io::Error::other("no home directory"))?;
    state::write_atomic(&path, &serde_json::to_vec_pretty(&settings)?)?;
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(settings.clone());
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_broken_file_gives_the_defaults() {
        assert_eq!(Settings::from_json(b""), Settings::default());
        assert_eq!(Settings::from_json(b"{not json"), Settings::default());
        assert_eq!(Settings::from_json(b"[1, 2]"), Settings::default());
        assert_eq!(Settings::from_json(b"{}"), Settings::default());
    }

    #[test]
    fn a_wrong_value_takes_its_default_and_keeps_the_rest() {
        let s = Settings::from_json(
            br#"{"cost": "usd", "sound": "loud", "presence_sound": "x", "ctx_warn": "x", "close_after_s": 30, "other": 1}"#,
        );
        assert_eq!(s.cost, CostMode::Usd);
        assert_eq!(s.sound, Sound::Chord);
        assert!(s.presence_sound);
        assert!(!Settings::from_json(br#"{"presence_sound": false}"#).presence_sound);
        // Off unless set: a file from before it existed keeps the GPU.
        assert!(!s.low_end);
        assert!(Settings::from_json(br#"{"low_end": true}"#).low_end);
        assert_eq!(s.ctx_warn, 60);
        assert_eq!(s.close_after_s, 30);
        // Part of the alerts: the rest keep their defaults.
        let s = Settings::from_json(br#"{"alerts": {"done": false}}"#);
        assert_eq!(
            (s.alerts.waiting, s.alerts.done, s.alerts.over),
            (true, false, true)
        );
    }

    #[test]
    fn values_are_kept_in_range() {
        let s = Settings::from_json(br#"{"ctx_warn": 90, "ctx_high": 80, "limit_high": 300}"#);
        assert_eq!((s.ctx_warn, s.ctx_high), (60, 85));
        // 300 is not a u8: its default.
        assert_eq!(s.limit_high, 90);
        let s = Settings::from_json(br#"{"limit_warn": 10, "limit_high": 250}"#);
        assert_eq!((s.limit_warn, s.limit_high), (10, 100));
        let s = Settings::from_json(br#"{"close_after_s": 0, "shortcut": " "}"#);
        assert_eq!(s.close_after_s, 1);
        assert_eq!(s.shortcut, default_shortcut());
    }

    #[test]
    fn they_round_trip() {
        let s = Settings {
            theme: ThemeMode::Light,
            font: Font::Plex,
            cost: CostMode::Hidden,
            card_layout: CardLayout::TilesFirst,
            text_size: TextSize::Large,
            close_after_s: 60,
            ..Settings::default()
        };
        let bytes = serde_json::to_vec(&s).unwrap();
        assert_eq!(Settings::from_json(&bytes), s);
        assert!(
            String::from_utf8(bytes)
                .unwrap()
                .contains("\"tiles_first\"")
        );
    }
}
