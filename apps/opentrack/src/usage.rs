//! Usage for opentrack, from the same report builder as `aitrack usage`, so the numbers match the CLI.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use aitrack_core::Core;
use aitrack_core::config::resolve_machine_id;
use aitrack_core::data::aggregate::has_unpriced_usage;
use aitrack_core::data::day_map::merge_all_day_maps;
use aitrack_core::data::local_data::build_machine_data;
use aitrack_core::data::project_usage::ProjectBreakdown;
use aitrack_core::data::trend::{
    MonthRun, Series, Trend, model_series, month_forecast, month_run, project_series, trend,
};
use aitrack_core::data::types::{DayMap, MachineFile};
use aitrack_core::data::usage_data::{ZonedUsageData, is_cloned, load_merged_provider_data, merge_usage_sources};
use aitrack_core::data::usage_periods::{PeriodArgs, UsagePeriod};
use aitrack_core::data::usage_report::{
    ReportContext, ReportOptions, UsageReport, build_project_breakdown, build_usage_report,
};
use aitrack_core::data::wrapped::{Wrapped, wrapped, wrapped_years};
use aitrack_core::day::Day;
use aitrack_core::git::pull;
use aitrack_core::pricing::model_pricing::ModelPricing;
use aitrack_core::providers::PROVIDERS;
use aitrack_core::sync::read_local_provider_maps;
use aitrack_core::time::Clock;
use jiff::Timestamp;

use crate::state::{
    DailyUsage, MachineUsage, ModelUsage, PeriodUsage, ProjectProviderEntry, ProjectUsageEntry, ProjectUsages,
    ProviderUsage, ProviderUsages, UsageSummary,
};

/// What the daily charts and the machine strips show.
const TREND_DAYS: i64 = 30;

/// The window's activity grid: every day of the past year in whole weeks.
pub const YEAR_WEEKS: u16 = 53;

pub const GIT_TIMEOUT: Duration = Duration::from_secs(60);

#[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
fn period_for(report: Option<&UsageReport>, key: &str) -> PeriodUsage {
    let Some(provider) = report.and_then(|r| r.providers.iter().find(|p| p.key == key)) else {
        return PeriodUsage::default();
    };
    PeriodUsage {
        tokens: provider.subtotal_tokens as f64,
        cost_usd: provider.subtotal_cost_usd,
        has_cost: provider.subtotal_has_cost,
        has_unpriced_tokens: provider.has_unpriced_tokens,
        models: provider
            .rows
            .iter()
            .map(|row| ModelUsage {
                model: row.model.clone(),
                tokens: row.tokens as f64,
                cost_usd: row.cost_usd,
                has_cost: row.has_cost,
                has_unpriced_tokens: row.has_unpriced_tokens,
            })
            .collect(),
    }
}

fn options(period: UsagePeriod) -> ReportOptions {
    ReportOptions { period, args: PeriodArgs::default(), project: None }
}

fn daily(days: &DayMap, dates: &[Day]) -> Vec<DailyUsage> {
    let on = |date: &Day| {
        let day = days.get(date);
        DailyUsage {
            date: date.to_string(),
            cost_usd: day.and_then(|d| d.counts.cost_usd).unwrap_or(0.0),
            has_unpriced_tokens: day.is_some_and(|d| has_unpriced_usage(&d.counts)),
        }
    };
    dates.iter().map(on).collect()
}

fn provider_usages(context: &ReportContext<'_>, loaded: &ZonedUsageData, dates: &[Day]) -> ProviderUsages {
    let report = |period| build_usage_report(context, loaded, &options(period)).ok();
    let [today, yesterday, week, month, all] =
        [UsagePeriod::Today, UsagePeriod::Yesterday, UsagePeriod::Week, UsagePeriod::Month, UsagePeriod::All]
            .map(report);
    let mut providers = ProviderUsages::new();
    for descriptor in &PROVIDERS {
        let key = descriptor.key;
        let Some(days) = loaded.provider_data.get(key) else { continue };
        providers.insert(
            key.to_owned(),
            ProviderUsage {
                today: period_for(today.as_ref(), key),
                yesterday: period_for(yesterday.as_ref(), key),
                last7_days: period_for(week.as_ref(), key),
                last30_days: period_for(month.as_ref(), key),
                all_time: period_for(all.as_ref(), key),
                daily: daily(days, dates),
            },
        );
    }
    providers
}

