use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::day::Day;

/// What a machine writes its own file as. Version 1 has no `schemaVersion`; 3 added `machineTag`, and
/// a day's total cost is always the sum of its models'.
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

/// Token counts and their estimated cost. Optional fields are omitted, never written as `null`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenCounts {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Uncached input (Claude `input_tokens`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input_tokens: Option<u64>,
    /// Input that hit a cache, billed at the cache-read rate; older synced data lacks the split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    /// Cache writes at the 5-minute rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_input_tokens: Option<u64>,
    /// Claude 1-hour cache writes, billed at twice the base input rate.
    #[serde(rename = "cacheCreation1hInputTokens", default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_1h_input_tokens: Option<u64>,
    #[serde(rename = "costUSD", default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_unpriced_tokens: Option<bool>,
}

impl TokenCounts {
    #[must_use]
    pub const fn tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

/// Counts keyed by model, `owner/repo` or working directory, in the order they were first seen.
pub type CountsByKey = IndexMap<String, TokenCounts>;

/// Each project's usage per model: tokens and cost only, as nothing is priced from it.
pub type ModelsByProject = IndexMap<String, CountsByKey>;

/// One provider's usage on one day, in memory and in the parse cache.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DayEntry {
    pub counts: TokenCounts,
    pub by_model: CountsByKey,
    /// Usage per `owner/repo`; `None` when no message could be attributed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_project: Option<CountsByKey>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub project_models: ModelsByProject,
    /// Working directories of usage with no git remote; stays on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_cwd: Option<CountsByKey>,
}

/// A provider's usage by local calendar day.
pub type DayMap = IndexMap<Day, DayEntry>;

/// Day maps keyed by provider (`claude_code`, `codex`, or one another version wrote).
pub type ProviderData = IndexMap<String, DayMap>;

/// One provider's usage on one day, as a machine file stores it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDay {
    pub by_model: CountsByKey,
    pub totals: TokenCounts,
    /// Files synced before projects existed lack it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_project: Option<CountsByKey>,
    /// Only on a day with several of both; otherwise the split follows from the rest of the day.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub project_models: ModelsByProject,
    /// From this machine's logs only; stripped before a machine file reaches the repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_cwd: Option<CountsByKey>,
}

/// How the day keys in a machine file were bucketed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DayBucket {
    /// Reserved for a future normalization.
    Utc,
    /// Each machine's own calendar day, in the zone `timezone` names.
    #[default]
    Local,
}

/// A machine file's days: provider days by calendar day.
pub type MachineDays = IndexMap<Day, IndexMap<String, ProviderDay>>;

/// The label a user gave a machine, such as `work`. Clearing it is kept as a dated `None`, so that a
/// machine which has not seen it yet cannot bring the old name back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineTag {
    pub name: Option<String>,
    pub updated_at: Timestamp,
}

impl MachineTag {
    #[must_use]
    pub fn newest(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        a.into_iter().chain(b).max_by_key(|tag| tag.updated_at)
    }
}

/// `data/<machineId>.json` in the user's data repo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineFile {
    /// As read, so rewriting another machine's file does not lock out the older aitrack it still runs.
    pub schema_version: u32,
    pub hostname: String,
    /// IANA zone of the producing machine, or `unknown`.
    pub timezone: String,
    pub day_bucket: DayBucket,
    pub last_updated: String,
    /// Not `tag`, which the encryption envelope uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_tag: Option<MachineTag>,
    pub days: MachineDays,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn omits_missing_token_counts() {
        let text = r#"{"inputTokens":10,"outputTokens":2,"rawInputTokens":4,"cachedInputTokens":5,"cacheCreationInputTokens":1,"cacheCreation1hInputTokens":0,"costUSD":0.5,"hasUnpricedTokens":true}"#;
        assert_eq!(json::to_string(&serde_json::from_str::<TokenCounts>(text).unwrap()), text);
        let bare = TokenCounts { input_tokens: 1, ..TokenCounts::default() };
        assert_eq!(json::to_string(&bare), r#"{"inputTokens":1,"outputTokens":0}"#);
    }

    #[test]
    fn round_trips_a_machine_file_with_its_map_order() {
        let text = r#"{"schemaVersion":3,"hostname":"mb","timezone":"Europe/Berlin","dayBucket":"local","lastUpdated":"2026-03-08T10:00:00.000Z","machineTag":{"name":null,"updatedAt":"2026-03-08T10:00:00Z"},"days":{"2026-03-07":{"codex":{"byModel":{"gpt-5":{"inputTokens":1,"outputTokens":1},"gpt-4":{"inputTokens":2,"outputTokens":0}},"totals":{"inputTokens":3,"outputTokens":1,"costUSD":45000.0}}}}}"#;
        let file: MachineFile = serde_json::from_str(text).unwrap();
        assert_eq!(file.day_bucket, DayBucket::Local);
        assert_eq!(json::to_string(&file), text);
    }
}
