use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use sha2::{Digest, Sha256};

use aitrack_pricing::Pricing;

use super::catalog::{Catalog, ModelRates};
use super::supplement::{ClaudePricing, CodexPricing, Supplement, compile_pattern};
use crate::Locked;
use crate::data::model_id::model_family_version;

/// The rates of `aitrack-pricing`, with Codex family guesses and a fingerprint for the parse caches.
pub struct ModelPricing {
    rates: Pricing,
    codex_fallbacks: Vec<(regex_lite::Regex, CodexPricing)>,
    fingerprint: String,
    /// Readers price per message, so a model missing from the tables would rescan the catalogs each time.
    catalog_lookups: Mutex<HashMap<(&'static str, String), Option<ModelRates>>>,
    siblings: Mutex<HashMap<String, Option<String>>>,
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
                    cache_read_per_million: None,
                };
                Some((compile_pattern(&rule.pattern).ok()?, pricing))
            })
            .collect();
        let fingerprint = fingerprint(&rates);
        Self { rates, codex_fallbacks, fingerprint, catalog_lookups: Mutex::default(), siblings: Mutex::default() }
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

    /// The newest Claude model of `id`'s family older than it: the best guess for one released since.
    pub fn older_claude_sibling(&self, id: &str) -> Option<String> {
        self.older_sibling(id, "claude-", "anthropic")
    }

    /// [`Self::older_claude_sibling`] for GPT ids.
    pub fn older_codex_sibling(&self, id: &str) -> Option<String> {
        self.older_sibling(id, "gpt-", "openai")
    }

    fn older_sibling(&self, id: &str, prefix: &str, provider: &'static str) -> Option<String> {
        if !id.starts_with(prefix) {
            return None;
        }
        if let Some(known) = self.siblings.locked().get(id) {
            return known.clone();
        }
        let found = self.find_older_sibling(id, prefix, provider);
        self.siblings.locked().insert(id.to_owned(), found.clone());
        found
    }

    fn find_older_sibling(&self, id: &str, prefix: &str, provider: &str) -> Option<String> {
        let (family, version) = model_family_version(id)?;
        let older = |key: &str| {
            key.starts_with(prefix)
                && model_family_version(key).is_some_and(|(other, listed)| {
                    // A bare `gpt-9` names no tier, so only its own generation says anything about it.
                    other == family && listed < version && (!family.is_empty() || listed.0 == version.0)
                })
        };
        let supplement = &self.rates.supplement;
        let codex = supplement.codex.current.keys().chain(supplement.codex.historical.keys());
        let tables = supplement.claude.models.keys().chain(codex).map(String::as_str).filter(|key| older(key));
        let catalogs = [&self.rates.primary, &self.rates.secondary]
            .into_iter()
            .flat_map(|catalog| catalog.entries.keys())
            .map(|key| key.strip_prefix(provider).and_then(|rest| rest.strip_prefix('/')).unwrap_or(key))
            .filter(|key| older(key) && self.rates.catalog_rates(key, &[provider]).is_some());
        tables.chain(catalogs).max_by_key(|key| model_family_version(key).map(|(_, listed)| listed)).map(str::to_owned)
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
