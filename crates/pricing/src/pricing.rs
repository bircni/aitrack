use crate::catalog::{Catalog, ModelRates, find_catalog_rates};
use crate::model_id::{canonical_model_id, canonicalize_claude_model_id};
use crate::pack::{Pack, bundled_catalogs, merge_supplement};
use crate::supplement::{
    CACHE_READ_RATE_MULTIPLIER, ClaudePricing, CodexPricing, Overrides, Supplement, bundled_supplement,
};

/// One model's list price in USD per million tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    /// Input read from the provider's prompt cache; the input price where no source lists one.
    pub cached_input: f64,
}

/// First-party rates and their dated overrides, with the catalogs filling the gaps.
#[derive(Clone, Debug, PartialEq)]
pub struct Pricing {
    #[doc(hidden)]
    pub supplement: Supplement,
    #[doc(hidden)]
    pub primary: Catalog,
    #[doc(hidden)]
    pub secondary: Catalog,
}

fn pick_override<P: Copy>(overrides: &Overrides<P>, id: &str, usage_date: Option<&str>) -> Option<P> {
    let date = usage_date?;
    overrides.get(id)?.iter().find(|entry| date < entry.before.as_str()).map(|entry| entry.pricing)
}

impl Pricing {
    #[doc(hidden)]
    #[must_use]
    pub const fn new(supplement: Supplement, primary: Catalog, secondary: Catalog) -> Self {
        Self { supplement, primary, secondary }
    }

    /// The tables and the catalog snapshot compiled into this crate.
    #[must_use]
    pub fn bundled() -> Self {
        let (primary, secondary) = bundled_catalogs();
        Self::new(bundled_supplement(), primary, secondary)
    }

    /// A downloaded pack over the bundled tables, which win while they are the newer ones.
    #[must_use]
    pub fn from_pack(pack: Pack) -> Self {
        Self::new(merge_supplement(&bundled_supplement(), &pack.supplement, str::cmp), pack.litellm, pack.models_dev)
    }

    /// When the first-party rates were last changed.
    #[must_use]
    pub fn updated_at(&self) -> &str {
        &self.supplement.updated_at
    }

    /// `id` as the Claude table keys it; `usage_date` (`YYYY-MM-DD`) picks a rate that has since changed.
    #[doc(hidden)]
    #[must_use]
    pub fn lookup_claude(&self, id: &str, usage_date: Option<&str>) -> Option<ClaudePricing> {
        let claude = &self.supplement.claude;
        pick_override(&claude.overrides, id, usage_date).or_else(|| claude.models.get(id).copied())
    }

    #[doc(hidden)]
    #[must_use]
    pub fn claude_family_fallback(&self, family: &str) -> Option<ClaudePricing> {
        self.supplement.claude.family_fallback.get(family).copied()
    }

    /// `id` as the Codex table keys it; `usage_date` (`YYYY-MM-DD`) picks a rate that has since changed.
    #[doc(hidden)]
    #[must_use]
    pub fn lookup_codex(&self, id: &str, usage_date: Option<&str>) -> Option<CodexPricing> {
        let codex = &self.supplement.codex;
        pick_override(&codex.overrides, id, usage_date)
            .or_else(|| codex.current.get(id).copied())
            .or_else(|| codex.historical.get(id).copied())
    }

    /// The catalogs' rates for a model one of `providers` (catalog key prefixes) sells.
    #[doc(hidden)]
    #[must_use]
    pub fn catalog_rates(&self, id: &str, providers: &[&str]) -> Option<ModelRates> {
        find_catalog_rates(&self.primary, id, providers).or_else(|| find_catalog_rates(&self.secondary, id, providers))
    }

    /// Provider-qualified keys only: a bare catalog key names no seller.
    fn qualified_rates(&self, model: &str, providers: &[&str]) -> Option<Rates> {
        [&self.primary, &self.secondary]
            .into_iter()
            .find_map(|catalog| {
                providers.iter().find_map(|provider| catalog.entries.get(&format!("{provider}/{model}")).copied())
            })
            .map(Rates::from)
    }

    /// The list price of `model` at `provider`: `claude`, `codex`, `gemini`, `mistral`, or any
    /// other provider as the catalogs prefix its keys (`xai`).
    ///
    /// Claude and Codex ids are folded as aitrack folds them (release dates, effort labels);
    /// other ids are looked up as given, `-latest` aliases included. Only listed prices are
    /// returned: a model nothing lists is `None`, where aitrack guesses from its family.
    #[must_use]
    pub fn rates(&self, provider: &str, model: &str) -> Option<Rates> {
        self.lookup(provider, model, None)
    }