#[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
fn project_entries(breakdown: Option<ProjectBreakdown>) -> Vec<ProjectUsageEntry> {
    let Some(breakdown) = breakdown else { return Vec::new() };
    breakdown
        .projects
        .into_iter()
        .chain(breakdown.unattributed)
        .map(|project| ProjectUsageEntry {
            project: project.project,
            tokens: project.tokens as f64,
            cost_usd: project.cost_usd,
            has_cost: project.has_cost,
            has_unpriced_tokens: project.has_unpriced_tokens,
            providers: project
                .providers
                .into_iter()
                .map(|part| ProjectProviderEntry {
                    key: part.key,
                    label: part.label,
                    tokens: part.tokens as f64,
                    cost_usd: part.cost_usd,
                    has_cost: part.has_cost,
                    has_unpriced_tokens: part.has_unpriced_tokens,
                    models: part
                        .models
                        .into_iter()
                        .map(|row| ModelUsage {
                            model: row.model,
                            tokens: row.tokens as f64,
                            cost_usd: row.cost_usd,
                            has_cost: row.has_cost,
                            has_unpriced_tokens: row.has_unpriced_tokens,
                        })
                        .collect(),
                })
                .collect(),
            unattributed: project.unattributed,
        })
        .collect()
}

fn project_usages(context: &ReportContext<'_>, loaded: &ZonedUsageData) -> ProjectUsages {
    let breakdown = |period| project_entries(build_project_breakdown(context, loaded, &options(period)).ok());
    ProjectUsages {
        today: breakdown(UsagePeriod::Today),
        last7_days: breakdown(UsagePeriod::Week),
        last30_days: breakdown(UsagePeriod::Month),
        all_time: breakdown(UsagePeriod::All),
    }
}

/// The calendar month so far, as `aitrack usage thismonth` counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MonthUsage {
    /// The day it was counted up to.
    pub day: Option<Day>,
    pub spent: f64,
    /// None while there is too little usage to tell.
    pub forecast: Option<f64>,
    pub partial: bool,
}

/// A model as [`Series`] names it.
pub type ModelKey = (Option<&'static str>, String);

/// The days that say which models are used now, and how many of them count.
const LATELY: i64 = 30;
const LATELY_LEADERS: usize = 3;

/// The models with a colour of their own; a chart cannot tell many more apart.
pub const LEADERS: usize = 6;

/// What the trends page shows for one span.
pub struct Trends {
    pub trend: Trend,
    pub models: Vec<Series>,
    pub projects: Vec<Series>,
    pub leaders: Vec<ModelKey>,
    pub month: MonthUsage,
    pub run: MonthRun,
}

/// What a load read. The popup's own numbers are built from it at once, the rest when it is looked at.
pub struct LoadedUsage {
    pricing: Arc<ModelPricing>,
    clock: Clock,
    now: Timestamp,
    data: ZonedUsageData,
}

/// Which machines count, by their tag; tags are compared without their case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Tag(String),
    Untagged,
}

impl Scope {
    fn covers(&self, tag: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Tag(name) => tag.is_some_and(|tag| tag.to_lowercase() == name.to_lowercase()),
            Self::Untagged => tag.is_none(),
        }
    }
}

