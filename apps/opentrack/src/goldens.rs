//! The tray pixels, settings and cache.json normalization as recorded from 4.x.

use aitrack_core::time::Clock;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

use crate::cache::load_cached_state;
use crate::pace::Tone;
use crate::settings::{normalize_settings, settings_json};
use crate::tray_icon::{TrayAppearance, TrayBar, render_tray_icon};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bar {
    used_percent: f64,
    tone: Tone,
}

#[derive(Deserialize)]
struct TrayCase {
    size: u32,
    used: f64,
    tone: Tone,
    style: String,
    colored: bool,
    bars: Vec<Bar>,
    sha256: String,
}

#[derive(Deserialize)]
struct Case {
    input: Option<Value>,
    output: String,
}

#[derive(Deserialize)]
struct Expected {
    tray: Vec<TrayCase>,
    settings: Vec<Case>,
    cache: Vec<Case>,
}

impl<'de> Deserialize<'de> for Tone {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "neutral" => Ok(Self::Neutral),
            "calm" => Ok(Self::Calm),
            "warn" => Ok(Self::Warn),
            "crit" => Ok(Self::Crit),
            other => Err(serde::de::Error::custom(format!("unknown tone {other}"))),
        }
    }
}

fn expected() -> Expected {
    serde_json::from_str(include_str!("../tests/fixtures/expected.json")).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut output, byte| {
        write!(&mut output, "{byte:02x}").unwrap();
        output
    })
}

#[test]
fn renders_the_tray_icon_pixel_for_pixel() {
    let cases = expected().tray;
    let mismatched: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let appearance = TrayAppearance {
                style: case.style.clone(),
                colored: case.colored,
                bars: case.bars.iter().map(|b| TrayBar { used_percent: b.used_percent, tone: b.tone }).collect(),
            };
            let pixels = render_tray_icon(case.size, case.used, case.tone, &appearance);
            let digest = hex(&Sha256::digest(&pixels));
            (digest != case.sha256)
                .then(|| format!("{}px {} {}% {} bars", case.size, case.style, case.used, case.bars.len()))
        })
        .collect();
    assert!(cases.len() > 100);
    assert!(mismatched.is_empty(), "{mismatched:#?}");
}

#[test]
fn normalizes_settings_byte_for_byte() {
    for case in expected().settings {
        let input = case.input.unwrap_or(Value::Null);
        assert_eq!(settings_json(&normalize_settings(&input)), case.output, "{input}");
    }
}

/// 10.0 as 10, the way the recordings and the tests' literals write it.
pub fn whole_numbers(value: Value) -> Value {
    match value {
        #[expect(clippy::cast_possible_truncation, reason = "a whole number far inside i64")]
        Value::Number(n) => n.as_f64().filter(|x| x.fract() == 0.0).map_or(Value::Number(n), |x| (x as i64).into()),
        Value::Array(items) => items.into_iter().map(whole_numbers).collect(),
        Value::Object(fields) => fields.into_iter().map(|(key, value)| (key, whole_numbers(value))).collect(),
        other @ (Value::Null | Value::Bool(_) | Value::String(_)) => other,
    }
}

/// Compared as parsed JSON: the normalized cache is only ever read back, never diffed as text.
#[test]
fn normalizes_a_hand_edited_cache_as_recorded() {
    let clock = Clock::in_zone("UTC").unwrap();
    for case in expected().cache {
        let input = case.input.unwrap_or(Value::Null);
        let ours = whole_numbers(serde_json::to_value(load_cached_state(&clock, &input)).unwrap());
        assert_eq!(ours, whole_numbers(serde_json::from_str(&case.output).unwrap()), "{input}");
    }
}
