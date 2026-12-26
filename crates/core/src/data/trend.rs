//! Cost over the last days against the days before them, and where the month is heading.

use crate::data::aggregate::has_unpriced_usage;
use crate::data::types::{DayMap, ProviderData};
use crate::day::Day;
use crate::providers::PROVIDERS;

/// The days a forecast takes its daily mean from.
const FORECAST_BASIS: i64 = 28;

/// Fewer finished days than this say too little about a month.
const MIN_HISTORY: i64 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderTrend {
    pub provider: &'static str,
    /// Cost per day, oldest first.
    pub days: Vec<f64>,
    pub cost: f64,
    /// Over the same number of days before.
    pub previous: f64,
    /// Some usage of the days before has no price.
    pub previous_partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    pub start: Day,
    pub end: Day,
    pub providers: Vec<ProviderTrend>,
    pub cost: f64,
    /// `None` unless usage reaches back to the first of the days before.
    pub previous: Option<f64>,
    /// Some usage in `start..=end` has no price, so the costs are too low.
    pub partial: bool,
}

/// Providers this version knows, as the usage reports count them.
fn known(data: &ProviderData) -> impl Iterator<Item = (&'static str, &DayMap)> {
    PROVIDERS.iter().filter_map(|p| data.get(p.key).map(|days| (p.key, days)))
}

fn first_day(data: &ProviderData) -> Option<Day> {
    let used = known(data).flat_map(|(_, days)| days);
    used.filter(|(_, e)| e.counts.input_tokens + e.counts.output_tokens > 0).map(|(day, _)| *day).min()
}

fn cost_on(days: &DayMap, day: Day) -> f64 {
    days.get(&day).and_then(|entry| entry.counts.cost_usd).unwrap_or(0.0)
}

/// The `length` days up to and including `today`.
#[must_use]
pub fn trend(data: &ProviderData, length: i64, today: Day) -> Trend {
    let start = today.shift(1 - length);
    let mut partial = false;
    let providers: Vec<ProviderTrend> = known(data)
        .map(|(provider, map)| {
            let days: Vec<f64> = (0..length).map(|index| cost_on(map, start.shift(index))).collect();
            let unpriced = |from: Day, to: Day| {
                map.iter().any(|(day, e)| (from..=to).contains(day) && has_unpriced_usage(&e.counts))
            };
            partial |= unpriced(start, today);
            let previous = (1..=length).map(|index| cost_on(map, start.shift(-index))).sum();
            let previous_partial = unpriced(start.shift(-length), start.shift(-1));
            ProviderTrend { provider, cost: days.iter().sum(), days, previous, previous_partial }
        })
        .collect();
    let covered = first_day(data).is_some_and(|first| first <= start.shift(-length));
    Trend {
        start,
        end: today,
        cost: providers.iter().map(|p| p.cost).sum(),
        previous: covered.then(|| providers.iter().map(|p| p.previous).sum()),
        providers,
        partial,
    }
}

/// What the calendar month will have cost: `spent` so far and, for each day after `today`, the mean of
/// the last finished days. `None` while there are too few of those.
#[expect(clippy::cast_precision_loss, reason = "at most 31 days")]
#[must_use]
pub fn month_forecast(data: &ProviderData, spent: f64, today: Day) -> Option<f64> {
    let finished = first_day(data)?.inclusive_days_to(today) - 1;
    if finished < MIN_HISTORY {
        return None;
    }
    let basis = finished.min(FORECAST_BASIS);
    let recent: f64 = known(data).flat_map(|(_, map)| (1..=basis).map(|index| cost_on(map, today.shift(-index)))).sum();
    let left = today.inclusive_days_to(today.month_end(0)) - 1;
    Some(spent + recent / basis as f64 * left as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::types::{DayEntry, TokenCounts};
    use crate::time::Clock;

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    /// Codex at `cost` dollars on each of `length` days up to `last`.
    fn steady(last: Day, length: i64, cost: f64) -> ProviderData {
        let counts = TokenCounts { input_tokens: 1, cost_usd: Some(cost), ..TokenCounts::default() };
        let days = (0..length).map(|i| (last.shift(-i), DayEntry { counts: counts.clone(), ..DayEntry::default() }));
        ProviderData::from([("codex".to_owned(), days.collect())])
    }

    #[test]
    fn compares_with_the_days_before_only_when_usage_covers_them() {
        let today = day("2026-03-10");
        let mut data = steady(today, 60, 2.0);
        data["codex"][&today].counts.cost_usd = Some(5.0);
        let month = trend(&data, 30, today);
        assert_eq!((month.start, month.providers[0].days.len()), (day("2026-02-09"), 30));
        assert_eq!((month.cost, month.previous, month.partial), (63.0, Some(60.0), false));
        assert_eq!(trend(&steady(today, 59, 2.0), 30, today).previous, None);
        data["codex"][&today].counts.cost_usd = None;
        let unpriced = trend(&data, 30, today);
        assert!(unpriced.partial && !unpriced.providers[0].previous_partial);
        data["codex"][&day("2026-02-08")].counts.cost_usd = None;
        assert!(trend(&data, 30, today).providers[0].previous_partial);
    }

    #[test]
    fn forecasts_the_days_left_in_this_months_calendar() {
        let forecast = |today: &str, history| {
            let today = day(today);
            month_forecast(&steady(today, history, 2.0), 10.0, today)
        };
        assert_eq!(forecast("2028-02-28", 60), Some(12.0), "a leap February has one more day");
        assert_eq!(forecast("2027-02-28", 60), Some(10.0));
        assert_eq!(forecast("2026-12-31", 60), Some(10.0));
        assert_eq!(forecast("2026-12-01", 8), Some(70.0), "seven finished days are enough");
        assert_eq!(forecast("2026-12-01", 7), None);
        assert_eq!(month_forecast(&ProviderData::new(), 0.0, day("2026-12-01")), None);
    }

    #[test]
    fn ends_the_month_where_the_viewer_is() {
        let now: jiff::Timestamp = "2026-01-31T10:30:00Z".parse().unwrap();
        for (zone, today, forecast) in [
            ("Pacific/Kiritimati", "2026-02-01", 54.0),
            ("UTC", "2026-01-31", 0.0),
            ("Pacific/Midway", "2026-01-30", 2.0),
        ] {
            let local = Clock::fixed(now, zone).unwrap().today();
            assert_eq!(local, day(today), "{zone}");
            assert_eq!(month_forecast(&steady(local, 60, 2.0), 0.0, local), Some(forecast), "{zone}");
        }
    }
}