impl LoadedUsage {
    fn context(&self) -> ReportContext<'_> {
        ReportContext { pricing: &self.pricing, clock: &self.clock, now: self.now }
    }

    fn today(&self) -> Day {
        self.clock.local_day(self.now)
    }

    fn dates(&self, days: i64) -> Vec<Day> {
        (0..days).map(|index| self.today().shift(index - (days - 1))).collect()
    }

    /// What usage can be narrowed to, in the order it is offered; empty while no machine has a tag.
    pub fn scopes(&self) -> Vec<Scope> {
        let sources = &self.data.zoned_sources;
        let tags: BTreeMap<String, &String> =
            sources.iter().filter_map(|source| source.tag.as_ref()).map(|tag| (tag.to_lowercase(), tag)).collect();
        if tags.is_empty() {
            return Vec::new();
        }
        let untagged = sources.iter().any(|source| source.tag.is_none()).then_some(Scope::Untagged);
        let tags = tags.into_values().map(|tag| Scope::Tag(tag.clone()));
        std::iter::once(Scope::All).chain(tags).chain(untagged).collect()
    }

    pub fn scoped(&self, scope: &Scope) -> Self {
        let sources = self.data.zoned_sources.iter().filter(|source| scope.covers(source.tag.as_deref())).cloned();
        Self {
            pricing: Arc::clone(&self.pricing),
            clock: self.clock.clone(),
            now: self.now,
            data: merge_usage_sources(&self.pricing, sources.collect()),
        }
    }

    /// Cost per day over the past year, every provider summed.
    pub fn year(&self) -> Vec<DailyUsage> {
        daily(&merge_all_day_maps(self.data.provider_data.values()), &self.dates(i64::from(YEAR_WEEKS) * 7))
    }

    pub fn trends(&self, days: i64) -> Trends {
        let (data, today) = (&self.data.provider_data, self.today());
        let models = model_series(data, days, today);
        // Lately's leaders, then the year's: the same models keep their colours whatever the span.
        let lately = model_series(data, LATELY, today).into_iter().take(LATELY_LEADERS);
        let mut leaders: Vec<ModelKey> = Vec::new();
        for series in lately.chain(model_series(data, 364, today)).filter(|s| s.cost > 0.0) {
            let key = (series.provider, series.name);
            if leaders.len() < LEADERS && !leaders.contains(&key) {
                leaders.push(key);
            }
        }
        Trends {
            trend: trend(data, days, today),
            models,
            projects: project_series(data, days, today),
            leaders,
            month: self.month(),
            run: month_run(data, today),
        }
    }

    pub fn month(&self) -> MonthUsage {
        let report = build_usage_report(&self.context(), &self.data, &options(UsagePeriod::ThisMonth));
        let Ok(UsageReport { totals, .. }) = report else { return MonthUsage::default() };
        let today = self.today();
        let forecast = month_forecast(&self.data.provider_data, totals.cost_usd, today);
        MonthUsage { day: Some(today), spent: totals.cost_usd, forecast, partial: totals.has_unpriced_tokens }
    }

    pub fn summary(self) -> UsageSummary {
        let providers = provider_usages(&self.context(), &self.data, &self.dates(TREND_DAYS));
        UsageSummary { providers, month: Some(self.month()), loaded: Some(Arc::new(self)) }
    }

    pub fn projects(&self) -> ProjectUsages {
        project_usages(&self.context(), &self.data)
    }

    pub fn machines(&self) -> Vec<MachineUsage> {
        let (context, dates) = (self.context(), self.dates(TREND_DAYS));
        let machines = self.data.zoned_sources.iter().map(|source| MachineUsage {
            name: source.hostname.clone(),
            timezone: source.timezone.clone(),
            last_updated: source.last_updated.clone(),
            current: source.current,
            tag: source.tag.clone(),
            taggable: source.taggable,
            providers: provider_usages(&context, &merge_usage_sources(&self.pricing, vec![source.clone()]), &dates),
        });
        machines.collect()
    }

    /// A recap per year with usage, newest first.
    pub fn wrapped(&self) -> Vec<Wrapped> {
        let data = &self.data.provider_data;
        wrapped_years(data).into_iter().filter_map(|year| wrapped(data, year, self.today())).collect()
    }
}

impl std::fmt::Debug for LoadedUsage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedUsage").field("now", &self.now).finish_non_exhaustive()
    }
}

