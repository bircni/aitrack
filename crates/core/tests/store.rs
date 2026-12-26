//! Machine files: validation, the writer, merges, compaction and repricing against recordings.
#![expect(clippy::unwrap_used, reason = "fixture helpers: a broken fixture should fail the test outright")]

use std::path::Path;

use aitrack_core::data::compact::compact_days;
use aitrack_core::data::local_data::{
    build_machine_data, canonical_days, merge_persisted_days, outgoing_days, ratcheted_provider_days,
    rebucket_persisted_days,
};
use aitrack_core::data::types::{MachineDays, MachineFile};
use aitrack_core::day::Day;
use aitrack_core::pricing::ReaderPricing;
use aitrack_core::pricing::reprice::reprice_machine_days;
use aitrack_core::pricing::store::PricingStore;
use aitrack_core::readers::claude_scan::scan_claude_file;
use aitrack_core::readers::codex_scan::scan_codex_file;
use aitrack_core::readers::jsonl::CHUNK_BYTES;
use aitrack_core::readers::paths::list_unique_source_files;
use aitrack_core::readers::project::ProjectResolver;
use aitrack_core::readers::provider::{finish_claude_scan, finish_codex_scan, merge_claude_parsed, merge_codex_parsed};
use aitrack_core::store::validate::{Diagnostic, Failure, ValidationOptions, check_raw_machine_file};
use aitrack_core::time::Clock;
use indexmap::IndexMap;
use serde_json::{Value, json};

mod common;
use common::same;

fn expected() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store/expected.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn diagnostic(d: &Diagnostic) -> Value {
    match d {
        Diagnostic::FileSkipped { file, reason } => json!({"kind": "file-skipped", "filePath": file, "reason": reason}),
        Diagnostic::DayDropped { file, date, reason } => {
            json!({"kind": "day-dropped", "filePath": file, "date": date, "reason": reason})
        }
        Diagnostic::ProjectsDropped { file, date, provider, reason } => {
            json!({"kind": "projects-dropped", "filePath": file, "date": date, "providerKey": provider, "reason": reason})
        }
    }
}

#[test]
fn validation_matches_the_recording() {
    let expected = expected();
    for case in expected["validation"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let options = ValidationOptions { allow_inconsistent_cost_totals: case["allow"].as_bool().unwrap() };
        let check = check_raw_machine_file(
            case["raw"].as_str().unwrap(),
            &format!("data/{name}.json"),
            Some("test pass"),
            options,
        );
        same(&check.machine, &case["machine"], name);
        assert_eq!(
            Value::from(check.diagnostics.iter().map(diagnostic).collect::<Vec<_>>()),
            case["diagnostics"],
            "{name}"
        );
        let failure = check.failure.map(|f| match f {
            Failure::Corrupt => "corrupt",
            Failure::FutureSchema => "future-schema",
            Failure::Encrypted => "encrypted",
        });
        assert_eq!(json!(failure), case["failure"], "{name}");
        assert_eq!(json!(check.encrypted), case["encrypted"], "{name}");
    }
}

