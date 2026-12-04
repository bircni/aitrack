use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use sha2::{Digest, Sha256};

use aitrack_pricing::Pricing;

use super::catalog::{Catalog, ModelRates};
use super::supplement::{ClaudePricing, CodexPricing, Supplement, compile_pattern};
use crate::Locked;

/// The rates of `aitrack-pricing`, with Codex family guesses and a fingerprint for the parse caches.
pub struct ModelPricing {
    rates: Pricing,
    codex_fallbacks: Vec<(regex_lite::Regex, CodexPricing)>,
    fingerprint: String,
    /// Readers price per message, so a model missing from the tables would rescan the catalogs each time.
    catalog_lookups: Mutex<HashMap<(&'static str, String), Option<ModelRates>>>,
}

impl std::ops::Deref for ModelPricing {
    type Target = Pricing;

    fn deref(&self) -> &Pricing {
        &self.rates
    }
}

impl From<Pricing> for ModelPricing {
    fn from(rates: Pricing) -> Self {
        let codex_fallbacks = rates
            .supplement
            .codex
            .family_fallback
            .iter()
            .filter_map(|rule| {
                let pricing = CodexPricing {
                    input_per_million: rule.input_per_million,
                    output_per_million: rule.output_per_million,
                };
                Some((compile_pattern(&rule.pattern).ok()?, pricing))
            })
            .collect();
        let fingerprint = fingerprint(&rates);
        Self { rates, codex_fallbacks, fingerprint, catalog_lookups: Mutex::default() }
    }
}

impl ModelPricing {
    #[must_use]
    pub fn new(supplement: Supplement, primary: Catalog, secondary: Catalog) -> Self {
        Pricing::new(supplement, primary, secondary).into()
    }

    /// Changes with any effective rate, but not with the daily pack timestamps.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn codex_family_fallback(&self, id: &str) -> Option<CodexPricing> {
        self.codex_fallbacks.iter().find(|(pattern, _)| pattern.is_match(id)).map(|(_, pricing)| *pricing)
    }

    fn cached_catalog_rates(&self, id: &str, provider: &'static str) -> Option<ModelRates> {
        let key = (provider, id.to_owned());
        if let Some(known) = self.catalog_lookups.locked().get(&key) {
            return *known;
        }
        let found = self.rates.catalog_rates(id, &[provider]);
        self.catalog_lookups.locked().insert(key, found);
        found
    }

    /// Claude rates from the catalogs when the supplement has no row.
    pub fn lookup_catalog_claude(&self, id: &str) -> Option<ClaudePricing> {
        self.cached_catalog_rates(id, "anthropic").map(ClaudePricing::from)
    }

    /// Codex rates from the catalogs when the supplement has no row.
    pub fn lookup_catalog_codex(&self, id: &str) -> Option<CodexPricing> {
        self.cached_catalog_rates(id, "openai").map(CodexPricing::from)
    }
}

/// SHA-256 of the effective rates as canonical JSON: every object's keys sorted.
fn fingerprint(pricing: &Pricing) -> String {
    fn canonical(value: Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut entries: Vec<(String, Value)> = map.into_iter().collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                Value::Object(entries.into_iter().map(|(k, v)| (k, canonical(v))).collect())
            }
            Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
            other @ (Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)) => other,
        }
    }
    let mut rates = pricing.supplement.clone();
    rates.updated_at.clear();
    rates.comment = None;
    let value = serde_json::json!([rates, pricing.primary.entries, pricing.secondary.entries]);
    let digest = Sha256::digest(canonical(value).to_string().as_bytes());
    crate::hex(&digest)
}