/// Two loads count as different whatever they read.
impl PartialEq for LoadedUsage {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageLoadOptions {
    /// Only enabled providers are read.
    pub providers: Vec<String>,
    pub pull: bool,
    /// This machine's logs as a sync just read them, so they are not parsed again.
    pub local_machine: Option<MachineFile>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageLoadResult {
    pub summary: Result<UsageSummary, String>,
    /// Why the pull failed; the local usage is still read.
    pub warning: Option<String>,
}

pub fn is_usage_not_configured(core: &Core) -> bool {
    core.try_load_config().is_none() || !is_cloned(core)
}

fn pull_synced(core: &Core) -> Result<(), String> {
    core.with_repo_lock(|guard| pull(core, guard, &guard.git().clone().with_timeout(Some(GIT_TIMEOUT))))
        .map_err(|error| format!("Could not pull synced data: {error}"))
}

fn load_summary(core: &Core, options: &UsageLoadOptions, pulled: impl FnOnce()) -> Result<UsageSummary, String> {
    let config = core.try_load_config();
    let machine_id = resolve_machine_id(config.as_ref()).map_err(str::to_owned)?;
    let local = options.local_machine.as_ref().map_or_else(
        || {
            read_local_provider_maps(core, None, Some(&options.providers))
                .map(|maps| build_machine_data(&machine_id, &maps, core.clock.zone_name(), core.clock.now(), false))
                .map_err(|error| error.to_string())
        },
        |machine| Ok(machine.clone()),
    );
    pulled();
    let local = local?;
    let pricing = core.pricing().current();
    let loaded = load_merged_provider_data(core, &pricing, &machine_id, Some(&local), Some(&options.providers));
    Ok(loaded.map_or_default(|loaded| {
        LoadedUsage { pricing, clock: core.clock.clone(), now: core.clock.now(), data: loaded.zoned }.summary()
    }))
}

/// Pulls while this machine's logs are parsed; only the synced files wait for it.
pub fn load_usage_summary(core: &Core, options: &UsageLoadOptions) -> UsageLoadResult {
    std::thread::scope(|scope| {
        let pulling = (options.pull && !is_usage_not_configured(core)).then(|| scope.spawn(|| pull_synced(core)));
        let pulling = std::cell::RefCell::new(pulling);
        let warning = std::cell::OnceCell::new();
        let settle = || {
            warning
                .get_or_init(|| pulling.borrow_mut().take().and_then(|handle| handle.join().unwrap_or(Ok(())).err()))
                .clone()
        };
        let summary = load_summary(core, options, || {
            settle();
        });
        UsageLoadResult { summary, warning: settle() }
    })
}

#[cfg(test)]
mod tests {
    use aitrack_core::data::types::{MachineDays, ProviderDay, TokenCounts};
    use aitrack_core::data::usage_data::ZonedUsageSource;
    use indexmap::IndexMap;

    use super::*;

