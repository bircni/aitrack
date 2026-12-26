use std::path::{Component, Path, PathBuf};

use indexmap::IndexMap;
use serde::Serialize;

use crate::data::aggregate::{DateFilter, date_in_filter, has_unpriced_usage};
use crate::data::day_map::{add_token_counts, flag_unpriced};
use crate::data::project::{ALL_MODELS, UNATTRIBUTED_PROJECT};
use crate::data::sort::compare_by_cost_then_tokens;
use crate::data::types::{CountsByKey, DayEntry, DayMap, ProviderData, TokenCounts};
use crate::display::model_names::display_model_name;
use crate::providers::provider_label;
use crate::readers::paths::absolute;

/// What a project-scoped report covers: a remote's `owner/repo`, or a folder with no remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectSelector {
    Project(String),
    Dir(PathBuf),
}

impl ProjectSelector {
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Project(project) => project.clone(),
            Self::Dir(dir) => format!("{} (no remote)", dir.display()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectModelUsage {
    pub model: String,
    pub tokens: u64,
    pub cost_usd: f64,
    pub has_cost: bool,
    pub has_unpriced_tokens: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectProviderUsage {
    pub key: String,
    pub label: String,
    pub tokens: u64,
    #[serde(rename = "costUSD")]
    pub cost_usd: f64,
    pub has_cost: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_unpriced_tokens: bool,
    /// Less than the whole where days were synced without the split, or compacted.
    #[serde(skip)]
    pub models: Vec<ProjectModelUsage>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUsage {
    pub project: String,
    pub tokens: u64,
    #[serde(rename = "costUSD")]
    pub cost_usd: f64,
    pub has_cost: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_unpriced_tokens: bool,
    pub providers: Vec<ProjectProviderUsage>,
    /// The remainder of days that carry no, or only a partial, project split.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unattributed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ProjectBreakdown {
    pub projects: Vec<ProjectUsage>,
    /// Tokens synced before projects were recorded, and anything the split does not cover.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unattributed: Option<ProjectUsage>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Totals {
    tokens: u64,
    cost_usd: f64,
    has_cost: bool,
    has_unpriced_tokens: bool,
}

impl Totals {
    fn add(&mut self, counts: &TokenCounts) {
        self.tokens += counts.tokens();
        if let Some(cost) = counts.cost_usd {
            self.cost_usd += cost;
            self.has_cost = true;
        }
        if has_unpriced_usage(counts) {
            self.has_unpriced_tokens = true;
        }
    }
}

#[derive(Default)]
struct Accumulator {
    totals: Totals,
    providers: IndexMap<String, (Totals, IndexMap<String, Totals>)>,
}

fn accumulate(
    accumulators: &mut IndexMap<String, Accumulator>,
    project: &str,
    provider: &str,
    counts: &TokenCounts,
    models: Option<&CountsByKey>,
) {
    if counts.tokens() == 0 && counts.cost_usd.is_none() {
        return;
    }
    let accumulator = accumulators.entry(project.to_owned()).or_default();
    accumulator.totals.add(counts);
    let (totals, by_model) = accumulator.providers.entry(provider.to_owned()).or_default();
    totals.add(counts);
    for (model, counts) in models.into_iter().flatten() {
        by_model.entry(display_model_name(model, false)).or_default().add(counts);
    }
}

fn sort_by_cost_then_tokens<T>(items: &mut [T], key: impl Fn(&T) -> (f64, u64)) {
    items.sort_by(|a, b| {
        let ((a_cost, a_tokens), (b_cost, b_tokens)) = (key(a), key(b));
        compare_by_cost_then_tokens(a_cost, a_tokens, b_cost, b_tokens)
    });
}

fn model_rows(by_model: &IndexMap<String, Totals>) -> Vec<ProjectModelUsage> {
    let rows = by_model.iter().map(|(model, totals)| ProjectModelUsage {
        model: model.clone(),
        tokens: totals.tokens,
        cost_usd: totals.cost_usd,
        has_cost: totals.has_cost,
        has_unpriced_tokens: totals.has_unpriced_tokens,
    });
    let mut rows: Vec<_> = rows.collect();
    sort_by_cost_then_tokens(&mut rows, |row| (row.cost_usd, row.tokens));
    rows
}

fn to_usage(project: &str, accumulator: &Accumulator) -> ProjectUsage {
    let mut providers: Vec<ProjectProviderUsage> = accumulator
        .providers
        .iter()
        .map(|(key, (totals, by_model))| ProjectProviderUsage {
            key: key.clone(),
            label: provider_label(key).to_owned(),
            tokens: totals.tokens,
            cost_usd: totals.cost_usd,
            has_cost: totals.has_cost,
            has_unpriced_tokens: totals.has_unpriced_tokens,
            models: model_rows(by_model),
        })
        .collect();
    sort_by_cost_then_tokens(&mut providers, |p| (p.cost_usd, p.tokens));
    ProjectUsage {
        project: project.to_owned(),
        tokens: accumulator.totals.tokens,
        cost_usd: accumulator.totals.cost_usd,
        has_cost: accumulator.totals.has_cost,
        has_unpriced_tokens: accumulator.totals.has_unpriced_tokens,
        providers,
        unattributed: false,
    }
}

/// What the day's project split leaves unexplained, attributed to nobody.
fn remainder(day: &DayEntry, attributed: &TokenCounts) -> Option<TokenCounts> {
    let tokens = i128::from(day.counts.tokens()) - i128::from(attributed.tokens());
    if tokens <= 0 {
        return None;
    }
    Some(TokenCounts {
        input_tokens: u64::try_from(tokens).ok()?,
        cost_usd: day.counts.cost_usd.map(|cost| 0f64.max(cost - attributed.cost_usd.unwrap_or(0.0))),
        has_unpriced_tokens: (day.counts.has_unpriced_tokens == Some(true)
            && attributed.has_unpriced_tokens != Some(true))
        .then_some(true),
        ..TokenCounts::default()
    })
}

/// Usage per project. Each day's projects plus its remainder add up to the day's total, so these
/// rows always sum to the usage report.
#[must_use]
pub fn aggregate_projects(data: &ProviderData, filter: &DateFilter) -> ProjectBreakdown {
    let mut accumulators: IndexMap<String, Accumulator> = IndexMap::new();
    for (provider, days) in data {
        if crate::providers::provider(provider).is_none() {
            continue;
        }
        for (date, day) in days {
            if !date_in_filter(*date, filter) {
                continue;
            }
            let mut attributed = TokenCounts::default();
            for (project, counts) in day.by_project.iter().flatten() {
                accumulate(&mut accumulators, project, provider, counts, day.project_models.get(project));
                add_token_counts(&mut attributed, counts);
            }
            if let Some(rest) = remainder(day, &attributed) {
                accumulate(&mut accumulators, UNATTRIBUTED_PROJECT, provider, &flag_unpriced(&rest), None);
            }
        }
    }
    let unattributed = accumulators
        .shift_remove(UNATTRIBUTED_PROJECT)
        .map(|accumulator| ProjectUsage { unattributed: true, ..to_usage(UNATTRIBUTED_PROJECT, &accumulator) });
    let mut projects: Vec<ProjectUsage> = accumulators.iter().map(|(p, a)| to_usage(p, a)).collect();
    sort_by_cost_then_tokens(&mut projects, |p| (p.cost_usd, p.tokens));
    ProjectBreakdown { projects, unattributed }
}

/// `path.relative(dir, cwd)` stays inside `dir`.
fn dir_contains(dir: &Path, cwd: &Path) -> bool {
    let normal = |path: &Path| -> Vec<String> {
        absolute(path)
            .components()
            .filter(|c| !matches!(c, Component::RootDir))
            .map(|c| {
                let text = c.as_os_str().to_string_lossy().into_owned();
                if cfg!(windows) { text.to_lowercase() } else { text }
            })
            .collect()
    };
    let (dir, cwd) = (normal(dir), normal(cwd));
    cwd.len() >= dir.len() && cwd[..dir.len()] == dir[..]
}

fn slice_of(day: &DayEntry, selector: &ProjectSelector) -> Option<TokenCounts> {
    match selector {
        ProjectSelector::Project(project) => day.by_project.as_ref()?.get(project).cloned(),
        ProjectSelector::Dir(dir) => {
            let inside: Vec<&TokenCounts> = day
                .by_cwd
                .iter()
                .flatten()
                .filter(|(cwd, _)| dir_contains(dir, Path::new(cwd)))
                .map(|(_, c)| c)
                .collect();
            if inside.is_empty() {
                return None;
            }
            let mut sum = TokenCounts::default();
            for counts in inside {
                add_token_counts(&mut sum, counts);
            }
            Some(sum)
        }
    }
}

/// Each day reduced to one project's share, as a single model row since the split has no models.
#[must_use]
pub fn project_provider_data(data: &ProviderData, selector: &ProjectSelector) -> ProviderData {
    let mut scoped = ProviderData::new();
    for (provider, days) in data {
        if crate::providers::provider(provider).is_none() {
            continue;
        }
        let kept: DayMap = days
            .iter()
            .filter_map(|(date, day)| {
                let slice = slice_of(day, selector)?;
                let by_model = IndexMap::from([(ALL_MODELS.to_owned(), slice.clone())]);
                Some((*date, DayEntry { counts: slice, by_model, ..DayEntry::default() }))
            })
            .collect();
        if !kept.is_empty() {
            scoped.insert(provider.clone(), kept);
        }
    }
    scoped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::day_map::{Attribution, add_model_usage, get_or_create_day};
    use crate::data::local_data::build_machine_data;
    use crate::data::usage_data::{ZonedUsageSource, merge_usage_sources};
    use crate::day::Day;
    use crate::pricing::store::PricingStore;
    use crate::store::validate::{ValidationOptions, check_machine_file};

    #[test]
    fn splits_a_project_by_model_through_a_machine_file() {
        let mut days = DayMap::new();
        for (day, model, project, tokens) in [
            ("2026-03-01", "claude-opus-5", "a/a", 5),
            ("2026-03-02", "claude-opus-5", "a/a", 10),
            ("2026-03-02", "claude-sonnet-5", "a/a", 20),
            ("2026-03-02", "claude-sonnet-5", "a/b", 40),
        ] {
            let counts = TokenCounts { input_tokens: tokens, cost_usd: Some(1.0), ..TokenCounts::default() };
            let at = Attribution { project: project.to_owned(), cwd: None };
            add_model_usage(get_or_create_day(&mut days, Day::parse(day).unwrap()), model, &counts, Some(&at));
        }
        let maps = IndexMap::from([("claude_code".to_owned(), days)]);
        let file = build_machine_data("m", &maps, "UTC", jiff::Timestamp::UNIX_EPOCH, false);
        let mut json = serde_json::to_value(&file).unwrap();
        assert!(json["days"]["2026-03-01"]["claude_code"].get("projectModels").is_none(), "one model says it all");

        let split = |json: &serde_json::Value| {
            let machine = check_machine_file(json, "m.json", ValidationOptions::default()).machine.unwrap();
            let source = ZonedUsageSource {
                hostname: machine.hostname,
                timezone: machine.timezone,
                last_updated: machine.last_updated,
                current: true,
                tag: None,
                taggable: true,
                days: machine.days,
            };
            let data = merge_usage_sources(&PricingStore::bundled(), vec![source]).provider_data;
            let breakdown = aggregate_projects(&data, &DateFilter::default());
            let project = breakdown.projects.iter().find(|p| p.project == "a/a").unwrap();
            assert_eq!(project.tokens, 35);
            let models = project.providers[0].models.iter();
            models.map(|m| (m.model.clone(), m.tokens, m.cost_usd)).collect::<Vec<_>>()
        };
        assert_eq!(split(&json), [("Opus 5".to_owned(), 15, 2.0), ("Sonnet 5".to_owned(), 20, 1.0)]);
        json["days"]["2026-03-02"]["claude_code"]["projectModels"] = serde_json::json!({ "a/a": 1 });
        assert_eq!(split(&json), [("Opus 5".to_owned(), 5, 1.0)], "an unreadable split costs nothing else");
    }
}
