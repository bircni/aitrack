//! Per-model token prices in USD, without a network call.
//!
//! [`Pricing::bundled`] holds aitrack's first-party Claude and Codex tables and a snapshot of the
//! `LiteLLM` and `models.dev` catalogs. [`Pricing::from_pack`] lays a pack downloaded from
//! [`PACK_URL`] over them, so prices stay current; the caller does the download.
//!
//! ```
//! let pricing = aitrack_pricing::Pricing::bundled();
//! let rates = pricing.rates("claude", "claude-sonnet-4-5").expect("a bundled model");
//! let usd = (1200.0 * rates.input + 300.0 * rates.output) / 1_000_000.0;
//! assert!(usd > 0.0);
//! ```

pub mod catalog;
pub mod model_id;
mod pack;
mod pricing;
pub mod supplement;
pub mod timestamp;

pub use pack::{PACK_FILES, PACK_URL, Pack, PackError, merge_supplement};
pub use pricing::{Pricing, Rates};
