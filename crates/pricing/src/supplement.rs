//! First-party rates: the bundled tables, and the supplement the pricing branch publishes.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::ModelRates;
use crate::model_id::CLAUDE_FAMILIES;
use crate::timestamp::{self, iso_millis};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudePricing {
    pub input_per_million: f64,
    pub output_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_create_per_million: f64,
}

/// Cache reads bill at a tenth of the base input rate for every Codex model and most Claude ones.
pub const CACHE_READ_RATE_MULTIPLIER: f64 = 0.1;

impl From<ModelRates> for ClaudePricing {
    fn from(rates: ModelRates) -> Self {
        Self {
            input_per_million: rates.input,
            output_per_million: rates.output,
            cache_read_per_million: if rates.cache_read_explicit {
                rates.cache_read
            } else {
                rates.input * CACHE_READ_RATE_MULTIPLIER
            },
            cache_create_per_million: if rates.cache_write_explicit { rates.cache_write } else { rates.input * 1.25 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexPricing {
    pub input_per_million: f64,
    pub output_per_million: f64,
    /// Only where it is not [`CACHE_READ_RATE_MULTIPLIER`] of the input rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_per_million: Option<f64>,
}

impl From<ModelRates> for CodexPricing {
    fn from(rates: ModelRates) -> Self {
        // Feeds round a tenth differently in the last bit, which would change stored costs.
        let listed =
            rates.cache_read_explicit && (rates.cache_read - rates.input * CACHE_READ_RATE_MULTIPLIER).abs() > 1e-9;
        Self {
            input_per_million: rates.input,
            output_per_million: rates.output,
            cache_read_per_million: listed.then_some(rates.cache_read),
        }
    }
}

/// `pricing` applies to usage dates strictly before `before`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override<P> {
    pub before: String,
    pub pricing: P,
}

pub type Overrides<P> = IndexMap<String, Vec<Override<P>>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeSupplement {
    pub models: IndexMap<String, ClaudePricing>,
    pub overrides: Overrides<ClaudePricing>,
    pub family_fallback: IndexMap<String, ClaudePricing>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFallbackRule {
    #[serde(rename = "match")]
    pub pattern: String,
    pub input_per_million: f64,
    pub output_per_million: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexSupplement {
    pub current: IndexMap<String, CodexPricing>,
    pub historical: IndexMap<String, CodexPricing>,
    pub overrides: Overrides<CodexPricing>,
    pub family_fallback: Vec<CodexFallbackRule>,
}

/// Date overrides, historical Codex rows and the Claude cache multipliers catalogs get wrong, as
/// published on the `pricing` branch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Supplement {
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub claude: ClaudeSupplement,
    pub codex: CodexSupplement,
}

const CLAUDE_TABLE: &str = include_str!("../tables/claude.json");
const CODEX_TABLE: &str = include_str!("../tables/codex.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeTable {
    updated_at: String,
    #[serde(flatten)]
    rates: ClaudeSupplement,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexTable {
    updated_at: String,
    #[serde(flatten)]
    rates: CodexSupplement,
}

/// The supplement built from the bundled tables; its `updatedAt` is the newest table's.
#[must_use]
pub fn bundled_supplement() -> Supplement {
    let claude: ClaudeTable = bundled(CLAUDE_TABLE);
    let codex: CodexTable = bundled(CODEX_TABLE);
    let updated = bundled_date(&claude.updated_at).max(bundled_date(&codex.updated_at));
    Supplement {
        updated_at: iso_millis(updated),
        comment: Some("First-party pricing from tables/*.json. Catalogs supply additional models.".to_owned()),
        claude: claude.rates,
        codex: codex.rates,
    }
}

#[expect(clippy::expect_used, reason = "the tables are compiled in and a test parses each")]
fn bundled<T: serde::de::DeserializeOwned>(table: &str) -> T {
    serde_json::from_str(table).expect("a bundled pricing table parses")
}

#[expect(clippy::expect_used, reason = "the tables are compiled in and a test reads each date")]
fn bundled_date(updated: &str) -> jiff::Timestamp {
    let text = if updated.contains('T') { updated.to_owned() } else { format!("{updated}T00:00:00Z") };
    timestamp::parse(&text).expect("a bundled pricing table carries its date")
}

fn amount(value: Option<&Value>) -> bool {
    value.and_then(Value::as_f64).is_some_and(|x| x.is_finite() && x >= 0.0)
}

fn rates(value: Option<&Value>, fields: &[&str]) -> bool {
    value.and_then(Value::as_object).is_some_and(|row| fields.iter().all(|f| amount(row.get(*f))))
}

fn map(value: Option<&Value>, check: impl Fn(&Value) -> bool) -> bool {
    value.and_then(Value::as_object).is_some_and(|rows| rows.values().all(check))
}

fn is_timestamp(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|text| timestamp::parse(text).is_some())
}

fn overrides(value: Option<&Value>, fields: &[&str]) -> bool {
    map(value, |entries| {
        entries.as_array().is_some_and(|list| {
            list.iter().all(|entry| {
                entry.is_object() && is_timestamp(entry.get("before")) && rates(entry.get("pricing"), fields)
            })
        })
    })
}

const IO: &[&str] = &["inputPerMillion", "outputPerMillion"];

fn codex_row(row: &Value) -> bool {
    rates(Some(row), IO) && row.get("cacheReadPerMillion").is_none_or(|read| amount(Some(read)))
}

const CLAUDE: &[&str] = &["inputPerMillion", "outputPerMillion", "cacheReadPerMillion", "cacheCreatePerMillion"];

/// A published supplement, validated before a single rate is trusted. Whether each Codex
/// `familyFallback` pattern compiles is left to the caller.
#[must_use]
pub fn parse_supplement(value: &Value) -> Option<Supplement> {
    let (claude, codex) = (value.get("claude")?, value.get("codex")?);
    let fallback = claude.get("familyFallback");
    let valid = is_timestamp(value.get("updatedAt"))
        && claude.is_object()
        && codex.is_object()
        && map(claude.get("models"), |row| rates(Some(row), CLAUDE))
        && overrides(claude.get("overrides"), CLAUDE)
        && CLAUDE_FAMILIES.iter().all(|family| rates(fallback.and_then(|f| f.get(*family)), CLAUDE))
        && map(codex.get("current"), codex_row)
        && map(codex.get("historical"), codex_row)
        && overrides(codex.get("overrides"), IO)
        && codex.get("familyFallback").and_then(Value::as_array).is_some_and(|rules| {
            rules.iter().all(|rule| {
                rule.is_object() && rule.get("match").is_some_and(Value::is_string) && rates(Some(rule), IO)
            })
        });
    if !valid {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::bundled_supplement;

    #[test]
    fn every_bundled_table_parses_and_dates_the_supplement() {
        assert_eq!(bundled_supplement().updated_at, "2026-12-21T00:00:00.000Z");
    }
}