    type Days<'a> = Vec<(&'a str, Vec<(&'a str, ProviderDay)>)>;

    fn counts(input: u64, output: u64, cost: f64) -> TokenCounts {
        TokenCounts { input_tokens: input, output_tokens: output, cost_usd: Some(cost), ..TokenCounts::default() }
    }

    fn day(input: u64, output: u64, cost: f64, model: &str) -> ProviderDay {
        ProviderDay {
            totals: counts(input, output, cost),
            by_model: IndexMap::from([(model.to_owned(), counts(input, output, cost))]),
            ..ProviderDay::default()
        }
    }

    fn source(name: &str, zone: &str, last_updated: &str, current: bool, data: Days<'_>) -> ZonedUsageSource {
        let mut days = MachineDays::new();
        for (key, entries) in data {
            for (date, entry) in entries {
                days.entry(Day::parse(date).unwrap()).or_default().insert(key.to_owned(), entry);
            }
        }
        ZonedUsageSource {
            hostname: name.into(),
            timezone: zone.into(),
            last_updated: last_updated.into(),
            current,
            tag: None,
            taggable: true,
            days,
        }
    }

    fn pricing() -> ModelPricing {
        aitrack_core::pricing::store::PricingStore::bundled()
    }

    /// One machine in the viewer's zone.
    fn summarize(data: Days<'_>, zone: &str, now: &str) -> UsageSummary {
        load(vec![source("laptop", zone, "", true, data)], zone, now)
    }

    fn load(sources: Vec<ZonedUsageSource>, zone: &str, now: &str) -> UsageSummary {
        let pricing = Arc::new(pricing());
        let data = merge_usage_sources(&pricing, sources);
        LoadedUsage { pricing, clock: Clock::in_zone(zone).unwrap(), now: now.parse().unwrap(), data }.summary()
    }

    fn loaded(summary: &UsageSummary) -> &LoadedUsage {
        summary.loaded.as_ref().unwrap()
    }

    #[test]
    fn marks_a_day_whose_cost_is_only_partly_priced() {
        let mut partial = day(10, 2, 1.0, "gpt-5");
        partial.by_model["gpt-5"].has_unpriced_tokens = Some(true);
        let data = vec![("codex", vec![("2026-06-15", partial), ("2026-06-14", day(10, 2, 1.0, "gpt-5"))])];
        let daily = &summarize(data, "UTC", "2026-06-15T12:00:00Z").providers["codex"].daily;
        assert_eq!(
            daily[28..],
            [
                DailyUsage { date: "2026-06-14".into(), cost_usd: 1.0, has_unpriced_tokens: false },
                DailyUsage { date: "2026-06-15".into(), cost_usd: 1.0, has_unpriced_tokens: true },
            ]
        );
    }

    #[test]
    fn builds_every_period_and_the_daily_series_empty_where_a_provider_has_nothing() {
        let sonnet = "claude-sonnet-4-6";
        let data = vec![
            (
                "claude_code",
                vec![
                    ("2026-06-15", day(100, 50, 1.5, sonnet)),
                    ("2026-06-14", day(10, 5, 0.25, sonnet)),
                    ("2026-04-16", day(20, 10, 0.5, sonnet)),
                ],
            ),
            ("codex", vec![("2026-06-12", day(1, 1, 0.0, "gpt-5"))]),
        ];
        let summary = summarize(data, "UTC", "2026-06-15T12:00:00Z");
        let claude = &summary.providers["claude_code"];
        assert_eq!(
            claude.today,
            PeriodUsage {
                tokens: 150.0,
                cost_usd: 1.5,
                has_cost: true,
                has_unpriced_tokens: false,
                models: vec![ModelUsage {
                    model: sonnet.into(),
                    tokens: 150.0,
                    cost_usd: 1.5,
                    has_cost: true,
                    has_unpriced_tokens: false
                }],
            }
        );
        let tokens = [&claude.yesterday, &claude.last7_days, &claude.last30_days, &claude.all_time].map(|p| p.tokens);
        assert_eq!(tokens, [15.0, 165.0, 165.0, 195.0]);
        assert_eq!(claude.daily.len(), 30);
        assert_eq!(claude.daily.last().unwrap().date, "2026-06-15");
        assert_eq!(summary.providers["codex"].today, PeriodUsage::default());
    }

    #[test]
    fn groups_usage_by_project_and_adds_the_remainder_up_to_the_provider_totals() {
        let mut attributed = day(100, 50, 1.5, "claude-sonnet-4-6");
        attributed.by_project = Some(IndexMap::from([("acme/widget".to_owned(), counts(90, 0, 1.0))]));
        let data = vec![(
            "claude_code",
            vec![("2026-06-15", attributed), ("2026-06-01", day(20, 10, 0.5, "claude-sonnet-4-6"))],
        )];
        let summary = summarize(data, "UTC", "2026-06-15T12:00:00Z");
        let projects = loaded(&summary).projects();
        let today: Vec<(&str, f64)> = projects.today.iter().map(|p| (p.project.as_str(), p.tokens)).collect();
        assert_eq!(today, [("acme/widget", 90.0), ("(unattributed)", 60.0)]);
        assert!(projects.today[1].unattributed);
        assert_eq!(projects.today[1].cost_usd, 0.5);
        assert_eq!(projects.last7_days, projects.today);
        let sum = |entries: &[ProjectUsageEntry]| entries.iter().map(|e| e.tokens).sum::<f64>();
        assert_eq!(sum(&projects.last30_days), summary.providers["claude_code"].last30_days.tokens);
        assert_eq!(sum(&projects.all_time), summary.providers["claude_code"].all_time.tokens);
    }

    #[test]
    fn splits_usage_per_machine() {
        let desk = vec![
            ("claude_code", vec![("2026-06-15", day(100, 50, 1.5, "claude-sonnet-4-6"))]),
            ("cursor", vec![("2026-06-15", day(5, 5, 0.5, "auto"))]),
        ];
        let laptop = vec![("codex", vec![("2026-06-14", day(10, 10, 0.2, "gpt-5"))])];
        let sources =
            vec![source("desk", "UTC", "2026-06-15T08:00:00Z", false, desk), source("laptop", "UTC", "", true, laptop)];
        let machines = loaded(&load(sources, "UTC", "2026-06-15T12:00:00Z")).machines();
        let (desk, laptop) = (&machines[0], &machines[1]);
        assert_eq!(
            (desk.name.as_str(), desk.current, desk.last_updated.as_str()),
            ("desk", false, "2026-06-15T08:00:00Z")
        );
        assert_eq!(
            (desk.providers["claude_code"].today.tokens, desk.providers["claude_code"].today.cost_usd),
            (150.0, 1.5)
        );
        assert_eq!(desk.providers.keys().collect::<Vec<_>>(), ["claude_code"], "an unknown provider is dropped");
        assert_eq!((laptop.name.as_str(), laptop.current), ("laptop", true));
        assert_eq!(laptop.providers["codex"].yesterday.tokens, 20.0);
        assert_eq!(laptop.providers["codex"].daily[28].cost_usd, 0.2);
    }

    #[test]
    fn narrows_usage_to_the_machines_with_a_tag() {
        let machine = |name: &str, tag: Option<&str>, cost: f64| ZonedUsageSource {
            tag: tag.map(str::to_owned),
            ..source(name, "UTC", "x", false, vec![("codex", vec![("2026-06-15", day(1, 1, cost, "gpt-5"))])])
        };
        let plain = load(vec![machine("a", None, 1.0)], "UTC", "2026-06-15T12:00:00Z").loaded.unwrap();
        assert!(plain.scopes().is_empty(), "nothing to choose from until a machine has a tag");
        let sources = vec![machine("a", Some("work"), 1.0), machine("b", Some("Work"), 2.0), machine("c", None, 4.0)];
        let loaded = load(sources, "UTC", "2026-06-15T12:00:00Z").loaded.unwrap();
        let costs: Vec<f64> = loaded
            .scopes()
            .iter()
            .map(|scope| loaded.scoped(scope).summary().providers["codex"].all_time.cost_usd)
            .collect();
        assert_eq!(costs, [7.0, 3.0, 4.0]);
        let gone = loaded.scoped(&Scope::Tag("home".into())).summary();
        assert!(gone.providers.is_empty(), "{gone:?}");
    }

    #[test]
    fn anchors_report_periods_and_chart_days_to_the_same_calendar_instant_in_extreme_zones() {
        for zone in ["Pacific/Kiritimati", "Pacific/Pago_Pago", "Asia/Kathmandu", "America/St_Johns"] {
            let now: Timestamp = "2026-01-01T00:15:00Z".parse().unwrap();
            let date = Clock::in_zone(zone).unwrap().local_day(now).to_string();
            let mut entry = day(10, 2, 1.0, "claude-sonnet-4-6");
            for counts in entry.by_model.values_mut() {
                counts.has_unpriced_tokens = Some(true);
            }
            let summary = summarize(vec![("claude_code", vec![(&date, entry)])], zone, "2026-01-01T00:15:00Z");
            let today = &summary.providers["claude_code"].today;
            assert_eq!((today.tokens, today.cost_usd, today.has_unpriced_tokens), (12.0, 1.0, true), "{zone}");
            let last = summary.providers["claude_code"].daily.last().unwrap();
            assert_eq!((last.date.as_str(), last.has_unpriced_tokens), (date.as_str(), true), "{zone}");
            let recaps: Vec<_> =
                loaded(&summary).wrapped().iter().map(|w| (w.to.to_string(), w.total.tokens)).collect();
            assert_eq!(recaps, [(date, 12)], "{zone}");
        }
    }
}
