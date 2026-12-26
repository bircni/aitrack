use indexmap::IndexMap;

use crate::data::types::{DayMap, ProviderDay, TokenCounts};
use crate::day::Day;
use crate::store::validate::approximately_equal;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TokenTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
    pub has_cost: bool,
    /// Days with any tokens.
    pub days: u64,
}

#[must_use]
pub fn sum_day_map(days: &DayMap) -> TokenTotals {
    let mut totals = TokenTotals::default();
    for day in days.values() {
        if day.counts.input_tokens + day.counts.output_tokens > 0 {
            totals.days += 1;
        }
        totals.input_tokens += day.counts.input_tokens;
        totals.output_tokens += day.counts.output_tokens;
        if let Some(cost) = day.counts.cost_usd {
            totals.cost_usd += cost;
            totals.has_cost = true;
        }
    }
    totals
}

/// The known costs added up; `None` when there is none.
#[must_use]
pub fn summed_cost<'a>(counts: impl IntoIterator<Item = &'a TokenCounts>) -> Option<f64> {
    counts.into_iter().filter_map(|c| c.cost_usd).reduce(|sum, cost| sum + cost)
}

#[must_use]
pub fn has_unpriced_usage(counts: &TokenCounts) -> bool {
    counts.has_unpriced_tokens == Some(true)
        || (counts.input_tokens + counts.output_tokens > 0 && counts.cost_usd.is_none())
}

/// What a day's project costs are multiplied by when the day costs `total` rather than its stored total;
/// `None` when it has no cost at all. A project has no models to price from, so its cost follows the day's,
/// but only when the projects cover the whole day; otherwise each one's share is unknown.
#[must_use]
pub fn project_cost_share(day: &ProviderDay, total: Option<f64>) -> Option<f64> {
    let tokens = |counts: &TokenCounts| counts.input_tokens + counts.output_tokens;
    let covered = day.by_project.iter().flatten().map(|(_, counts)| tokens(counts)).sum::<u64>() == tokens(&day.totals);
    match (day.totals.cost_usd, total) {
        (Some(stored), Some(total)) if covered && stored > 0.0 && !approximately_equal(stored, total) => {
            Some(total / stored)
        }
        (Some(_), None) if covered => None,
        _ => Some(1.0),
    }
}

/// A day costs what its models do. An older file's total can also hold the cost of one that lost its rate.
pub fn settle_total_cost(day: &mut ProviderDay) {
    let cost = summed_cost(day.by_model.values());
    let settled = match (day.totals.cost_usd, cost) {
        (Some(total), Some(cost)) => approximately_equal(total, cost),
        (total, cost) => total.is_none() && cost.is_none(),
    };
    if !settled {
        let share = project_cost_share(day, cost);
        for counts in day.by_project.iter_mut().flatten().map(|(_, counts)| counts) {
            counts.cost_usd = counts.cost_usd.zip(share).map(|(cost, share)| cost * share);
        }
        day.totals.cost_usd = cost;
    }
    if cost.is_some() && day.by_model.values().any(has_unpriced_usage) {
        day.totals.has_unpriced_tokens = Some(true);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelAgg {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub has_cached: bool,
    pub cost_usd: f64,
    pub has_cost: bool,
    pub has_unpriced_tokens: bool,
    pub days: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DateFilter {
    pub start: Option<Day>,
    pub end: Option<Day>,
    pub year: Option<i16>,
}

#[must_use]
pub fn date_in_filter(date: Day, filter: &DateFilter) -> bool {
    filter.year.is_none_or(|y| date.year() == y)
        && filter.start.is_none_or(|s| date >= s)
        && filter.end.is_none_or(|e| date <= e)
}

/// Per-model sums over the days in `filter`, in first-seen order; rows with no tokens and no cost are skipped.
#[must_use]
pub fn aggregate_models(days: &DayMap, filter: &DateFilter) -> IndexMap<String, ModelAgg> {
    let mut by_model: IndexMap<String, ModelAgg> = IndexMap::new();
    for (date, day) in days {
        if !date_in_filter(*date, filter) {
            continue;
        }
        for (model, counts) in &day.by_model {
            if counts.input_tokens + counts.output_tokens == 0 && counts.cost_usd.is_none() {
                continue;
            }
            let agg = by_model.entry(model.clone()).or_default();
            agg.input_tokens += counts.input_tokens;
            agg.output_tokens += counts.output_tokens;
            if let Some(cached) = counts.cached_input_tokens {
                agg.cached_input_tokens += cached;
                agg.has_cached = true;
            }
            agg.days += 1;
            if has_unpriced_usage(counts) {
                agg.has_unpriced_tokens = true;
            }
            if let Some(cost) = counts.cost_usd {
                agg.cost_usd += cost;
                agg.has_cost = true;
            }
        }
    }
    by_model
}