    /// [`Self::rates`] as they were on `date` (`YYYY-MM-DD`), for the Claude and Codex models
    /// whose past prices the tables record. No source lists a price change ahead of its day.
    #[must_use]
    pub fn rates_on(&self, provider: &str, model: &str, date: &str) -> Option<Rates> {
        self.lookup(provider, model, Some(date))
    }

    fn lookup(&self, provider: &str, model: &str, date: Option<&str>) -> Option<Rates> {
        match provider {
            "claude" | "claude_code" | "anthropic" => {
                let id = canonicalize_claude_model_id(model);
                let found = self
                    .lookup_claude(&id, date)
                    .or_else(|| self.catalog_rates(&id, &["anthropic"]).map(ClaudePricing::from))?;
                Some(Rates {
                    input: found.input_per_million,
                    output: found.output_per_million,
                    cached_input: found.cache_read_per_million,
                })
            }
            "codex" | "openai" => {
                let id = canonical_model_id(model);
                let table = self.lookup_codex(&id, date).map(|found| Rates {
                    input: found.input_per_million,
                    output: found.output_per_million,
                    cached_input: found
                        .cache_read_per_million
                        .unwrap_or(found.input_per_million * CACHE_READ_RATE_MULTIPLIER),
                });
                table.or_else(|| self.catalog_rates(&id, &["openai"]).map(Rates::from))
            }
            "gemini" | "google" => self.qualified_rates(model, &["gemini", "google"]),
            other => self.qualified_rates(model, &[other]),
        }
    }
}

impl From<ModelRates> for Rates {
    fn from(rates: ModelRates) -> Self {
        // An unlisted cache read arrives defaulted to a tenth of the input, which only some providers charge.
        let cached_input = if rates.cache_read_explicit { rates.cache_read } else { rates.input };
        Self { input: rates.input, output: rates.output, cached_input }
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::{Pricing, Rates};
    use crate::catalog::{Catalog, ModelRates};
    use crate::pack::Pack;

    #[test]
    fn prices_each_provider_offline_and_from_a_downloaded_pack() {
        let bundled = Pricing::bundled();
        assert_eq!(
            bundled.rates("claude", "claude-sonnet-4-5-20250929"),
            Some(Rates { input: 3.0, output: 15.0, cached_input: 0.3 })
        );
        assert_eq!(
            bundled.rates("codex", "gpt-5.1-codex-high"),
            Some(Rates { input: 1.25, output: 10.0, cached_input: 0.125 })
        );
        assert_eq!(bundled.rates("codex", "gpt-6.2-sol"), Some(Rates { input: 2.0, output: 10.0, cached_input: 0.1 }));
        for (provider, model) in
            [("mistral", "mistral-medium-latest"), ("mistral", "mistral-small-latest"), ("gemini", "gemini-2.5-pro")]
        {
            let rates = bundled.rates(provider, model).unwrap();
            assert!(rates.input > 0.0 && rates.output > rates.input && rates.cached_input < rates.input, "{model}");
        }
        assert_eq!(bundled.rates("mistral", "claude-sonnet-4-5"), None, "a bare key is not a Mistral price");

        let listed = ModelRates {
            input: 2.5,
            output: 10.0,
            cache_write: 2.5,
            cache_read: 1.25,
            cache_read_explicit: true,
            cache_write_explicit: false,
        };
        let unlisted = ModelRates { cache_read: 0.25, cache_read_explicit: false, ..listed };
        let entries = [("openai/gpt-listed".to_owned(), listed), ("mistral/m".to_owned(), unlisted)];
        let published = Pricing::new(bundled.supplement, Catalog { entries: entries.into() }, Catalog::default());
        assert_eq!(published.rates("openai", "gpt-listed").map(|rates| rates.cached_input), Some(1.25));
        assert_eq!(published.rates("mistral", "m").map(|rates| rates.cached_input), Some(2.5));
        let input = |rates: Option<Rates>| rates.map(|rates| rates.input);
        assert_eq!(input(published.rates("codex", "gpt-5.6-sol")), Some(5.0));
        assert_eq!(input(published.rates_on("codex", "gpt-5.6-sol", "2026-08-20")), Some(5.0));
        assert_eq!(input(published.rates_on("codex", "gpt-5.6-sol", "2026-11-21")), Some(4.0));

        let files: IndexMap<String, String> =
            serde_json::from_str(include_str!("../tests/fixtures/synthetic-pack.json")).unwrap();
        let body = |name: &str| files[name].as_bytes();
        let pack = Pack::parse(body("supplement.json"), body("litellm.json"), body("models_dev.json")).unwrap();
        assert_eq!(Pricing::from_pack(pack).updated_at(), "2099-01-01T00:00:00.000Z");
        let broken = Pack::parse(body("supplement.json"), b"{}", body("models_dev.json"));
        assert_eq!(broken.unwrap_err().to_string(), "invalid pricing pack file litellm.json");
    }
}
