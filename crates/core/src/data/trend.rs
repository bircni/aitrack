//! Cost over the last days against the days before them, and where the month is heading.

use indexmap::IndexMap;

use crate::data::aggregate::has_unpriced_usage;
use crate::data::compact::is_synthetic_model;
use crate::data::types::{CountsByKey, DayEntry, DayMap, ProviderData};
use crate::day::Day;
use crate::display::model_names::display_model_name;
use crate::providers::known_days;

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
    /// Some usage has no price, so the cost is too low.
    pub partial: bool,
    /// Over the same number of days before.
    pub previous: f64,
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
    pub partial: bool,
    pub previous_partial: bool,
}

fn first_day(data: &ProviderData) -> Option<Day> {
    let used = known_days(data).flat_map(|(_, days)| days);
    used.filter(|(_, e)| e.counts.tokens() > 0).map(|(day, _)| *day).min()
}

fn cost_on(days: &DayMap, day: Day) -> f64 {
    days.get(&day).and_then(|entry| entry.counts.cost_usd).unwrap_or(0.0)
}

/// The `length` days up to and including `today`.
#[must_use]
pub fn trend(data: &ProviderData, length: i64, today: Day) -> Trend {
    let start = today.shift(1 - length);
    let providers: Vec<ProviderTrend> = known_days(data)
        .map(|(provider, map)| {
            let days: Vec<f64> = (0..length).map(|index| cost_on(map, start.shift(index))).collect();
            let unpriced = |from: Day, to: Day| {
                map.iter().any(|(day, e)| (from..=to).contains(day) && has_unpriced_usage(&e.counts))
            };
            let partial = unpriced(start, today);
            let previous = (1..=length).map(|index| cost_on(map, start.shift(-index))).sum();
            let previous_partial = unpriced(start.shift(-length), start.shift(-1));
            ProviderTrend { provider, cost: days.iter().sum(), days, partial, previous, previous_partial }
        })
        .collect();
    let covered = first_day(data).is_some_and(|first| first <= start.shift(-length));
    Trend {
        start,
        end: today,
        cost: providers.iter().map(|p| p.cost).sum(),
        previous: covered.then(|| providers.iter().map(|p| p.previous).sum()),
        partial: providers.iter().any(|p| p.partial),
        previous_partial: providers.iter().any(|p| p.previous_partial),
        providers,
    }
}

/// A model or a project over the days of a trend.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// None for a project, which several can share.
    pub provider: Option<&'static str>,
    pub name: String,
    /// Cost per day, oldest first.
    pub days: Vec<f64>,
    pub cost: f64,
    /// Over the same number of days before.
    pub previous: f64,
}