#[test]
fn version_3_totals_add_up_and_a_bad_tag_is_only_dropped() {
    let check = |version: u32, tag: &str| {
        let raw = format!(
            r#"{{"schemaVersion":{version},"hostname":"mb","lastUpdated":"x","machineTag":{tag},"days":{{"2026-03-07":{{"codex":{{
                "byModel":{{"no-rate":{{"inputTokens":1,"outputTokens":0}}}},
                "totals":{{"inputTokens":1,"outputTokens":0,"costUSD":9}}}}}}}}}}"#
        );
        check_raw_machine_file(&raw, "mb.json", None, ValidationOptions::default())
    };
    let old = check(2, r#"{"name":5}"#).machine.unwrap();
    assert_eq!((old.schema_version, old.machine_tag), (2, None));
    assert_eq!(canonical_days(&old.days)[0]["codex"].totals.cost_usd, None, "written back, no model has the cost");
    assert_eq!(check(3, "null").failure, Some(Failure::Corrupt));
    let tag = check(2, r#"{"name":" my\n work ","updatedAt":"2026-03-08T10:00:00Z"}"#).machine.unwrap().machine_tag;
    assert_eq!(tag.unwrap().name.as_deref(), Some("my work"));
}

struct NoRemotes;

impl ProjectResolver for NoRemotes {
    fn resolve(&self, _: &str) -> Option<String> {
        None
    }
}

#[test]
fn the_writer_builds_the_bytes_recorded() {
    let expected = expected();
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/readers/corpus");
    let clock = Clock::in_zone("UTC").unwrap();
    let bundled = PricingStore::bundled();
    let pricing = ReaderPricing { pricing: &bundled, fallbacks: None };
    let claude: Vec<_> = list_unique_source_files(&[corpus.join("claude")])
        .unwrap()
        .iter()
        .map(|f| finish_claude_scan(scan_claude_file(f, &clock, CHUNK_BYTES).unwrap(), &pricing, &NoRemotes))
        .collect();
    let codex: Vec<_> = list_unique_source_files(&[corpus.join("codex")])
        .unwrap()
        .iter()
        .map(|f| finish_codex_scan(&scan_codex_file(f, &clock, CHUNK_BYTES).unwrap(), &pricing, &NoRemotes))
        .collect();
    let maps = IndexMap::from([
        ("claude_code".to_owned(), merge_claude_parsed(&claude)),
        ("codex".to_owned(), merge_codex_parsed(&codex)),
    ]);
    let now = "2026-03-08T10:00:00Z".parse().unwrap();
    for (key, dirs) in [("plain", false), ("withDirs", true)] {
        let built = build_machine_data("mb", &maps, "UTC", now, dirs);
        same(&built, &expected["built"][key], key);
    }
}

fn days(value: &Value) -> MachineDays {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn merges_compaction_and_repricing_match_the_recording() {
    let expected = expected();
    let pricing = PricingStore::bundled();
    let today = Day::parse("2026-03-15").unwrap();
    for (i, case) in expected["merges"].as_array().unwrap().iter().enumerate() {
        let persisted: Option<MachineFile> = serde_json::from_value(case["persisted"].clone()).unwrap();
        let fresh: MachineFile = serde_json::from_value(case["fresh"].clone()).unwrap();
        let persisted_days = persisted.as_ref().map(|p| &p.days);
        same(&merge_persisted_days(persisted_days, &fresh.days), &case["merged"], &format!("case {i}: merged"));
        assert_eq!(
            json!(ratcheted_provider_days(persisted_days, &fresh.days)),
            case["ratcheted"],
            "case {i}: ratcheted"
        );
        if let Some(persisted) = &persisted {
            same(&rebucket_persisted_days(persisted, &fresh), &case["rebucketed"], &format!("case {i}: rebucketed"));
        }
        same(&canonical_days(&fresh.days), &case["canonical"], &format!("case {i}: canonical"));
        let after = case["compactAfter"].as_u64();
        same(
            &outgoing_days(&pricing, persisted_days, &fresh.days, after, today),
            &case["outgoing"],
            &format!("case {i}: outgoing"),
        );
        same(&compact_days(&pricing, &fresh.days, 5, today), &case["compacted"], &format!("case {i}: compacted"));
        let mut repriced = persisted.as_ref().map_or_else(|| fresh.days.clone(), |p| p.days.clone());
        let result = reprice_machine_days(&pricing, &mut repriced, None);
        same(&repriced, &case["repriced"], &format!("case {i}: repriced"));
        assert_eq!(
            json!({"isTouched": result.touched, "legacySkipped": result.legacy_skipped}),
            case["repriceResult"],
            "case {i}: reprice result"
        );
        let _ = days(&case["merged"]);
    }
}
