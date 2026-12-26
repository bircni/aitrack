//! What the popup and cache.json see; cache.json depends on the shapes that can be read back.

use std::sync::Arc;

use aitrack_core::quota::{QuotaError, QuotaSnapshot};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::limit_history::LimitHistory;
use crate::usage::{LoadedUsage, MonthUsage, Scope};

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if passes a reference")]
const fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    pub model: String,
    pub tokens: f64,
    #[serde(rename = "costUSD")]
    pub cost_usd: f64,
    pub has_cost: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_unpriced_tokens: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodUsage {
    pub tokens: f64,
    #[serde(rename = "costUSD")]
    pub cost_usd: f64,
    pub has_cost: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_unpriced_tokens: bool,
    pub models: Vec<ModelUsage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyUsage {
    pub date: String,
    #[serde(rename = "costUSD")]
    pub cost_usd: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_unpriced_tokens: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub today: PeriodUsage,
    pub yesterday: PeriodUsage,
    pub last7_days: PeriodUsage,
    pub last30_days: PeriodUsage,
    pub all_time: PeriodUsage,
    pub daily: Vec<DailyUsage>,
}

pub type ProviderUsages = IndexMap<String, ProviderUsage>;

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectProviderEntry {
    pub key: String,
    pub label: String,
    pub tokens: f64,
    pub cost_usd: f64,
    pub has_cost: bool,
    pub has_unpriced_tokens: bool,
}

/// `project` is `owner/repo`, `(no remote)`, or `(unattributed)` for what no project explains.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectUsageEntry {
    pub project: String,
    pub tokens: f64,
    pub cost_usd: f64,
    pub has_cost: bool,
    pub has_unpriced_tokens: bool,
    pub providers: Vec<ProjectProviderEntry>,
    pub unattributed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectUsages {
    pub today: Vec<ProjectUsageEntry>,
    pub last7_days: Vec<ProjectUsageEntry>,
    pub last30_days: Vec<ProjectUsageEntry>,
    pub all_time: Vec<ProjectUsageEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MachineUsage {
    pub name: String,
    pub timezone: String,
    /// Empty until the machine first syncs.
    pub last_updated: String,
    /// The machine opentrack runs on.
    pub current: bool,
    pub tag: Option<String>,
    pub taggable: bool,
    pub providers: ProviderUsages,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub providers: ProviderUsages,
    /// None until the first load after a start.
    #[serde(skip)]
    pub loaded: Option<Arc<LoadedUsage>>,
    #[serde(skip)]
    pub month: Option<MonthUsage>,
    /// aitrack's `budget.monthlyUSD`.
    #[serde(skip)]
    pub budget: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderState {
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota_error: Option<QuotaError>,
    /// Epoch ms a provider-declared retry-after ends; a refresh cannot retry its limits before then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ProviderUsage>,
    pub refreshing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SyncOutcome {
    pub ok: bool,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub providers: Vec<ProviderState>,
    pub refreshing: bool,
    #[serde(skip)]
    pub loaded: Option<Arc<LoadedUsage>>,
    /// Of every machine, whatever the window is narrowed to, as the budget covers them all.
    #[serde(skip)]
    pub month: Option<MonthUsage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_error: Option<String>,
    #[serde(skip)]
    pub limits: Arc<LimitHistory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_updated_at: Option<String>,
    /// Oldest `quota.fetchedAt` of the enabled providers; `updatedAt` also moves on local usage reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota_updated_at: Option<String>,
    /// A usage load finished and found no tokens at all, rather than not having run or having failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_empty: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_error: Option<String>,
    /// The machine whose tag is being saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagging: Option<String>,
    /// The machine whose tag could not be saved, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_error: Option<(String, String)>,
    pub syncing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_result: Option<SyncOutcome>,
}

impl AppState {
    /// This state with every usage number built from the machines in `scope` alone.
    pub fn scoped(&self, scope: &Scope) -> Self {
        let mut state = self.clone();
        let Some(loaded) = &self.loaded else { return state };
        let mut summary = loaded.scoped(scope).summary();
        for provider in &mut state.providers {
            if let Some(usage) = &mut provider.usage {
                *usage = summary.providers.shift_remove(&provider.key).unwrap_or_default();
            }
        }
        state.loaded = summary.loaded;
        state
    }
}
