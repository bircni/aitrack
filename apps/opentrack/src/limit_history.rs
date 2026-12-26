//! limit-history.json: how full each limit got before it reset, kept on this machine only.

use aitrack_core::quota::pacing::round_half_up;
use aitrack_core::quota::{QuotaFormat, QuotaSnapshot, QuotaWindow};
use aitrack_core::time::Clock;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pace::parse_ms;

const FORMAT: u64 = 1;
const KEEP_MS: f64 = 180.0 * 24.0 * 3_600_000.0;

/// Times are epoch ms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    resets_at: f64,
    /// The highest percentage seen.
    peak: f64,
    /// When it was first seen at 100%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full_at: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Window>,
    finished: Vec<Window>,
}

/// What the finished windows of one limit add up to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackSummary {
    pub windows: usize,
    pub hit: usize,
    /// The median, in percent.
    pub peak: f64,
    /// The median time between hitting 100% and the reset, in ms.
    pub early: Option<f64>,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let upper = values.get(values.len() / 2)?;
    let lower = values.get((values.len() - 1) / 2)?;
    Some(f64::midpoint(*lower, *upper))
}

impl Track {
    pub fn summary(&self) -> Option<TrackSummary> {
        let peak = median(self.finished.iter().map(|w| w.peak).collect())?;
        let early: Vec<f64> = self.finished.iter().filter_map(|w| Some(w.resets_at - w.full_at?)).collect();
        Some(TrackSummary { windows: self.finished.len(), hit: early.len(), peak, early: median(early) })
    }

    fn finish(&mut self, ended: f64) {
        if let Some(window) = self.open.take() {
            self.finished.push(Window { resets_at: window.resets_at.min(ended), ..window });
        }
    }

    fn record(&mut self, reading: &QuotaWindow, resets_at: Option<f64>, now: f64) {
        self.label.clone_from(&reading.label);
        if self.open.is_some_and(|open| open.resets_at <= now) {
            self.finish(now);
        }
        // An unused window has nothing to keep, and its reset can move with the clock until it is used.
        let Some(resets_at) = resets_at.filter(|at| *at > now && reading.used_percent > 0.0) else { return };
        // A reset given a few seconds apart is the same one; a much later one was brought forward.
        if self.open.is_some_and(|open| resets_at - open.resets_at > reading.period_seconds * 500.0) {
            self.finish(now);
        }
        let full = round_half_up(reading.used_percent) >= 100.0;
        let open = self.open.get_or_insert(Window { resets_at, peak: 0.0, full_at: None });
        open.peak = open.peak.max(reading.used_percent);
        if full && open.full_at.is_none() {
            open.full_at = Some(now);
        }
    }
}

/// By provider, then by limit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LimitHistory {
    format: u64,
    providers: IndexMap<String, IndexMap<String, Track>>,
}

impl LimitHistory {
    /// Empty when the file is missing or in another format.
    pub fn read(file: Value) -> Self {
        serde_json::from_value(file).ok().filter(|history: &Self| history.format == FORMAT).unwrap_or_default()
    }

    pub fn json(&self) -> String {
        aitrack_core::json::to_string(self)
    }

    pub fn tracks(&self, provider: &str) -> impl Iterator<Item = &Track> {
        self.providers.get(provider).into_iter().flat_map(IndexMap::values)
    }

    pub fn record(&mut self, clock: &Clock, snapshot: &QuotaSnapshot, now: f64) {
        self.format = FORMAT;
        let tracks = self.providers.entry(snapshot.provider.clone()).or_default();
        for window in snapshot.windows.iter().filter(|w| w.format == QuotaFormat::Percent && w.period_seconds > 0.0) {
            let resets_at = window.resets_at.as_deref().map(|at| parse_ms(clock, at));
            tracks.entry(window.id.clone()).or_default().record(window, resets_at, now);
        }
        for track in tracks.values_mut() {
            if track.open.is_some_and(|open| open.resets_at <= now) {
                track.finish(now); // A limit the provider no longer reports.
            }
            track.finished.retain(|window| window.resets_at > now - KEEP_MS);
        }
        tracks.retain(|_, track| track.open.is_some() || !track.finished.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::fixtures::{HOUR, NOW, iso, snapshot};

    /// Reads a session limit `used` percent full at `at` hours that resets at `resets` hours.
    fn read(history: &mut LimitHistory, at: f64, used: f64, resets: Option<f64>) {
        let window = QuotaWindow {
            id: "session".into(),
            label: "Session".into(),
            used_percent: used,
            resets_at: resets.map(|hours| iso(NOW + hours * HOUR)),
            period_seconds: 18_000.0,
            format: QuotaFormat::Percent,
            used_value: None,
            limit_value: None,
        };
        history.record(&Clock::in_zone("UTC").unwrap(), &snapshot(vec![window]), NOW + at * HOUR);
    }

    fn summary(history: &LimitHistory) -> Option<TrackSummary> {
        history.tracks("claude_code").next().and_then(Track::summary)
    }

    #[test]
    fn sums_up_each_window_once_it_has_reset() {
        let mut history = LimitHistory::default();
        read(&mut history, 0.0, 40.0, Some(4.0));
        read(&mut history, 1.0, 100.0, Some(4.001));
        read(&mut history, 2.0, 100.0, Some(4.0));
        assert_eq!(summary(&history), None, "still open");
        read(&mut history, 4.5, 0.0, None);
        let first = TrackSummary { windows: 1, hit: 1, peak: 100.0, early: Some(3.0 * HOUR) };
        assert_eq!(summary(&history), Some(first));
        read(&mut history, 5.0, 0.0, Some(10.0));
        read(&mut history, 5.1, 0.0, Some(10.1));
        read(&mut history, 6.0, 60.0, Some(11.0));
        read(&mut history, 7.0, 5.0, Some(12.0 + 4.0));
        let second = TrackSummary { windows: 2, hit: 1, peak: 80.0, early: Some(3.0 * HOUR) };
        assert_eq!(summary(&history), Some(second), "an unused window is left out, an early reset ends one");
        assert_eq!(LimitHistory::read(serde_json::from_str(&history.json()).unwrap()), history);
    }

    #[test]
    fn forgets_windows_after_180_days_and_ignores_a_file_it_cannot_read() {
        let mut history = LimitHistory::default();
        read(&mut history, 0.0, 40.0, Some(4.0));
        read(&mut history, 5.0, 0.0, None);
        assert!(summary(&history).is_some());
        read(&mut history, 5.0 + 180.0 * 24.0, 0.0, None);
        assert_eq!(history.tracks("claude_code").count(), 0);
        for file in [Value::Null, serde_json::json!({ "format": 2, "providers": {} }), serde_json::json!([1])] {
            assert_eq!(LimitHistory::read(file), LimitHistory::default());
        }
    }
}
