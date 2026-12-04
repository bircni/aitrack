//! The pricing pack the `pricing` branch publishes, and the snapshot of it this crate bundles.

use std::cmp::Ordering;
use std::fmt;

use indexmap::IndexMap;
use serde_json::Value;

use crate::catalog::{Catalog, parse_compact_catalog};
use crate::supplement::{Override, Overrides, Supplement, parse_supplement};
use crate::timestamp;

/// Where the pack is published; each of [`PACK_FILES`] sits directly under it.
pub const PACK_URL: &str = "https://raw.githubusercontent.com/bircni/aitrack/pricing";

/// The files [`Pack::parse`] takes, in its argument order. `manifest.json` next to them carries
/// each one's SHA-256.
pub const PACK_FILES: [&str; 3] = ["supplement.json", "litellm.json", "models_dev.json"];

const LITELLM: &str = include_str!("../snapshot/litellm.json");
const MODELS_DEV: &str = include_str!("../snapshot/models_dev.json");

/// A pack file that is not valid JSON or fails validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackError {
    pub file: &'static str,
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid pricing pack file {}", self.file)
    }
}

impl std::error::Error for PackError {}

/// One generation of published rates.
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    #[doc(hidden)]
    pub supplement: Supplement,
    #[doc(hidden)]
    pub litellm: Catalog,
    #[doc(hidden)]
    pub models_dev: Catalog,
}

impl Pack {
    /// The bodies of [`PACK_FILES`] as downloaded.
    ///
    /// # Errors
    ///
    /// When a file is not valid JSON or fails validation; no rate of the pack is used then.
    pub fn parse(supplement: &[u8], litellm: &[u8], models_dev: &[u8]) -> Result<Self, PackError> {
        fn file<T>(file: &'static str, body: &[u8], parse: impl Fn(&Value) -> Option<T>) -> Result<T, PackError> {
            serde_json::from_slice(body).ok().and_then(|value| parse(&value)).ok_or(PackError { file })
        }
        Ok(Self {
            supplement: file(PACK_FILES[0], supplement, parse_supplement)?,
            litellm: file(PACK_FILES[1], litellm, parse_compact_catalog)?,
            models_dev: file(PACK_FILES[2], models_dev, parse_compact_catalog)?,
        })
    }
}

/// The `LiteLLM` and `models.dev` catalogs as they were when this crate was released.
#[expect(clippy::expect_used, reason = "the snapshot is compiled in and a test parses it")]
#[must_use]
pub fn bundled_catalogs() -> (Catalog, Catalog) {
    let parse = |text: &str| {
        serde_json::from_str(text).ok().and_then(|value| parse_compact_catalog(&value)).expect("a bundled catalog")
    };
    (parse(LITELLM), parse(MODELS_DEV))
}

fn merge_overrides<P: Clone>(
    local: &Overrides<P>,
    remote: &Overrides<P>,
    order: &impl Fn(&str, &str) -> Ordering,
) -> Overrides<P> {
    let mut merged = local.clone();
    for (model, entries) in remote {
        let mut by_cutoff: IndexMap<String, Override<P>> = IndexMap::new();
        for entry in local.get(model).into_iter().flatten().chain(entries) {
            by_cutoff.insert(entry.before.clone(), entry.clone());
        }
        let mut list: Vec<Override<P>> = by_cutoff.into_values().collect();
        list.sort_by(|a, b| order(&a.before, &b.before));
        merged.insert(model.clone(), list);
    }
    merged
}

/// Remote rules in order, with each bundled-only rule kept ahead of the next shared, possibly broader one.
fn merge_rules<T: Clone>(local: &[T], remote: &[T], key: impl Fn(&T) -> &str) -> Vec<T> {
    let mut merged: Vec<T> = remote.to_vec();
    let remote_keys: std::collections::HashSet<&str> = remote.iter().map(&key).collect();
    for (index, rule) in local.iter().enumerate() {
        if remote_keys.contains(key(rule)) {
            continue;
        }
        let next = local[index + 1..].iter().find(|entry| remote_keys.contains(key(entry)));
        let position = next.map_or(merged.len(), |next| {
            merged.iter().position(|entry| key(entry) == key(next)).unwrap_or(merged.len())
        });
        merged.insert(position, rule.clone());
    }
    merged
}

fn merge_maps<V: Clone>(local: &IndexMap<String, V>, remote: &IndexMap<String, V>) -> IndexMap<String, V> {
    let mut merged = local.clone();
    for (key, value) in remote {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

/// A newer remote supplement over the bundled one: pack build times do not guarantee every bundled
/// entry exists remotely. `order` sorts a model's override cutoffs.
#[must_use]
pub fn merge_supplement(local: &Supplement, remote: &Supplement, order: impl Fn(&str, &str) -> Ordering) -> Supplement {
    let newer = match (timestamp::parse(&remote.updated_at), timestamp::parse(&local.updated_at)) {
        (Some(remote_at), Some(local_at)) => remote_at > local_at,
        _ => false,
    };
    if !newer {
        return local.clone();
    }
    let mut merged = remote.clone();
    merged.claude.models = merge_maps(&local.claude.models, &remote.claude.models);
    merged.claude.overrides = merge_overrides(&local.claude.overrides, &remote.claude.overrides, &order);
    merged.claude.family_fallback = merge_maps(&local.claude.family_fallback, &remote.claude.family_fallback);
    merged.codex.current = merge_maps(&local.codex.current, &remote.codex.current);
    merged.codex.historical = merge_maps(&local.codex.historical, &remote.codex.historical);
    merged.codex.overrides = merge_overrides(&local.codex.overrides, &remote.codex.overrides, &order);
    merged.codex.family_fallback =
        merge_rules(&local.codex.family_fallback, &remote.codex.family_fallback, |rule| rule.pattern.as_str());
    merged
}
