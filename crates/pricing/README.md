# aitrack-pricing

Per-model token prices in USD for Claude, OpenAI, Gemini, Mistral and other providers, as
[aitrack](https://github.com/bircni/aitrack) uses them. No network call and no HTTP client: the
crate bundles aitrack's first-party tables and a snapshot of the LiteLLM and models.dev catalogs.

```rust
let pricing = aitrack_pricing::Pricing::bundled();
if let Some(rates) = pricing.rates("mistral", "mistral-medium-latest") {
    // USD per million tokens
    let usd = (1200.0 * rates.input + 300.0 * rates.output) / 1_000_000.0;
}
```

`rates(provider, model)` takes `claude`, `codex` (or `openai`), `gemini`, `mistral`, or any other
provider as the catalogs prefix its keys (`xai`), and returns the input, output and cached-input
price per million tokens. An unlisted model is `None`. `rates_on(provider, model, date)` gives the
price on a past day for the Claude and Codex models whose earlier prices the tables record.

Prices outside the Claude and Codex tables are what the LiteLLM and models.dev catalogs list,
which can differ from a provider's own page. Where they list no cached-input price, `cached_input`
is the input price. Neither catalog lists a price change ahead of its day, so bundled prices are
those of the release; refresh the pack to follow changes.

## Staying current

aitrack publishes a pack every day. Download its three files with your own client, async or not,
and hand over the bodies:

```rust
use aitrack_pricing::{PACK_FILES, PACK_URL, Pack, Pricing};

// GET {PACK_URL}/{file} for each of PACK_FILES, in order
let pack = Pack::parse(&supplement, &litellm, &models_dev)?;
let pricing = Pricing::from_pack(pack);
```

A file that fails validation rejects the whole pack, so keep the previous `Pricing` then.
`manifest.json` next to the files lists each one's SHA-256 if you want to check the download.

Items hidden from the API docs serve aitrack itself and can change in any release.
