//! Keeps limits and usage fresh on a schedule, backs off on failures and raises alerts.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use aitrack_core::data::types::MachineFile;
use aitrack_core::providers::{PROVIDERS, provider_label};
use aitrack_core::quota::{QuotaError, QuotaErrorKind, QuotaResult, QuotaSnapshot};
use aitrack_core::time::{Clock, from_millis, iso_millis};
use indexmap::IndexMap;

use crate::alerts::{Alert, AlertRules, budget_alert, due_alerts, prune_fired};
use crate::cache::CachedState;
use crate::limit_history::LimitHistory;
use crate::pace::parse_ms;
use crate::settings::Settings;
use crate::state::{AppState, ProviderState, SyncOutcome};
use crate::usage::{UsageLoadOptions, UsageLoadResult};

pub const REFRESH_INTERVAL_MS: f64 = 5.0 * 60_000.0;
pub const PULL_INTERVAL_MS: f64 = 30.0 * 60_000.0;
pub const FAILURE_BACKOFF_MS: f64 = 60_000.0;

/// How long a failure waits before the next attempt; a retry-after can only lengthen it.
const fn retry_after_failure_ms(kind: QuotaErrorKind) -> f64 {
    match kind {
        QuotaErrorKind::Network
        | QuotaErrorKind::RateLimited
        | QuotaErrorKind::NoCredentials
        | QuotaErrorKind::Expired => FAILURE_BACKOFF_MS,
        QuotaErrorKind::Auth | QuotaErrorKind::InvalidResponse => REFRESH_INTERVAL_MS,
    }
}

/// What the service reaches outside itself for, so tests can stand in for each.
pub trait Deps: Send + Sync {
    fn fetch_quota(&self, provider: &str) -> QuotaResult;
    fn load_usage(&self, options: UsageLoadOptions) -> UsageLoadResult;
    /// Epoch ms.
    fn now(&self) -> f64;
    /// Asked for at each use, so a changed system zone is picked up without a restart.
    fn clock(&self) -> Clock;
    fn on_state(&self, state: Arc<AppState>);
    fn on_alert(&self, alert: &Alert);
    fn persist(&self, cache: &CachedState);
    fn persist_limits(&self, limits: &LimitHistory);
    /// Reads only `providers`' logs. The one-line outcome and the machine file it built.
    fn sync(&self, providers: &[String]) -> Result<(String, MachineFile), String>;
    /// Names `machine` in the data repo, or clears its name.
    fn set_tag(&self, machine: &str, name: Option<&str>) -> Result<(), String>;
    /// The monthly budget in aitrack's config.
    fn budget(&self) -> Option<f64>;
    /// Writes the monthly budget to aitrack's config, or clears it.
    fn set_budget(&self, monthly: Option<f64>) -> Result<(), String>;
    fn save_settings(&self, settings: &Settings) -> Result<(), String>;
    /// Settings the data repo changed, for the shell to show.
    fn on_settings(&self, settings: &Settings);
    /// Reconciles `settings` with the ones shared through the data repo; `push` shares newer local ones.
    fn sync_settings(&self, settings: &mut Settings, push: bool) -> Result<(), String>;
}

#[derive(Clone, Debug, Default)]
struct ProviderRuntime {
    refreshing: bool,
    next_attempt_at: f64,
    error: Option<QuotaError>,
}

impl ProviderRuntime {
    /// Whether the wait is one the provider stated, not our own backoff after a bare 429.
    fn declared_retry(&self) -> bool {
        self.error
            .as_ref()
            .is_some_and(|e| e.kind == QuotaErrorKind::RateLimited && e.retry_after_seconds.unwrap_or(0) > 0)
    }
}

/// A retry-after the provider stated binds even a click; our own backoff after a bare 429 does not.
fn declared_retry_pending(runtime: Option<&ProviderRuntime>, now: f64) -> bool {
    runtime.is_some_and(|runtime| runtime.declared_retry() && now < runtime.next_attempt_at)
}

fn providers_key(providers: &[String]) -> String {
    let mut sorted = providers.to_vec();
    sorted.sort();
    sorted.join(",")
}

fn iso(ms: f64) -> String {
    iso_millis(from_millis(ms).unwrap_or_default())
}

struct Inner {
    settings: Settings,
    cache: CachedState,
    runtime: IndexMap<String, ProviderRuntime>,
    usage_running: bool,
    next_usage_at: f64,
    /// Sorted providers the last usage load read; a change makes usage due so a re-enabled one shows.
    usage_providers: Option<String>,
    /// The providers the last load that finished covered, which is what usage can be called empty for.
    usage_loaded_for: Option<String>,
    next_pull_at: f64,
    usage_error: Option<String>,
    tagging: Option<String>,
    tag_error: Option<(String, String)>,
    budget_error: Option<String>,
    /// Read again after each usage load.
    budget: Option<f64>,
    limits: Arc<LimitHistory>,
    /// The history changed since it was last written.
    limits_changed: bool,
    syncing: bool,
    sync_result: Option<SyncOutcome>,
}

impl Inner {
    fn enabled_providers(&self) -> Vec<String> {
        self.settings.enabled_providers()
    }
}

pub struct QuotaService<D: Deps> {
    deps: D,
    inner: Mutex<Inner>,
    /// Signalled when a usage load ends, for a sync waiting to start its own.
    usage_done: Condvar,
    /// States go out in the order they were taken, whichever thread finished last.
    emitting: Mutex<()>,
}

