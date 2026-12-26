//! One calendar year of usage as a recap, for `aitrack wrapped` and opentrack.

use std::collections::BTreeMap;

use indexmap::IndexMap;
use jiff::civil::Weekday;
use serde::Serialize;

use crate::data::aggregate::has_unpriced_usage;
use crate::data::compact::is_synthetic_model;
use crate::data::project::NO_REMOTE_PROJECT;
use crate::data::types::{ProviderData, TokenCounts};
use crate::day::Day;
use crate::display::heatmap::stats::longest_run;
use crate::display::model_names::display_model_name;
use crate::providers::{known_days, provider_label};

/// The models and projects a recap names.
const TOP: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub tokens: u64,
    #[serde(rename = "costUSD")]
    pub cost_usd: Option<f64>,
    pub has_unpriced_tokens: bool,
}

impl Amount {
    fn add(&mut self, counts: &TokenCounts) {
        self.merge(Self {
            tokens: counts.tokens(),
            cost_usd: counts.cost_usd,
            has_unpriced_tokens: has_unpriced_usage(counts),
        });
    }

    fn merge(&mut self, other: Self) {
        self.tokens += other.tokens;
        if let Some(cost) = other.cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost);
        }
        self.has_unpriced_tokens |= other.has_unpriced_tokens;
    }

    /// This amount's share of `total` in tokens, 0 to 1.
    #[expect(clippy::cast_precision_loss, reason = "token counts stay far below 2^53")]
    #[must_use]
    pub fn share_of(&self, total: u64) -> f64 {
        if total == 0 { 0.0 } else { self.tokens as f64 / total as f64 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Named {
    pub name: String,
    /// The provider's key, except on a project, which several can share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Month {
    /// `YYYY-MM`.
    pub month: String,
    #[serde(flatten)]
    pub amount: Amount,
    /// The model with the most tokens.
    #[serde(skip)]
    pub model: Option<Named>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BusiestDay {
    pub date: Day,
    #[serde(flatten)]
    pub amount: Amount,
}

/// Ranked by tokens throughout, so hiding the cost gives nothing about it away.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wrapped {
    pub year: i16,
    pub from: Day,
    /// Today in the current year, unless a machine in a zone further ahead has already used a later day.
    pub to: Day,
    pub total: Amount,
    /// The same days of the year before; `None` without usage in them.
    pub previous: Option<Amount>,
    pub active_days: u64,
    pub calendar_days: i64,
    pub longest_streak: u64,
    /// Tokens on every day with usage, in order.
    #[serde(skip)]
    pub days: Vec<(Day, u64)>,
    /// Tokens per weekday, Monday first.
    #[serde(skip)]
    pub weekdays: [u64; 7],
    pub busiest_day: BusiestDay,
    /// The weekday with the most tokens, in English.
    pub busiest_weekday: &'static str,
    /// Every month from January to `to`'s.
    pub months: Vec<Month>,
    pub providers: Vec<Named>,
    pub models: Vec<Named>,
    /// Projects with a git remote.
    pub project_count: usize,
    pub projects: Vec<Named>,
}

impl Wrapped {
    /// Token growth over the same days of the year before: 0.5 is half as much again.
    #[must_use]
    pub fn growth(&self) -> Option<f64> {
        Some(self.total.share_of(self.previous?.tokens) - 1.0)
    }

    #[must_use]
    pub fn without_cost(mut self) -> Self {
        let named = self.providers.iter_mut().chain(&mut self.models).chain(&mut self.projects);
        let amounts = named.map(|n| &mut n.amount).chain(self.months.iter_mut().map(|m| &mut m.amount));
        for amount in amounts.chain([&mut self.total, &mut self.busiest_day.amount]).chain(&mut self.previous) {
            amount.cost_usd = None;
        }
        self
    }
}

const fn weekday_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// The most tokens first, the earlier one on a tie.
fn ranked(mut items: Vec<Named>) -> Vec<Named> {
    items.retain(|item| item.amount.tokens > 0);
    items.sort_by_key(|item| std::cmp::Reverse(item.amount.tokens));
    items
}

/// The years with usage, newest first.
#[must_use]
pub fn wrapped_years(data: &ProviderData) -> Vec<i16> {
    let mut years: Vec<i16> = known_days(data)
        .flat_map(|(_, days)| days)
        .filter(|(_, e)| e.counts.tokens() > 0)
        .map(|(d, _)| d.year())
        .collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    years
}

/// `None` when nothing was used in `year`.
#[must_use]
pub fn wrapped(data: &ProviderData, year: i16, today: Day) -> Option<Wrapped> {
    let mut total = Amount::default();
    let mut by_day: BTreeMap<Day, Amount> = BTreeMap::new();
    let mut models: IndexMap<(&'static str, String), Amount> = IndexMap::new();
    let mut by_month: IndexMap<(i8, &'static str, String), Amount> = IndexMap::new();
    let mut projects: IndexMap<&str, Amount> = IndexMap::new();
    let mut providers = Vec::new();
    for (key, days) in known_days(data) {
        let mut provider = Amount::default();
        for (date, entry) in days.iter().filter(|(date, entry)| date.year() == year && entry.counts.tokens() > 0) {
            total.add(&entry.counts);
            provider.add(&entry.counts);
            by_day.entry(*date).or_default().add(&entry.counts);
            for (model, counts) in entry.by_model.iter().filter(|(model, _)| !is_synthetic_model(model)) {
                let name = display_model_name(model, false);
                by_month.entry((date.date().month(), key, name.clone())).or_default().add(counts);
                models.entry((key, name)).or_default().add(counts);
            }
            for (project, counts) in entry.by_project.iter().flatten().filter(|(p, _)| *p != NO_REMOTE_PROJECT) {
                projects.entry(project).or_default().add(counts);
            }
        }
        providers.push(Named { name: provider_label(key).to_owned(), provider: Some(key), amount: provider });
    }
    let last = *by_day.last_key_value()?.0;
    let from = Day::year_start(year);
    let to = if year < today.year() { Day::year_end(year) } else { last.max(today) };

    let mut busiest_day: Option<BusiestDay> = None;
    let mut weekdays = [0_u64; 7];
    let mut months: Vec<Month> = (1..=to.date().month())
        .map(|month| {
            let used = by_month.iter().filter(|((on, ..), _)| *on == month);
            let named = used.map(|((_, key, name), amount)| Named {
                name: name.clone(),
                provider: Some(*key),
                amount: *amount,
            });
            let model = ranked(named.collect()).into_iter().next();
            Month { month: format!("{year:04}-{month:02}"), amount: Amount::default(), model }
        })
        .collect();
    for (&date, &amount) in &by_day {
        if busiest_day.is_none_or(|best| amount.tokens > best.amount.tokens) {
            busiest_day = Some(BusiestDay { date, amount });
        }
        weekdays[usize::from(date.weekday().to_monday_zero_offset().unsigned_abs())] += amount.tokens;
        if let Some(month) = months.get_mut(usize::from(date.date().month().unsigned_abs()) - 1) {
            month.amount.merge(amount);
        }
    }
    let busiest_weekday = (0_i8..7)
        .rev()
        .max_by_key(|day| weekdays[usize::from(day.unsigned_abs())])
        .and_then(|day| Weekday::from_monday_zero_offset(day).ok())
        .map_or("", weekday_name);

    let previous_to = to.same_day_in_year(year - 1);
    let mut previous = Amount::default();
    for (date, entry) in known_days(data).flat_map(|(_, days)| days) {
        if date.year() == year - 1 && *date <= previous_to {
            previous.add(&entry.counts);
        }
    }

    let mut models =
        ranked(models.into_iter().map(|((key, name), amount)| Named { name, provider: Some(key), amount }).collect());
    models.truncate(TOP);
    let mut projects = ranked(
        projects.into_iter().map(|(name, amount)| Named { name: name.to_owned(), provider: None, amount }).collect(),
    );
    let project_count = projects.len();
    projects.truncate(TOP);
    Some(Wrapped {
        year,
        from,
        to,
        total,
        previous: (previous.tokens > 0).then_some(previous),
        active_days: by_day.len() as u64,
        calendar_days: from.inclusive_days_to(to),
        longest_streak: longest_run(by_day.keys().copied()),
        days: by_day.iter().map(|(day, amount)| (*day, amount.tokens)).collect(),
        weekdays,
        busiest_day: busiest_day?,
        busiest_weekday,
        months,
        providers: ranked(providers),
        models,
        project_count,
        projects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::types::{DayEntry, DayMap};

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    fn entry(model: &str, tokens: u64, cost: Option<f64>, project: &str) -> DayEntry {
        let counts = TokenCounts { input_tokens: tokens, cost_usd: cost, ..TokenCounts::default() };
        DayEntry {
            counts: counts.clone(),
            by_model: IndexMap::from([(model.to_owned(), counts.clone())]),
            by_project: Some(IndexMap::from([(project.to_owned(), counts)])),
            ..DayEntry::default()
        }
    }

    fn data() -> ProviderData {
        let days = |entries: Vec<(&str, DayEntry)>| entries.into_iter().map(|(d, e)| (day(d), e)).collect::<DayMap>();
        ProviderData::from([
            (
                "claude_code".to_owned(),
                days(vec![
                    ("2025-03-01", entry("claude-opus-4-8", 100, Some(1.0), "a/a")),
                    ("2025-12-31", entry("claude-opus-4-8", 900, Some(9.0), "a/a")),
                    ("2026-01-01", entry("claude-opus-4-8", 50, Some(0.5), "a/a")),
                    ("2026-03-02", entry("claude-opus-4-8", 100, Some(1.0), "a/b")),
                    ("2026-03-04", entry("(compacted)", 10, Some(0.1), NO_REMOTE_PROJECT)),
                ]),
            ),
            ("codex".to_owned(), days(vec![("2026-03-03", entry("gpt-5", 40, None, "a/b"))])),
            ("retired".to_owned(), days(vec![("2024-03-03", entry("x", 5000, None, "a/c"))])),
        ])
    }

    #[test]
    fn recaps_a_year_in_progress_against_the_same_days_of_the_last() {
        let recap = wrapped(&data(), 2026, day("2026-03-10")).unwrap();
        assert_eq!((recap.total.tokens, recap.total.cost_usd), (200, Some(1.6)));
        assert!(recap.total.has_unpriced_tokens);
        assert_eq!(recap.previous.map(|p| p.tokens), Some(100), "December 2025 is not reached yet");
        assert_eq!(recap.growth(), Some(1.0));
        assert_eq!((recap.active_days, recap.calendar_days, recap.longest_streak), (4, 69, 3));
        assert_eq!((recap.busiest_day.date, recap.busiest_weekday), (day("2026-03-02"), "Monday"));
        let months: Vec<_> = recap.months.iter().map(|m| (m.month.as_str(), m.amount.tokens)).collect();
        assert_eq!(months, [("2026-01", 50), ("2026-02", 0), ("2026-03", 150)]);
        let favourites: Vec<_> = recap.months.iter().map(|m| m.model.as_ref().map(|n| n.name.as_str())).collect();
        assert_eq!(favourites, [Some("Opus 4.8"), None, Some("Opus 4.8")]);
        assert_eq!((recap.weekdays, recap.days.len()), ([100, 40, 10, 50, 0, 0, 0], 4));
        let names = |items: &[Named]| items.iter().map(|i| (i.name.clone(), i.amount.tokens)).collect::<Vec<_>>();
        assert_eq!(names(&recap.models), [("Opus 4.8".to_owned(), 150), ("GPT-5".to_owned(), 40)]);
        assert_eq!(names(&recap.projects), [("a/b".to_owned(), 140), ("a/a".to_owned(), 50)]);
        assert_eq!(recap.project_count, 2);
        assert!(!serde_json::to_string(&recap.without_cost()).unwrap().contains("\"costUSD\":0"));
    }

    #[test]
    fn covers_a_whole_past_year_and_a_day_another_zone_has_already_reached() {
        let past = wrapped(&data(), 2025, day("2026-03-10")).unwrap();
        assert_eq!((past.to, past.calendar_days, past.months.len()), (day("2025-12-31"), 365, 12));
        assert_eq!(past.previous, None);
        let ahead = wrapped(&data(), 2026, day("2025-12-31")).unwrap();
        assert_eq!(ahead.to, day("2026-03-04"));
        assert_eq!(wrapped(&data(), 2024, day("2026-03-10")), None, "only a provider no report counts");
        assert_eq!(wrapped_years(&data()), [2026, 2025]);
    }
}
