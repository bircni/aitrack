//! The supplement types of `aitrack-pricing`, with the pattern check its validation leaves to the caller.

pub use aitrack_pricing::supplement::*;
use serde_json::Value;

/// A published supplement, validated as 4.x validates it before trusting a single rate.
#[must_use]
pub fn parse_supplement(value: &Value) -> Option<Supplement> {
    let supplement = aitrack_pricing::supplement::parse_supplement(value)?;
    supplement.codex.family_fallback.iter().all(|rule| compile_pattern(&rule.pattern).is_ok()).then_some(supplement)
}

/// JS `new RegExp(p, 'u')`, or `'iu'` after a `(?i)` prefix.
///
/// # Errors
///
/// When the pattern is not a valid regular expression.
pub fn compile_pattern(pattern: &str) -> Result<regex_lite::Regex, regex_lite::Error> {
    pattern.strip_prefix("(?i)").map_or_else(
        || regex_lite::Regex::new(pattern),
        |rest| regex_lite::RegexBuilder::new(rest).case_insensitive(true).build(),
    )
}
