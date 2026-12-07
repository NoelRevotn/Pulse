//! Color themes: `dark.json` and `light.json` in `~/.pulse/themes/`, written
//! there from the built-in ones the first time, so they can be edited. A
//! missing, broken or partly wrong file never stops Pulse: each color that
//! cannot be used keeps its built-in value.

use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const DARK: &str = include_str!("../themes/dark.json");
const LIGHT: &str = include_str!("../themes/light.json");

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    /// "dark" or "light": native controls and scrollbars follow it.
    pub scheme: String,
    /// CSS custom properties, without their `--`: "bg" → `--bg`.
    pub colors: BTreeMap<String, String>,
}

fn builtin(dark: bool) -> Theme {
    serde_json::from_str(if dark { DARK } else { LIGHT }).expect("built-in themes are valid")
}

/// A plain color: `#hex` or `rgb()`/`rgba()`. Nothing else, so a theme file
/// cannot load anything (no `url()`) nor break out of its value.
fn is_color(v: &str) -> bool {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let inner = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'));
    inner.is_some_and(|i| {
        !i.is_empty() && i.chars().all(|c| c.is_ascii_digit() || " .,%".contains(c))
    })
}

impl Theme {
    /// The built-in theme with the file's colors over it: only known names,
    /// only plain colors.
    pub fn from_json(bytes: &[u8], dark: bool) -> Theme {
        let mut theme = builtin(dark);
        let Ok(file) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return theme;
        };
        if let Some(name) = file.get("name").and_then(|n| n.as_str()) {
            theme.name = name.chars().take(40).collect();
        }
        if let Some(colors) = file.get("colors").and_then(|c| c.as_object()) {
            for (key, value) in colors {
                if let (Some(slot), Some(v)) = (theme.colors.get_mut(key), value.as_str())
                    && is_color(v)
                {
                    *slot = v.trim().to_string();
                }
            }
        }
        theme
    }
}

/// The dark or light theme, from `~/.pulse/themes/`. A missing file is
/// written from the built-in one.
pub fn load(dark: bool) -> Theme {
    let Some(dir) = state::pulse_dir().map(|d| d.join("themes")) else {
        return builtin(dark);
    };
    load_from(&dir, dark)
}

fn load_from(dir: &Path, dark: bool) -> Theme {
    // Both written at once, so either can be edited before it is first used.
    for (file, text) in [("dark.json", DARK), ("light.json", LIGHT)] {
        let path = dir.join(file);
        if !path.exists() {
            let _ = std::fs::create_dir_all(dir);
            let _ = state::write_atomic(&path, text.as_bytes());
        }
    }
    std::fs::read(dir.join(if dark { "dark.json" } else { "light.json" }))
        .map(|bytes| Theme::from_json(&bytes, dark))
        .unwrap_or_else(|_| builtin(dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_have_the_same_colors() {
        let (d, l) = (builtin(true), builtin(false));
        assert_eq!(
            d.colors.keys().collect::<Vec<_>>(),
            l.colors.keys().collect::<Vec<_>>()
        );
        assert!(
            d.colors
                .values()
                .chain(l.colors.values())
                .all(|v| is_color(v))
        );
        assert_eq!((d.scheme.as_str(), l.scheme.as_str()), ("dark", "light"));
    }

    fn luminance(hex: &str) -> f64 {
        let h = hex.trim_start_matches('#');
        let c = |i: usize| {
            let x = f64::from(u8::from_str_radix(&h[i..i + 2], 16).unwrap()) / 255.0;
            if x <= 0.03928 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * c(0) + 0.7152 * c(2) + 0.0722 * c(4)
    }

    #[test]
    fn text_reads_on_every_background_aa() {
        for dark in [true, false] {
            let c = builtin(dark).colors;
            for fg in [
                "text", "muted", "dim", "grey", "accent", "violet", "amber", "green", "red",
            ] {
                for bg in ["bg", "side", "surface", "raised"] {
                    let (a, b) = (luminance(&c[fg]), luminance(&c[bg]));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{}: {fg} on {bg} is {ratio:.2}",
                        builtin(dark).name
                    );
                }
            }
            // The amber button's label (text: 4.5:1), and bars and zones
            // (graphics: 3:1) on what they are drawn on.
            let contrast = |a: &str, b: &str| {
                let (a, b) = (luminance(&c[a]), luminance(&c[b]));
                (a.max(b) + 0.05) / (a.min(b) + 0.05)
            };
            assert!(contrast("on-amber", "fill-amber") >= 4.5);
            for fill in ["accent", "fill-green", "fill-amber", "fill-red"] {
                for bg in ["bg", "surface", "raised"] {
                    let ratio = contrast(fill, bg);
                    assert!(ratio >= 3.0, "{fill} on {bg} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn the_css_defaults_match_the_dark_theme() {
        let css = include_str!("../../src/lib/tokens.css");
        for (k, v) in builtin(true).colors {
            assert!(
                css.contains(&format!("--{k}: {v};")),
                "tokens.css: --{k}: {v};"
            );
        }
    }

    #[test]
    fn a_file_changes_only_known_plain_colors() {
        let t = Theme::from_json(
            br##"{"name": "Mine", "colors": {"bg": "#000", "text": "url(http://x)", "red": "red; x: y", "new": "#fff", "accent": "rgba(1, 2, 3, 0.5)"}}"##,
            true,
        );
        let d = builtin(true);
        assert_eq!(t.name, "Mine");
        assert_eq!(t.colors["bg"], "#000");
        assert_eq!(t.colors["accent"], "rgba(1, 2, 3, 0.5)");
        assert_eq!(t.colors["text"], d.colors["text"]);
        assert_eq!(t.colors["red"], d.colors["red"]);
        assert!(!t.colors.contains_key("new"));
        assert_eq!(Theme::from_json(b"{broken", false), builtin(false));
    }

    #[test]
    fn a_missing_file_is_written_from_the_built_in_one() {
        let dir = std::env::temp_dir().join(format!("pulse-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_from(&dir, false), builtin(false));
        assert_eq!(
            std::fs::read_to_string(dir.join("light.json")).unwrap(),
            LIGHT
        );
        std::fs::write(
            dir.join("light.json"),
            br##"{"colors": {"bg": "#123456"}}"##,
        )
        .unwrap();
        assert_eq!(load_from(&dir, false).colors["bg"], "#123456");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
