//! Learns, per model, the divisor behind Claude Code's context %:
//! `used_percentage = round(100 × tokens / D)`, with one fixed D per model
//! (Opus 5.5 with a 1M window uses D = 400k, so the window size is not D).
//!
//! The statusLine feeds every real observation in; each one narrows D to an
//! interval. Hooks then estimate the % from transcript tokens where no
//! statusLine runs (the desktop app), but only once the model's own track
//! record proves the estimate right. Otherwise the UI shows the token count.
//! Stored in `~/.pulse/models.json`.

use super::{Lock, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

const FILE: &str = "models.json";
/// Predictions, made while the % was already pinned to 1 point, needed before one is shown.
const MIN_PREDICTED: u32 = 20;
/// Recent observations remembered, so a statusLine repainting the same values
/// (idle, or several sessions side by side) is not counted again.
const RECENT: usize = 8;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Calibration {
    /// D lies in `[d_lo, d_hi]`.
    pub d_lo: f64,
    pub d_hi: f64,
    /// Predict-before-see record, counting only predictions precise to 1 point.
    pub predicted: u32,
    pub exact: u32,
    pub within1: u32,
    /// Times an observation contradicted the interval and learning restarted
    /// (e.g. Claude Code changed D in an update).
    pub resets: u32,
    /// Latest (tokens, %) seen, newest last.
    pub recent: Vec<(u64, f64)>,
}

/// The D values consistent with Claude showing `pct` for `tokens`.
fn bounds(tokens: f64, pct: f64) -> (f64, f64) {
    (100.0 * tokens / (pct + 0.5), 100.0 * tokens / (pct - 0.5))
}

impl Calibration {
    fn new(tokens: f64, pct: f64, resets: u32) -> Self {
        let (d_lo, d_hi) = bounds(tokens, pct);
        Self {
            d_lo,
            d_hi,
            resets,
            ..Self::default()
        }
    }

    /// The % this calibration predicts, if the interval pins it to 1 point.
    fn predict(&self, tokens: f64) -> Option<f64> {
        let spread = 100.0 * tokens / self.d_lo - 100.0 * tokens / self.d_hi;
        (spread <= 1.0 + 1e-9).then(|| (100.0 * tokens / ((self.d_lo + self.d_hi) / 2.0)).round())
    }

    fn observe(&mut self, tokens: f64, pct: f64) {
        if let Some(guess) = self.predict(tokens) {
            let err = (guess - pct).abs();
            self.predicted += 1;
            self.exact += u32::from(err == 0.0);
            self.within1 += u32::from(err <= 1.0);
        }
        let (lo, hi) = bounds(tokens, pct);
        let (lo, hi) = (self.d_lo.max(lo), self.d_hi.min(hi));
        if lo > hi {
            // A fixed D cannot explain this: start over, and earn trust again.
            *self = Self::new(tokens, pct, self.resets + 1);
        } else {
            (self.d_lo, self.d_hi) = (lo, hi);
        }
    }

    /// The context % for `tokens`, or `None` unless the record proves it:
    /// precise to 1 point, enough predictions, ≥95% exact and none off by more than 1.
    pub fn estimate(&self, tokens: u64) -> Option<f64> {
        let trusted = self.predicted >= MIN_PREDICTED
            && self.within1 == self.predicted
            && f64::from(self.exact) >= 0.95 * f64::from(self.predicted);
        if trusted {
            self.predict(tokens as f64)
        } else {
            None
        }
    }
}

type Models = BTreeMap<String, Calibration>;

/// A missing or unreadable file means nothing learned yet.
fn load(pulse_dir: &Path) -> Models {
    fs::read(pulse_dir.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Adds one statusLine observation of `model_id`. Under 1% says too little about D.
pub fn observe(pulse_dir: &Path, model_id: &str, tokens: u64, pct: f64) -> io::Result<()> {
    let seen = |models: &Models| {
        models
            .get(model_id)
            .is_some_and(|c| c.recent.contains(&(tokens, pct)))
    };
    // Most renders repeat a known value: return before taking the lock or writing.
    if tokens == 0 || !(1.0..=100.0).contains(&pct) || seen(&load(pulse_dir)) {
        return Ok(());
    }
    fs::create_dir_all(pulse_dir)?;
    let path = pulse_dir.join(FILE);
    // Sessions run their statusLines in parallel: the lock keeps every observation.
    let _lock = Lock::acquire(path.with_extension("lock"))?;
    let mut models = load(pulse_dir);
    if seen(&models) {
        return Ok(());
    }
    let t = tokens as f64;
    let c = models
        .entry(model_id.to_string())
        .and_modify(|c| c.observe(t, pct))
        .or_insert_with(|| Calibration::new(t, pct, 0));
    c.recent.push((tokens, pct));
    let excess = c.recent.len().saturating_sub(RECENT);
    c.recent.drain(..excess);
    write_atomic(&path, &serde_json::to_vec_pretty(&models)?)
}

/// The estimated context % of `model_id` at `tokens`, when trusted.
pub fn estimate(pulse_dir: &Path, model_id: &str, tokens: u64) -> Option<f64> {
    load(pulse_dir).get(model_id)?.estimate(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real Opus 5.5 statusLine observations (tokens, %), from the calibration lab.
    const OPUS: [(u64, f64); 16] = [
        (267273, 67.0),
        (269058, 67.0),
        (271993, 68.0),
        (275576, 69.0),
        (277035, 69.0),
        (278258, 70.0),
        (281453, 70.0),
        (285063, 71.0),
        (288417, 72.0),
        (289338, 72.0),
        (292611, 73.0),
        (52202, 13.0),
        (53421, 13.0),
        (54587, 14.0),
        (58171, 15.0),
        (59425, 15.0),
    ];

    fn learn(obs: impl IntoIterator<Item = (u64, f64)>) -> Calibration {
        let mut obs = obs.into_iter();
        let (t, p) = obs.next().unwrap();
        let mut c = Calibration::new(t as f64, p, 0);
        obs.for_each(|(t, p)| c.observe(t as f64, p));
        c
    }

    #[test]
    fn real_observations_pin_d_to_400k() {
        let c = learn(OPUS);
        assert!(c.d_lo <= 400_000.0 && 400_000.0 <= c.d_hi, "{c:?}");
        assert!(c.d_hi - c.d_lo < 2_000.0, "{c:?}");
        assert_eq!(c.resets, 0);
        assert_eq!(c.within1, c.predicted);
        // Not enough predictions yet: no % is shown.
        assert_eq!(c.estimate(292_611), None);
    }

    #[test]
    fn trusted_after_enough_correct_predictions() {
        let more = (40_000..300_000)
            .step_by(7_919)
            .map(|t| (t, (100.0 * t as f64 / 400_000.0).round()));
        let c = learn(OPUS.into_iter().chain(more));
        assert!(c.predicted >= MIN_PREDICTED, "{c:?}");
        assert_eq!(c.estimate(292_611), Some(73.0));
        assert_eq!(c.estimate(52_202), Some(13.0));
    }

    #[test]
    fn contradiction_restarts_learning() {
        let mut c = learn(OPUS);
        // The same tokens shown against the full 1M window cannot share D.
        c.observe(292_611.0, 29.0);
        assert_eq!(c.resets, 1);
        assert_eq!(c.predicted, 0);
        assert!(c.d_lo > 900_000.0);
        assert_eq!(c.estimate(292_611), None);
    }

    #[test]
    fn file_round_trip_per_model() {
        let dir = std::env::temp_dir().join(format!("pulse-models-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(estimate(&dir, "m", 1000), None);
        observe(&dir, "m", 0, 5.0).unwrap(); // ignored
        observe(&dir, "m", 1000, 0.0).unwrap(); // ignored
        observe(&dir, "m", 1000, 101.0).unwrap(); // ignored
        assert!(!dir.join(FILE).exists());
        for (t, p) in OPUS {
            observe(&dir, "claude-opus-5-5", t, p).unwrap();
            observe(&dir, "claude-opus-5-5", t, p).unwrap(); // idle repaint: not counted
        }
        let models = load(&dir);
        assert_eq!(models.len(), 1);
        let (saved, expected) = (&models["claude-opus-5-5"], learn(OPUS));
        assert_eq!(saved.predicted, expected.predicted);
        assert!((saved.d_lo - expected.d_lo).abs() < 1e-6); // JSON may drop the last digit
        assert!((saved.d_hi - expected.d_hi).abs() < 1e-6);
        fs::remove_dir_all(&dir).unwrap();
    }
}