impl<D: Deps> QuotaService<D> {
    pub fn new(deps: D, settings: Settings, cache: Option<CachedState>, limits: LimitHistory) -> Self {
        let cache = cache.unwrap_or_default();
        let now = deps.now();
        let mut runtime = IndexMap::new();
        for descriptor in &PROVIDERS {
            let Some(&until) = cache.rate_limited_until.get(descriptor.key) else { continue };
            if until <= now {
                continue;
            }
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a deadline already past gives 0 as `as` saturates; waits are minutes long"
            )]
            let retry_after_seconds = ((until - now) / 1000.0).ceil() as u64;
            let error = QuotaError {
                retry_after_seconds: Some(retry_after_seconds),
                ..QuotaError::new(QuotaErrorKind::RateLimited, "Rate limited; retrying later")
            };
            runtime.insert(
                descriptor.key.to_owned(),
                ProviderRuntime { refreshing: false, next_attempt_at: until, error: Some(error) },
            );
        }
        let inner = Inner {
            settings,
            cache,
            runtime,
            usage_running: false,
            next_usage_at: 0.0,
            usage_providers: None,
            usage_loaded_for: None,
            next_pull_at: 0.0,
            usage_error: None,
            tagging: None,
            tag_error: None,
            budget_error: None,
            budget: None,
            limits: Arc::new(limits),
            limits_changed: false,
            syncing: false,
            sync_result: None,
        };
        Self { deps, inner: Mutex::new(inner), usage_done: Condvar::new(), emitting: Mutex::new(()) }
    }

    pub const fn deps(&self) -> &D {
        &self.deps
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// Saves what the user changed; the normalized settings come back.
    pub fn save_settings(&self, settings: Settings) -> Result<Settings, String> {
        let now = from_millis(self.deps.now()).unwrap_or_default();
        let settings = {
            let mut inner = self.lock();
            let settings = settings.normalized().dated(&inner.settings, now);
            self.deps.save_settings(&settings)?;
            if !settings.pull_synced_data {
                inner.cache.pull_error = None;
            }
            if settings.sync && !inner.settings.sync {
                // The repo's settings are wanted now, not at the next scheduled pull.
                inner.next_pull_at = 0.0;
                inner.next_usage_at = 0.0;
            }
            inner.settings = settings.clone();
            settings
        };
        self.emit();
        Ok(settings)
    }

    /// Takes the data repo's shared settings when they are newer; `push` shares this machine's newer ones.
    fn sync_settings(&self, push: bool) -> Result<(), String> {
        let before = self.settings();
        if !before.sync {
            return Ok(());
        }
        let mut after = before.clone();
        let result = self.deps.sync_settings(&mut after, push);
        if after == before {
            return result;
        }
        {
            let mut inner = self.lock();
            // A save that landed meanwhile is this machine's newer word; the next pull compares again.
            if inner.settings != before {
                return result;
            }
            self.deps.save_settings(&after)?;
            inner.settings = after.clone();
        }
        self.deps.on_settings(&after);
        self.emit();
        result
    }

    pub fn state(&self) -> AppState {
        let inner = self.lock();
        self.state_of(&inner)
    }

    fn state_of(&self, inner: &Inner) -> AppState {
        let now = self.deps.now();
        let providers: Vec<ProviderState> = inner
            .enabled_providers()
            .into_iter()
            .map(|key| {
                let runtime = inner.runtime.get(&key);
                ProviderState {
                    label: provider_label(&key).to_owned(),
                    quota: inner.cache.quotas.get(&key).cloned(),
                    quota_error: runtime.and_then(|r| r.error.clone()),
                    retry_at: declared_retry_pending(runtime, now)
                        .then(|| runtime.map(|r| r.next_attempt_at))
                        .flatten(),
                    usage: inner.cache.usage.as_ref().and_then(|u| u.providers.get(&key)).cloned(),
                    refreshing: runtime.is_some_and(|r| r.refreshing),
                    key,
                }
            })
            .collect();
        let mut fetched: Vec<String> =
            providers.iter().filter_map(|p| p.quota.as_ref()).map(|q| q.fetched_at.clone()).collect();
        let clock = self.deps.clock();
        fetched
            .sort_by(|a, b| parse_ms(&clock, a).partial_cmp(&parse_ms(&clock, b)).unwrap_or(std::cmp::Ordering::Equal));
        let keys: Vec<String> = providers.iter().map(|p| p.key.clone()).collect();
        let usage_empty = inner.cache.usage.is_some()
            && inner.usage_error.is_none()
            && Some(providers_key(&keys)) == inner.usage_loaded_for
            && providers.iter().all(|p| p.usage.as_ref().map_or(0.0, |u| u.all_time.tokens) == 0.0);
        let usage = inner.cache.usage.as_ref();
        AppState {
            refreshing: inner.usage_running || providers.iter().any(|p| p.refreshing),
            providers,
            loaded: usage.and_then(|u| u.loaded.clone()),
            month: usage.and_then(|u| u.month),
            budget: inner.budget,
            budget_error: inner.budget_error.clone(),
            limits: Arc::clone(&inner.limits),
            usage_error: inner.usage_error.clone(),
            updated_at: inner.cache.updated_at.clone(),
            usage_updated_at: inner.cache.usage_updated_at.clone(),
            quota_updated_at: fetched.into_iter().next(),
            usage_empty: usage_empty.then_some(true),
            pull_error: inner.cache.pull_error.clone().filter(|_| inner.settings.pull_synced_data),
            tagging: inner.tagging.clone(),
            tag_error: inner.tag_error.clone(),
            syncing: inner.syncing,
            sync_result: inner.sync_result.clone(),
        }
    }

    /// Waits for a running load to end and marks the next one running, so no scheduled one slips in before it.
    fn claim_usage(&self) -> Vec<String> {
        let mut inner = self.lock();
        while inner.usage_running {
            inner = self.usage_done.wait(inner).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        inner.usage_running = true;
        inner.enabled_providers()
    }

    /// Tags a machine, then reloads: a tag that could not be pushed still counts here.
    pub fn set_tag(&self, machine: &str, name: Option<&str>) {
        {
            let mut inner = self.lock();
            if inner.tagging.is_some() {
                return;
            }
            inner.tagging = Some(machine.to_owned());
            inner.tag_error = None;
        }
        self.emit();
        let error = self.deps.set_tag(machine, name).err();
        let providers = self.claim_usage();
        self.run_usage(false, providers, None);
        {
            let mut inner = self.lock();
            inner.tagging = None;
            inner.tag_error = error.map(|error| (machine.to_owned(), error));
        }
        self.persist();
    }

    pub fn set_budget(&self, monthly: Option<f64>) {
        {
            let mut inner = self.lock(); // Held while it is written, so a load ending now cannot read the old one.
            let saved = self.deps.set_budget(monthly);
            if saved.is_ok() {
                inner.budget = monthly;
            }
            inner.budget_error = saved.err();
        }
        self.alert_budget();
        self.persist();
    }

    fn alert_budget(&self) {
        let alert = {
            let mut inner = self.lock();
            let Inner { cache, settings, budget, .. } = &mut *inner;
            let known = cache.usage.as_ref().and_then(|usage| usage.month.zip(*budget));
            let known = known.filter(|_| settings.notifications && settings.alert_budget);
            let alert = known.and_then(|(month, budget)| {
                budget_alert(&self.deps.clock(), &month, budget, &cache.fired, self.deps.now())
            });
            if let Some(alert) = &alert {
                cache.fired.insert(alert.key.clone(), alert.resets_at.clone());
            }
            drop(inner);
            alert
        };
        if let Some(alert) = &alert {
            self.deps.on_alert(alert);
        }
    }

    /// Push this machine's usage like `aitrack sync`, but of the enabled providers only, then reload
    /// so the totals include it.
    pub fn sync(&self) {
        let enabled = {
            let mut inner = self.lock();
            if inner.syncing {
                return;
            }
            inner.syncing = true;
            inner.enabled_providers()
        };
        self.emit();
        let local_machine = match self.deps.sync(&enabled) {
            Ok((message, machine)) => {
                let outcome = match self.sync_settings(true) {
                    Ok(()) => SyncOutcome { ok: true, message },
                    Err(error) => {
                        let message = format!("Usage was synced, but the settings were not: {error}");
                        SyncOutcome { ok: false, message }
                    }
                };
                let now = self.deps.now();
                let mut inner = self.lock();
                inner.sync_result = Some(outcome);
                inner.next_pull_at = now + PULL_INTERVAL_MS;
                inner.cache.pull_error = None;
                drop(inner);
                Some(machine)
            }
            Err(message) => {
                self.lock().sync_result = Some(SyncOutcome { ok: false, message });
                None
            }
        };
        let providers = self.claim_usage();
        std::thread::scope(|scope| {
            scope.spawn(|| self.refresh(false));
            self.run_usage(false, providers, local_machine);
        });
        self.lock().syncing = false;
        self.persist();
    }

    /// Refresh whatever is due. `force` (a user click) skips the schedule but still honours a
    /// retry-after the provider stated, which it would only extend.
    pub fn refresh(&self, force: bool) {
        let now = self.deps.now();
        let (due, usage) = {
            let mut inner = self.lock();
            let providers = inner.enabled_providers();
            let due: Vec<String> = providers
                .iter()
                .filter(|key| {
                    let runtime = inner.runtime.get(*key);
                    if runtime.is_some_and(|r| r.refreshing) || declared_retry_pending(runtime, now) {
                        return false;
                    }
                    force || now >= runtime.map_or(0.0, |r| r.next_attempt_at)
                })
                .cloned()
                .collect();
            let usage_due = !inner.usage_running
                && !inner.syncing
                && (force || now >= inner.next_usage_at || Some(providers_key(&providers)) != inner.usage_providers);
            if due.is_empty() && !usage_due {
                return;
            }
            for key in &due {
                inner.runtime.entry(key.clone()).or_default().refreshing = true;
            }
            if usage_due {
                inner.usage_running = true;
            }
            drop(inner);
            (due, usage_due.then_some(providers))
        };
        std::thread::scope(|scope| {
            for key in &due {
                scope.spawn(move || self.refresh_quota(key));
            }
            if let Some(providers) = usage {
                scope.spawn(move || self.run_usage(force, providers, None));
            }
            self.emit();
        });
        self.persist();
    }

    fn persist(&self) {
        let (cache, limits) = {
            let mut inner = self.lock();
            let now = self.deps.now();
            inner.cache.fired = prune_fired(&self.deps.clock(), &inner.cache.fired, now);
            let limited: IndexMap<String, f64> = inner
                .runtime
                .iter()
                .filter(|(_, r)| r.declared_retry())
                .map(|(key, r)| (key.clone(), r.next_attempt_at))
                .collect();
            inner.cache.rate_limited_until = limited;
            let limits = std::mem::take(&mut inner.limits_changed).then(|| Arc::clone(&inner.limits));
            (inner.cache.clone(), limits)
        };
        self.deps.persist(&cache);
        if let Some(limits) = limits {
            self.deps.persist_limits(&limits);
        }
        self.emit();
    }

    fn refresh_quota(&self, key: &str) {
        let result = self.deps.fetch_quota(key);
        let now = self.deps.now();
        let alerts = {
            let mut inner = self.lock();
            let Inner { runtime, cache, settings, limits, limits_changed, .. } = &mut *inner;
            let runtime = runtime.entry(key.to_owned()).or_default();
            runtime.refreshing = false;
            let alerts = match result {
                Ok(snapshot) => {
                    runtime.error = None;
                    runtime.next_attempt_at = now + REFRESH_INTERVAL_MS;
                    cache.updated_at = Some(iso(now));
                    let mut history = (**limits).clone();
                    history.record(&self.deps.clock(), &snapshot, now);
                    if history != **limits {
                        *limits = Arc::new(history);
                        *limits_changed = true;
                    }
                    let alerts = if settings.notifications {
                        self.alerts_for(key, &snapshot, settings.alert_rules(), cache, now)
                    } else {
                        vec![]
                    };
                    cache.quotas.insert(key.to_owned(), snapshot);
                    alerts
                }
                Err(error) => {
                    #[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
                    let declared = error.retry_after_seconds.unwrap_or(0) as f64 * 1000.0;
                    runtime.next_attempt_at = now + retry_after_failure_ms(error.kind).max(declared);
                    // A signed-out provider's old numbers would be misleading, not just stale.
                    if error.kind == QuotaErrorKind::NoCredentials {
                        cache.quotas.shift_remove(key);
                    }
                    runtime.error = Some(error);
                    match cache.quotas.get(key).cloned() {
                        Some(snapshot) if settings.notifications => {
                            let rules = AlertRules { stale: true, ..settings.alert_rules() };
                            self.alerts_for(key, &snapshot, rules, cache, now)
                        }
                        _ => vec![],
                    }
                }
            };
            drop(inner);
            alerts
        };
        for alert in &alerts {
            self.deps.on_alert(alert);
        }
        self.emit();
    }

    fn alerts_for(
        &self,
        key: &str,
        snapshot: &QuotaSnapshot,
        rules: AlertRules,
        cache: &mut CachedState,
        now: f64,
    ) -> Vec<Alert> {
        let alerts = due_alerts(&self.deps.clock(), provider_label(key), snapshot, rules, &cache.fired, now);
        for alert in &alerts {
            cache.fired.insert(alert.key.clone(), alert.resets_at.clone());
        }
        alerts
    }

    /// One usage load; the caller has already marked it running.
    fn run_usage(&self, force: bool, providers: Vec<String>, local_machine: Option<MachineFile>) {
        let now = self.deps.now();
        let key = providers_key(&providers);
        let pull = {
            let mut inner = self.lock();
            inner.usage_providers = Some(key.clone());
            inner.settings.pull_synced_data && (force || now >= inner.next_pull_at)
        };
        self.emit();
        let result = self.deps.load_usage(UsageLoadOptions { providers, pull, local_machine });
        let completed_at = self.deps.now();
        let read = result.summary.is_ok();
        {
            let mut inner = self.lock();
            if pull {
                inner.next_pull_at =
                    completed_at + if result.warning.is_some() { FAILURE_BACKOFF_MS } else { PULL_INTERVAL_MS };
                inner.cache.pull_error = result.warning;
            }
            inner.budget = self.deps.budget();
            match result.summary {
                Ok(summary) => {
                    inner.cache.usage = Some(summary);
                    inner.usage_loaded_for = Some(key);
                    inner.usage_error = None;
                    let updated = Some(iso(completed_at));
                    inner.cache.usage_updated_at.clone_from(&updated);
                    inner.cache.updated_at = updated;
                    let failing_pull = inner.cache.pull_error.is_some() && inner.settings.pull_synced_data;
                    inner.next_usage_at =
                        completed_at + if failing_pull { FAILURE_BACKOFF_MS } else { REFRESH_INTERVAL_MS };
                }
                Err(error) => {
                    inner.usage_error = Some(error);
                    inner.next_usage_at = now + FAILURE_BACKOFF_MS;
                }
            }
            inner.usage_running = false;
        }
        self.usage_done.notify_all();
        self.emit(); // Usage shows now rather than with the slowest quota fetch.
        if read {
            self.alert_budget();
        }
        if pull {
            let _ = self.sync_settings(false); // Logged where it failed; the next pull tries again.
        }
    }

    fn emit(&self) {
        let _order = self.emitting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.deps.on_state(Arc::new(self.state()));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    use aitrack_core::quota::{QuotaFormat, QuotaWindow};

    use super::*;
    use crate::state::{PeriodUsage, ProviderUsage, UsageSummary};
    use crate::usage::MonthUsage;

    const START: f64 = 1_780_315_200_000.0; // 2026-06-01T12:00:00.000Z

    fn machine() -> MachineFile {
        serde_json::from_str(
            r#"{"schemaVersion":2,"hostname":"host","timezone":"UTC","dayBucket":"local","lastUpdated":"","days":{}}"#,
        )
        .unwrap()
    }

    fn summary() -> UsageSummary {
        UsageSummary {
            providers: IndexMap::from([("codex".to_owned(), ProviderUsage::default())]),
            ..UsageSummary::default()
        }
    }

    fn ok(provider: &str, used_percent: f64, now: f64) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: provider.into(),
            plan: None,
            windows: vec![QuotaWindow {
                id: "session".into(),
                label: "Session".into(),
                used_percent,
                resets_at: Some(iso(now + 3_600_000.0)),
                period_seconds: 18_000.0,
                format: QuotaFormat::Percent,
                used_value: None,
                limit_value: None,
            }],
            values: vec![],
            fetched_at: iso(now),
        }
    }

    fn failure(kind: QuotaErrorKind, message: &str, retry_after_seconds: Option<u64>) -> QuotaResult {
        Err(QuotaError { retry_after_seconds, ..QuotaError::new(kind, message) })
    }

    type QuotaFn = Box<dyn Fn(&str, f64) -> Option<QuotaResult> + Send + Sync>;
    type UsageFn = Box<dyn Fn(&UsageLoadOptions) -> UsageLoadResult + Send + Sync>;
    type SyncFn = Box<dyn Fn() -> Result<(String, MachineFile), String> + Send + Sync>;
    type SharedFn = Box<dyn Fn(&mut Settings, bool) -> Result<(), String> + Send + Sync>;

    /// The deps every test shares, with the clock and each outside call under the test's control.
    #[derive(Default)]
    struct Fake {
        now: Mutex<f64>,
        quota: Option<QuotaFn>,
        usage: Option<UsageFn>,
        sync: Option<SyncFn>,
        calls: Mutex<Vec<String>>,
        loads: Mutex<Vec<UsageLoadOptions>>,
        states: Mutex<Vec<AppState>>,
        alerts: Mutex<Vec<Alert>>,
        persisted: Mutex<Vec<CachedState>>,
        limits: Mutex<Vec<LimitHistory>>,
        usage_fails: AtomicBool,
        sync_fails: AtomicBool,
        syncs: AtomicUsize,
        synced: Mutex<Vec<String>>,
        /// What the data repo's shared settings turn a machine's into, and whether that fails.
        shared: Option<SharedFn>,
        saved: Mutex<Vec<Settings>>,
        shown: Mutex<Vec<Settings>>,
        budget: Mutex<Option<f64>>,
    }

    impl Deps for Arc<Fake> {
        fn fetch_quota(&self, provider: &str) -> QuotaResult {
            self.calls.lock().unwrap().push(provider.to_owned());
            let now = self.now();
            self.quota.as_ref().and_then(|f| f(provider, now)).unwrap_or_else(|| Ok(ok(provider, 10.0, now)))
        }
        fn load_usage(&self, options: UsageLoadOptions) -> UsageLoadResult {
            self.loads.lock().unwrap().push(options.clone());
            if let Some(usage) = &self.usage {
                return usage(&options);
            }
            if self.usage_fails.load(Ordering::SeqCst) {
                return UsageLoadResult { summary: Err("disk on fire".into()), warning: None };
            }
            UsageLoadResult { summary: Ok(summary()), warning: None }
        }
        fn now(&self) -> f64 {
            *self.now.lock().unwrap()
        }
        fn clock(&self) -> Clock {
            Clock::in_zone("UTC").unwrap()
        }
        fn on_state(&self, state: Arc<AppState>) {
            self.states.lock().unwrap().push((*state).clone());
        }
        fn on_alert(&self, alert: &Alert) {
            self.alerts.lock().unwrap().push(alert.clone());
        }
        fn persist(&self, cache: &CachedState) {
            self.persisted.lock().unwrap().push(cache.clone());
        }
        fn persist_limits(&self, limits: &LimitHistory) {
            self.limits.lock().unwrap().push(limits.clone());
        }
        fn sync(&self, providers: &[String]) -> Result<(String, MachineFile), String> {
            self.syncs.fetch_add(1, Ordering::SeqCst);
            providers.clone_into(&mut self.synced.lock().unwrap());
            if let Some(sync) = &self.sync {
                return sync();
            }
            if self.sync_fails.load(Ordering::SeqCst) {
                return Err("remote: permission denied".into());
            }
            Ok(("Done! Pushed data/host.json (3 days)".into(), machine()))
        }
        fn set_tag(&self, machine: &str, name: Option<&str>) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("tag {machine} {name:?}"));
            if self.sync_fails.load(Ordering::SeqCst) { Err("offline".into()) } else { Ok(()) }
        }
        fn budget(&self) -> Option<f64> {
            *self.budget.lock().unwrap()
        }
        fn set_budget(&self, monthly: Option<f64>) -> Result<(), String> {
            if self.sync_fails.load(Ordering::SeqCst) {
                return Err("read-only".into());
            }
            *self.budget.lock().unwrap() = monthly;
            Ok(())
        }
        fn save_settings(&self, settings: &Settings) -> Result<(), String> {
            self.saved.lock().unwrap().push(settings.clone());
            Ok(())
        }
        fn on_settings(&self, settings: &Settings) {
            self.shown.lock().unwrap().push(settings.clone());
        }
        fn sync_settings(&self, settings: &mut Settings, push: bool) -> Result<(), String> {
            self.shared.as_ref().map_or(Ok(()), |shared| shared(settings, push))
        }
    }

    impl Fake {
        fn advance(&self, ms: f64) {
            *self.now.lock().unwrap() += ms;
        }
        fn take_calls(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
        fn pulls(&self) -> Vec<bool> {
            self.loads.lock().unwrap().iter().map(|l| l.pull).collect()
        }
    }

    fn harness_with(
        fake: Fake,
        settings: Settings,
        cache: Option<CachedState>,
    ) -> (Arc<Fake>, QuotaService<Arc<Fake>>) {
        *fake.now.lock().unwrap() = START;
        let fake = Arc::new(fake);
        let service = QuotaService::new(std::sync::Arc::clone(&fake), settings, cache, LimitHistory::default());
        (fake, service)
    }

    fn harness(fake: Fake) -> (Arc<Fake>, QuotaService<Arc<Fake>>) {
        harness_with(fake, Settings::default(), None)
    }

    fn only(keys: &[&str]) -> Settings {
        let mut settings = Settings { pull_synced_data: false, ..Settings::default() };
        for provider in &mut settings.providers {
            provider.enabled = keys.contains(&provider.key.as_str());
        }
        settings
    }

    fn all() -> Vec<String> {
        ["claude_code", "codex"].map(String::from).to_vec()
    }

    #[test]
    fn refreshes_every_enabled_provider_and_the_usage_once() {
        let (fake, service) = harness(Fake::default());
        service.refresh(false);
        let mut calls = fake.take_calls();
        calls.sort();
        assert_eq!(calls, all());
        assert_eq!(fake.pulls(), [true]);
        let state = service.state();
        let quotas: Vec<_> = state.providers.iter().map(|p| p.quota.as_ref().unwrap().provider.clone()).collect();
        assert_eq!(quotas, all());
        assert!(!state.refreshing);
        assert!(state.providers[1].usage.is_some());
        assert_eq!(fake.persisted.lock().unwrap().len(), 1);
        assert!(fake.states.lock().unwrap().iter().any(|s| s.refreshing));
    }

    #[test]
    fn reloads_usage_after_a_tag_and_says_why_one_failed() {
        let (fake, service) = harness(Fake::default());
        service.set_tag("laptop", Some("work"));
        assert_eq!((service.state().tagging, service.state().tag_error), (None, None));
        fake.sync_fails.store(true, Ordering::SeqCst);
        service.set_tag("laptop", None);
        assert_eq!(service.state().tag_error, Some(("laptop".into(), "offline".into())));
        assert_eq!(fake.take_calls(), ["tag laptop Some(\"work\")", "tag laptop None"]);
        assert_eq!(fake.loads.lock().unwrap().len(), 2);
        assert!(fake.states.lock().unwrap().iter().any(|state| state.tagging.is_some()));
    }

    #[test]
    fn alerts_when_the_month_reaches_the_budget_unless_told_not_to() {
        let day = aitrack_core::day::Day::parse("2026-06-01");
        let month = MonthUsage { spent: 90.0, day, ..MonthUsage::default() };
        for (alert_budget, want) in [(true, 2), (false, 0)] {
            let spent: UsageFn = Box::new(move |_| UsageLoadResult {
                summary: Ok(UsageSummary { month: Some(month), ..summary() }),
                warning: None,
            });
            let settings = Settings { alert_budget, ..only(&["codex"]) };
            let budget = Mutex::new(Some(100.0));
            let (fake, service) = harness_with(Fake { usage: Some(spent), budget, ..Fake::default() }, settings, None);
            service.refresh(true);
            service.refresh(true);
            service.set_budget(Some(50.0));
            assert_eq!(fake.alerts.lock().unwrap().len(), want);
            assert_eq!(service.state().budget, Some(50.0));
            fake.sync_fails.store(true, Ordering::SeqCst);
            service.set_budget(None);
            assert_eq!((service.state().budget, service.state().budget_error), (Some(50.0), Some("read-only".into())));
        }
    }

    #[test]
    fn writes_the_limit_history_only_when_a_reading_adds_to_it() {
        let used = Arc::new(Mutex::new(40.0));
        let reading = Arc::clone(&used);
        let quota: QuotaFn = Box::new(move |key, _| Some(Ok(ok(key, *reading.lock().unwrap(), START))));
        let (fake, service) = harness_with(Fake { quota: Some(quota), ..Fake::default() }, only(&["codex"]), None);
        for percent in [40.0, 40.0, 30.0, 60.0] {
            *used.lock().unwrap() = percent;
            service.refresh(true);
        }
        assert_eq!(fake.limits.lock().unwrap().len(), 2);
        assert_eq!(fake.limits.lock().unwrap().last(), Some(&*service.state().limits));
    }

    #[test]
    fn shows_finished_usage_without_waiting_for_a_slow_quota() {
        let (release, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let fake = Fake {
            quota: Some(Box::new(move |_, _| {
                let _ = wait.lock().unwrap().recv();
                None
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        std::thread::scope(|scope| {
            let release = release; // Dropped on a failed assert, which frees the fetches.
            scope.spawn(|| service.refresh(false));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let last = fake.states.lock().unwrap().last().cloned();
                if let Some(state) = last.filter(|s| s.providers[1].usage.is_some()) {
                    assert!(state.refreshing);
                    assert_eq!(state.usage_updated_at.as_deref(), Some("2026-06-01T12:00:00.000Z"));
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "usage never showed");
                std::thread::yield_now();
            }
            for _ in all() {
                release.send(()).unwrap();
            }
        });
    }

    #[test]
    fn waits_for_the_schedule_unless_forced() {
        let (fake, service) = harness(Fake::default());
        service.refresh(false);
        service.refresh(false);
        assert_eq!(fake.calls.lock().unwrap().len(), 2);
        fake.advance(REFRESH_INTERVAL_MS);
        service.refresh(false);
        assert_eq!(fake.calls.lock().unwrap().len(), 4);
        assert_eq!(fake.pulls(), [true, false]);
        service.refresh(true);
        assert_eq!(fake.calls.lock().unwrap().len(), 6);
        assert_eq!(fake.pulls(), [true, false, true]);
        fake.advance(PULL_INTERVAL_MS);
        service.refresh(false);
        assert_eq!(fake.pulls().last(), Some(&true));
    }

    /// Claude fails with `claude`; Codex is rate limited for five minutes.
    fn failing(claude: QuotaErrorKind) -> Fake {
        Fake {
            quota: Some(Box::new(move |provider, _| match provider {
                "claude_code" => Some(failure(claude, "sign in", None)),
                _ => Some(failure(QuotaErrorKind::RateLimited, "slow down", Some(300))),
            })),
            ..Fake::default()
        }
    }

    #[test]
    fn backs_off_after_failures_and_honours_retry_after_even_when_forced() {
        for (kind, retried_after_backoff) in [(QuotaErrorKind::NoCredentials, true), (QuotaErrorKind::Auth, false)] {
            let (fake, service) = harness(failing(kind));
            service.refresh(false);
            let state = service.state();
            assert_eq!(state.providers[1].quota_error.as_ref().unwrap().kind, QuotaErrorKind::RateLimited);
            assert_eq!(state.providers[1].retry_at, Some(START + 300_000.0));
            assert!(state.providers[0].quota.is_none());
            fake.take_calls();
            service.refresh(true);
            assert_eq!(fake.take_calls(), ["claude_code"]);
            fake.advance(FAILURE_BACKOFF_MS);
            service.refresh(false);
            assert_eq!(fake.take_calls().len(), usize::from(retried_after_backoff), "{kind:?}");
        }
    }

    #[test]
    fn lets_a_click_retry_a_bare_429_which_only_our_own_backoff_holds_back() {
        let fake = Fake {
            quota: Some(Box::new(|provider, _| {
                (provider == "codex").then(|| failure(QuotaErrorKind::RateLimited, "slow down", None))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        service.refresh(false);
        assert_eq!(service.state().providers[1].retry_at, None);
        fake.take_calls();
        service.refresh(false);
        assert_eq!(fake.take_calls(), Vec::<String>::new());
        service.refresh(true);
        assert!(fake.take_calls().contains(&"codex".to_owned()));
    }

    #[test]
    fn waits_out_a_long_wait_the_provider_did_not_state_unless_clicked() {
        let fake = Fake {
            quota: Some(Box::new(|provider, _| {
                (provider == "claude_code").then(|| failure(QuotaErrorKind::NoCredentials, "allow access", Some(3600)))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness_with(fake, only(&["claude_code"]), None);
        service.refresh(false);
        fake.take_calls();
        fake.advance(3_599_000.0);
        service.refresh(false);
        assert_eq!(fake.take_calls(), Vec::<String>::new());
        service.refresh(true);
        assert_eq!(fake.take_calls(), ["claude_code"]);
    }

    fn almost_out() -> Fake {
        Fake {
            quota: Some(Box::new(|provider, now| (provider == "claude_code").then(|| Ok(ok(provider, 95.0, now))))),
            ..Fake::default()
        }
    }

    #[test]
    fn alerts_once_per_reset_and_only_when_enabled() {
        let pinned = Fake {
            quota: Some(Box::new(|provider, _| (provider == "claude_code").then(|| Ok(ok(provider, 95.0, START))))),
            ..Fake::default()
        };
        let (fake, service) = harness(pinned);
        service.refresh(false);
        let titles: Vec<String> = fake.alerts.lock().unwrap().iter().map(|a| a.title.clone()).collect();
        assert_eq!(titles, ["Claude Code session almost used up"]);
        service.refresh(true);
        assert_eq!(fake.alerts.lock().unwrap().len(), 1);

        let (quiet, service) =
            harness_with(almost_out(), Settings { notifications: false, ..Settings::default() }, None);
        service.refresh(false);
        assert!(quiet.alerts.lock().unwrap().is_empty());
    }

    #[test]
    fn alerts_an_unused_limit_from_the_last_snapshot_while_fetches_fail() {
        let fake = Fake {
            quota: Some(Box::new(|provider, now| {
                if now > START {
                    return Some(failure(QuotaErrorKind::Auth, "sign in", None));
                }
                let mut weekly = ok(provider, 20.0, now);
                weekly.windows[0].id = "weekly".into();
                weekly.windows[0].resets_at = Some(iso(now + 48.0 * 3_600_000.0));
                Some(Ok(weekly))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness_with(fake, Settings { alert_unused: true, ..only(&["claude_code"]) }, None);
        service.refresh(false);
        assert!(fake.alerts.lock().unwrap().is_empty());
        for _ in 0..2 {
            fake.advance(15.0 * 3_600_000.0);
            service.refresh(true);
        }
        let titles: Vec<String> = fake.alerts.lock().unwrap().iter().map(|a| a.title.clone()).collect();
        assert_eq!(titles, ["Claude Code session resets soon"]);
    }

    #[test]
    fn alerts_for_the_next_window_on_the_first_refresh_after_the_last_one_reset() {
        let (fake, service) = harness(almost_out());
        service.refresh(false);
        fake.advance(3_600_000.0 + 6.0 * 60_000.0);
        service.refresh(false);
        assert_eq!(fake.alerts.lock().unwrap().len(), 2);
    }

    #[test]
    fn reports_usage_failures_skips_disabled_providers_and_reloads_only_when_the_enabled_set_changes() {
        let (fake, service) = harness(Fake::default());
        fake.usage_fails.store(true, Ordering::SeqCst);
        service.save_settings(only(&["claude_code"])).unwrap();
        service.refresh(false);
        assert_eq!(fake.take_calls(), ["claude_code"]);
        assert_eq!(fake.pulls(), [false]);
        let state = service.state();
        assert_eq!(state.usage_error.as_deref(), Some("disk on fire"));
        assert_eq!(state.providers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["claude_code"]);

        service.save_settings(Settings { pull_synced_data: false, ..Settings::default() }).unwrap();
        service.refresh(false); // Still inside the failure backoff.
        let read: Vec<Vec<String>> = fake.loads.lock().unwrap().iter().map(|l| l.providers.clone()).collect();
        assert_eq!(read, [vec!["claude_code".to_owned()], all()]);

        let mut reversed = Settings { pull_synced_data: false, ..Settings::default() };
        reversed.providers.reverse();
        service.save_settings(reversed).unwrap();
        service.refresh(false);
        assert_eq!(fake.loads.lock().unwrap().len(), 2);
    }

    #[test]
    fn keeps_a_retry_after_across_restarts() {
        let limited = Fake {
            quota: Some(Box::new(|provider, _| {
                Some(failure(QuotaErrorKind::RateLimited, "slow", (provider == "claude_code").then_some(600)))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(limited);
        service.refresh(false);
        let saved = fake.persisted.lock().unwrap().last().cloned().unwrap();
        assert_eq!(saved.rate_limited_until, IndexMap::from([("claude_code".to_owned(), START + 600_000.0)]));

        let (restarted, service) = harness_with(Fake::default(), Settings::default(), Some(saved));
        assert_eq!(service.state().providers[0].quota_error.as_ref().unwrap().kind, QuotaErrorKind::RateLimited);
        service.refresh(true);
        assert_eq!(restarted.take_calls(), ["codex"]);
    }

    #[test]
    fn syncs_then_reloads_usage_from_what_the_sync_read_without_pulling_again() {
        let (fake, service) = harness(Fake::default());
        service.sync();
        assert!(fake.states.lock().unwrap().iter().any(|s| s.syncing));
        let state = service.state();
        assert!(!state.syncing);
        assert_eq!(
            state.sync_result,
            Some(SyncOutcome { ok: true, message: "Done! Pushed data/host.json (3 days)".into() })
        );
        assert_eq!(fake.pulls(), [false]);
        assert_eq!(fake.loads.lock().unwrap()[0].local_machine, Some(machine()));
        assert_eq!(*fake.synced.lock().unwrap(), all());

        fake.advance(REFRESH_INTERVAL_MS);
        service.refresh(false);
        service.sync();
        assert_eq!(fake.pulls(), [false, false, false]); // The pull the sync did still counts.
        let reused: Vec<bool> = fake.loads.lock().unwrap().iter().map(|l| l.local_machine.is_some()).collect();
        assert_eq!(reused, [true, false, true]);

        fake.sync_fails.store(true, Ordering::SeqCst);
        service.sync();
        assert_eq!(
            service.state().sync_result,
            Some(SyncOutcome { ok: false, message: "remote: permission denied".into() })
        );

        service.save_settings(only(&["codex"])).unwrap();
        service.sync();
        assert_eq!(*fake.synced.lock().unwrap(), ["codex"], "a provider turned off is not read by the sync");
    }

    #[test]
    fn takes_shared_settings_after_a_pull_and_shares_them_on_sync_unless_a_save_landed_meanwhile() {
        let saving = Arc::new(Mutex::new(None::<Box<dyn Fn() + Send>>));
        let during = Arc::clone(&saving);
        let fake = Fake {
            shared: Some(Box::new(move |settings, push| {
                let save = during.lock().unwrap().take();
                if let Some(save) = save {
                    save();
                    settings.display = "left".into();
                }
                settings.theme = if push { "light" } else { "dark" }.into();
                settings.shared_at = Some("2026-06-01T11:00:00.000Z".into());
                if push { Err("remote: permission denied".into()) } else { Ok(()) }
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        let service = Arc::new(service);
        service.refresh(false);
        assert!(fake.saved.lock().unwrap().is_empty(), "off until asked for");

        fake.advance(1.0);
        let on = service.save_settings(Settings { sync: true, ..Settings::default() }).unwrap();
        service.refresh(false);
        assert_eq!(fake.pulls(), [true, true], "turning it on pulls at once");
        let dark = Settings { theme: "dark".into(), shared_at: Some("2026-06-01T11:00:00.000Z".into()), ..on };
        assert_eq!((service.settings(), fake.shown.lock().unwrap().clone()), (dark.clone(), vec![dark.clone()]));
        assert_eq!(fake.saved.lock().unwrap().last(), Some(&dark));

        service.sync();
        assert_eq!(service.settings().theme, "light", "what was taken is kept though the push failed");
        let message = "Usage was synced, but the settings were not: remote: permission denied".to_owned();
        assert_eq!(service.state().sync_result, Some(SyncOutcome { ok: false, message }));

        let saver = Arc::clone(&service);
        let compact = Settings { compact: true, ..service.settings() };
        *saving.lock().unwrap() = Some(Box::new(move || drop(saver.save_settings(compact.clone()))));
        service.sync();
        let kept = service.settings();
        assert_eq!((kept.display.as_str(), kept.compact), ("used", true));
        assert_eq!(kept.shared_at.as_deref(), Some("2026-06-01T12:00:00.001Z"));
        assert_eq!(fake.shown.lock().unwrap().len(), 2);
    }

    #[test]
    fn keeps_sync_exclusive_through_the_prior_refresh_and_the_usage_reload() {
        let (finish_earlier, earlier) = mpsc::channel::<()>();
        let (finish_reload, reloaded) = mpsc::channel::<()>();
        let gates = Mutex::new(VecDeque::from([earlier, reloaded]));
        let fake = Fake {
            usage: Some(Box::new(move |_| {
                let gate = gates.lock().unwrap().pop_front().unwrap();
                let _ = gate.recv();
                UsageLoadResult { summary: Ok(summary()), warning: None }
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        let loads = || fake.loads.lock().unwrap().len();
        let wait_for = |done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !done() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
        };
        std::thread::scope(|scope| {
            let (finish_earlier, finish_reload) = (finish_earlier, finish_reload); // Dropped on a failed assert, which frees the loads.
            scope.spawn(|| service.refresh(false));
            wait_for(&|| loads() == 1);
            scope.spawn(|| service.sync());
            wait_for(&|| fake.syncs.load(Ordering::SeqCst) == 1);
            service.sync();
            assert_eq!(fake.syncs.load(Ordering::SeqCst), 1);

            finish_earlier.send(()).unwrap();
            wait_for(&|| loads() == 2);
            service.sync();
            assert_eq!(fake.syncs.load(Ordering::SeqCst), 1);
            assert!(service.state().syncing);
            let last = fake.loads.lock().unwrap().last().cloned().unwrap();
            assert_eq!(last, UsageLoadOptions { providers: all(), pull: false, local_machine: Some(machine()) });
            finish_reload.send(()).unwrap();
        });
        let state = service.state();
        assert!(!state.syncing && !state.refreshing);
    }

    #[test]
    fn shows_the_cached_usage_before_any_load() {
        let cache = CachedState { usage: Some(summary()), ..CachedState::default() };
        let (_, service) = harness_with(Fake::default(), Settings::default(), Some(cache));
        assert!(service.state().providers[1].usage.is_some());
    }

    #[test]
    fn dates_the_limits_by_their_oldest_fetch_however_fresh_the_usage_is() {
        let fail = Arc::new(AtomicBool::new(false));
        let failing = std::sync::Arc::clone(&fail);
        let fake = Fake {
            quota: Some(Box::new(move |provider, _| {
                (provider == "codex" && failing.load(Ordering::SeqCst))
                    .then(|| failure(QuotaErrorKind::Network, "offline", None))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        assert_eq!(service.state().quota_updated_at, None);
        service.refresh(false);
        fail.store(true, Ordering::SeqCst);
        fake.advance(REFRESH_INTERVAL_MS);
        service.refresh(false);
        let state = service.state();
        assert_eq!(state.usage_updated_at, Some(iso(START + REFRESH_INTERVAL_MS)));
        assert_eq!(state.quota_updated_at, Some(iso(START)));
    }

    #[test]
    fn says_usage_is_empty_only_after_a_load_that_worked_and_found_nothing() {
        let (fake, service) = harness(Fake::default());
        assert_eq!(service.state().usage_empty, None);
        service.refresh(false);
        assert_eq!(service.state().usage_empty, Some(true));
        fake.usage_fails.store(true, Ordering::SeqCst);
        service.refresh(true);
        assert_eq!(service.state().usage_empty, None);

        let period = PeriodUsage { tokens: 1.0, ..PeriodUsage::default() };
        let found = ProviderUsage {
            today: period.clone(),
            yesterday: PeriodUsage::default(),
            last7_days: period.clone(),
            last30_days: period.clone(),
            all_time: period,
            daily: vec![],
        };
        let usage =
            UsageSummary { providers: IndexMap::from([("codex".to_owned(), found)]), ..UsageSummary::default() };
        let cache = CachedState { usage: Some(usage), ..CachedState::default() };
        let (_, used) = harness_with(Fake::default(), Settings::default(), Some(cache));
        assert_eq!(used.state().usage_empty, None);
    }

    #[test]
    fn does_not_call_usage_empty_while_the_load_for_newly_enabled_providers_runs() {
        let (finish, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let fake = Fake {
            usage: Some(Box::new(move |_| {
                let _ = gate.lock().unwrap().recv();
                UsageLoadResult { summary: Ok(UsageSummary::default()), warning: None }
            })),
            ..Fake::default()
        };
        let cache = CachedState { usage: Some(UsageSummary::default()), ..CachedState::default() };
        let (fake, service) = harness_with(fake, only(&["codex"]), Some(cache));
        std::thread::scope(|scope| {
            let finish = finish; // Dropped on a failed assert, which frees the load.
            scope.spawn(|| service.refresh(false));
            while fake.loads.lock().unwrap().is_empty() {
                std::thread::yield_now();
            }
            let state = service.state();
            assert!(state.refreshing);
            assert_eq!(state.usage_empty, None);
            finish.send(()).unwrap();
        });
        assert_eq!(service.state().usage_empty, Some(true));
    }

    #[test]
    fn keeps_pull_failures_through_local_reads_retries_after_one_minute_and_restores_the_schedule() {
        let first = AtomicBool::new(true);
        let fake = Fake {
            usage: Some(Box::new(move |_| UsageLoadResult {
                summary: Ok(summary()),
                warning: first.swap(false, Ordering::SeqCst).then(|| "pull failed".to_owned()),
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        service.refresh(false);
        assert_eq!(service.state().pull_error.as_deref(), Some("pull failed"));
        fake.sync_fails.store(true, Ordering::SeqCst);
        service.sync();
        assert_eq!(fake.pulls().last(), Some(&false));
        assert_eq!(service.state().pull_error.as_deref(), Some("pull failed"));
        fake.advance(FAILURE_BACKOFF_MS);
        service.refresh(false);
        assert_eq!(fake.pulls().last(), Some(&true));
        assert_eq!(service.state().pull_error, None);
        fake.advance(FAILURE_BACKOFF_MS);
        service.refresh(false);
        assert_eq!(fake.loads.lock().unwrap().len(), 3);
        fake.advance(PULL_INTERVAL_MS);
        service.refresh(false);
        assert_eq!(fake.pulls().last(), Some(&true));
    }

    #[test]
    fn persists_successful_update_times_and_keeps_them_when_reads_and_quotas_fail() {
        let fail = Arc::new(AtomicBool::new(false));
        let failing = std::sync::Arc::clone(&fail);
        let fake = Fake {
            quota: Some(Box::new(move |provider, _| {
                (provider == "claude_code" && failing.load(Ordering::SeqCst))
                    .then(|| failure(QuotaErrorKind::Network, "offline", None))
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        service.refresh(false);
        let initial = service.state();
        assert_eq!(initial.usage_updated_at, Some(iso(START)));
        fake.advance(FAILURE_BACKOFF_MS);
        fake.usage_fails.store(true, Ordering::SeqCst);
        fail.store(true, Ordering::SeqCst);
        service.refresh(true);
        let state = service.state();
        assert_eq!(state.usage_updated_at, initial.usage_updated_at);
        let fetched = |s: &AppState| s.providers[0].quota.as_ref().map(|q| q.fetched_at.clone());
        assert_eq!(fetched(&state), fetched(&initial));
        assert_eq!(state.providers[0].quota_error.as_ref().unwrap().message, "offline");
        let cached = fake.persisted.lock().unwrap().last().cloned().unwrap();
        assert_eq!(cached.usage_updated_at, initial.usage_updated_at);
        let (_, restarted) = harness_with(Fake::default(), Settings::default(), Some(cached));
        let restarted = restarted.state();
        assert_eq!(restarted.usage_updated_at, initial.usage_updated_at);
        assert_eq!(restarted.providers[0].quota.as_ref().unwrap().provider, "claude_code");
    }

    #[test]
    fn retains_both_warnings_when_a_pull_and_the_following_local_read_fail() {
        let first = AtomicBool::new(true);
        let fake = Fake {
            usage: Some(Box::new(move |_| {
                if first.swap(false, Ordering::SeqCst) {
                    UsageLoadResult { summary: Err("local read failed".into()), warning: Some("pull failed".into()) }
                } else {
                    UsageLoadResult { summary: Ok(UsageSummary::default()), warning: None }
                }
            })),
            ..Fake::default()
        };
        let (fake, service) = harness(fake);
        service.refresh(false);
        let state = service.state();
        assert_eq!(state.usage_error.as_deref(), Some("local read failed"));
        assert_eq!(state.pull_error.as_deref(), Some("pull failed"));
        assert_eq!(state.usage_updated_at, None);
        fake.advance(FAILURE_BACKOFF_MS);
        service.refresh(false);
        assert_eq!(fake.pulls().last(), Some(&true));
        let state = service.state();
        assert_eq!((state.pull_error, state.usage_error), (None, None));
    }
}
