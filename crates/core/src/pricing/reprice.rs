//! `recompute-costs`: price stored model-days again, keeping what cannot be repriced.

use super::cost::{FallbackCollector, PriceMode, resolve_model_cost};
use super::model_pricing::ModelPricing;
use crate::data::aggregate::{has_unpriced_usage, settle_total_cost};
use crate::data::compact::COMPACTED_MODEL;
use crate::data::types::{MachineDays, ProviderDay};
use crate::store::validate::approximately_equal;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepriceResult {
    /// Whether any stored cost was replaced.
    pub touched: bool,
    /// Claude model-days left alone because they predate the cache breakdown.
    pub legacy_skipped: usize,
}

/// Providers whose rows are written to git, in display order.
const SYNCED_PROVIDERS: [&str; 2] = ["claude_code", "codex"];

/// Recompute model and day costs, ignoring float noise from summed reader estimates.
fn reprice_provider_day(
    pricing: &ModelPricing,
    provider: &str,
    date: &str,
    day: &mut ProviderDay,
    fallbacks: Option<&FallbackCollector>,
) -> RepriceResult {
    let mut result = RepriceResult::default();
    for (model, counts) in &mut day.by_model {
        if model == COMPACTED_MODEL {
            continue; // The models are gone, so the stored cost cannot be repriced.
        }
        let Some(cost) =
            resolve_model_cost(pricing, provider, model, counts, Some(date), PriceMode::Recompute, fallbacks)
        else {
            if counts.cost_usd.is_some() && provider == "claude_code" {
                result.legacy_skipped += 1;
            }
            continue;
        };
        if counts.cost_usd.is_none_or(|stored| !approximately_equal(stored, cost))
            || counts.has_unpriced_tokens == Some(true)
        {
            counts.cost_usd = Some(cost);
            counts.has_unpriced_tokens = None;
            result.touched = true;
        }
    }
    let previous = day.totals.clone();
    if previous.has_unpriced_tokens == Some(true) && !day.by_model.values().any(has_unpriced_usage) {
        day.totals.has_unpriced_tokens = None;
    }
    settle_total_cost(day);
    result.touched |= day.totals != previous;
    result
}

/// Reprices every synced provider-day in a machine file, in place.
pub fn reprice_machine_days(
    pricing: &ModelPricing,
    days: &mut MachineDays,
    fallbacks: Option<&FallbackCollector>,
) -> RepriceResult {
    let mut total = RepriceResult::default();
    for (date, providers) in days.iter_mut() {
        let date = date.to_string();
        for provider in SYNCED_PROVIDERS {
            if let Some(day) = providers.get_mut(provider) {
                let result = reprice_provider_day(pricing, provider, &date, day, fallbacks);
                total.touched |= result.touched;
                total.legacy_skipped += result.legacy_skipped;
            }
        }
    }
    total
}