fn series<'a>(
    data: &'a ProviderData,
    length: i64,
    today: Day,
    of: impl Fn(&'a DayEntry) -> Option<&'a CountsByKey>,
    name: impl Fn(&'static str, &str) -> (Option<&'static str>, String),
) -> Vec<Series> {
    let start = today.shift(1 - length);
    let mut found: IndexMap<(Option<&'static str>, String), Series> = IndexMap::new();
    for (provider, map) in known_days(data) {
        for (day, entry) in map.iter().filter(|(day, _)| (start.shift(-length)..=today).contains(*day)) {
            for (key, cost) in of(entry).into_iter().flatten().filter_map(|(key, c)| Some((key, c.cost_usd?))) {
                let id = name(provider, key);
                let row = found.entry(id).or_insert_with_key(|(provider, name)| Series {
                    provider: *provider,
                    name: name.clone(),
                    days: vec![0.0; usize::try_from(length).unwrap_or(0)],
                    cost: 0.0,
                    previous: 0.0,
                });
                let index = usize::try_from(start.inclusive_days_to(*day) - 1).ok();
                if let Some(on) = index.and_then(|index| row.days.get_mut(index)) {
                    *on += cost;
                    row.cost += cost;
                } else {
                    row.previous += cost;
                }
            }
        }
    }
    let mut rows: Vec<Series> = found.into_values().collect();
    rows.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    rows
}

/// What each model cost, the most expensive first. Compacted days have no models left to name.
#[must_use]
pub fn model_series(data: &ProviderData, length: i64, today: Day) -> Vec<Series> {
    let name = |provider, model: &str| {
        let name =
            if is_synthetic_model(model) { "Compacted days".to_owned() } else { display_model_name(model, false) };
        (Some(provider), name)
    };
    series(data, length, today, |entry| Some(&entry.by_model), name)
}

#[must_use]
pub fn project_series(data: &ProviderData, length: i64, today: Day) -> Vec<Series> {
    series(data, length, today, |entry| entry.by_project.as_ref(), |_, project| (None, project.to_owned()))
}

/// The running cost of this month up to today, and of the whole month before.
#[derive(Clone, Debug, PartialEq)]
pub struct MonthRun {
    pub this: Vec<f64>,
    pub before: Vec<f64>,
    /// The days this month has.
    pub length: i64,
}

#[must_use]
pub fn month_run(data: &ProviderData, today: Day) -> MonthRun {
    let run = |from: Day, to: Day| {
        let mut sum = 0.0;
        let days = (0..from.inclusive_days_to(to)).map(|index| from.shift(index));
        days.map(|day| {
            sum += known_days(data).map(|(_, map)| cost_on(map, day)).sum::<f64>();
            sum
        })
        .collect()
    };
    MonthRun {
        this: run(today.month_start(0), today),
        before: run(today.month_start(-1), today.month_end(-1)),
        length: today.month_start(0).inclusive_days_to(today.month_end(0)),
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
    let recent: f64 =
        known_days(data).flat_map(|(_, map)| (1..=basis).map(|index| cost_on(map, today.shift(-index)))).sum();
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
        assert!(unpriced.providers[0].partial && unpriced.partial && !unpriced.previous_partial);
        data["codex"][&day("2026-02-08")].counts.cost_usd = None;
        assert!(trend(&data, 30, today).previous_partial);
    }

    #[test]
    fn follows_models_and_projects_over_both_spans() {
        let counts = |cost| TokenCounts { input_tokens: 1, cost_usd: Some(cost), ..TokenCounts::default() };
        let entry = |models: &[(&str, f64)]| DayEntry {
            by_model: models.iter().map(|(model, cost)| ((*model).to_owned(), counts(*cost))).collect(),
            by_project: Some([("a/b".to_owned(), counts(models.iter().map(|(_, cost)| cost).sum()))].into()),
            ..DayEntry::default()
        };
        let data = ProviderData::from([(
            "claude_code".to_owned(),
            DayMap::from([
                (day("2026-03-06"), entry(&[("claude-opus-5", 9.0)])),
                (day("2026-03-08"), entry(&[("claude-opus-5", 4.0)])),
                (day("2026-03-10"), entry(&[("claude-opus-5", 1.0), ("claude-sonnet-5", 2.0)])),
            ]),
        )]);
        let models = model_series(&data, 2, day("2026-03-10"));
        let rows: Vec<_> = models.iter().map(|s| (s.name.as_str(), s.days.as_slice(), s.previous)).collect();
        assert_eq!(rows, [("Sonnet 5", [0.0, 2.0].as_slice(), 0.0), ("Opus 5", [0.0, 1.0].as_slice(), 4.0)]);
        let projects = project_series(&data, 2, day("2026-03-10"));
        assert_eq!((projects.len(), projects[0].cost, projects[0].previous), (1, 3.0, 4.0));
    }

    #[test]
    fn adds_a_month_up_beside_the_whole_one_before() {
        let run = month_run(&steady(day("2026-03-02"), 60, 2.0), day("2026-03-02"));
        assert_eq!((run.this, run.before.len(), run.before.last(), run.length), (vec![2.0, 4.0], 28, Some(&56.0), 31));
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
