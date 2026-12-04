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
//!
//! Items hidden from these docs serve aitrack itself and can change in any release.

#[doc(hidden)]
pub mod catalog;
#[doc(hidden)]
pub mod model_id;
mod pack;
mod pricing;
#[doc(hidden)]
pub mod supplement;
#[doc(hidden)]
pub mod timestamp;

#[doc(hidden)]
pub use pack::merge_supplement;
pub use pack::{PACK_FILES, PACK_URL, Pack, PackError};
pub use pricing::{Pricing, Rates};
