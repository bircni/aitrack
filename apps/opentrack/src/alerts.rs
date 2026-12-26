use aitrack_core::data::budget::{BudgetLevel, budget_status};
use aitrack_core::display::format::fmt_usd_cost;
use aitrack_core::quota::pacing::{PaceSeverity, project_pace, round_half_up};
use aitrack_core::quota::{QuotaFormat, QuotaSnapshot};
use aitrack_core::time::{Clock, from_millis, iso_millis};
use indexmap::IndexMap;

use crate::pace::{format_when, parse_ms};
use crate::usage::MonthUsage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// Stable per window, so each alert fires once until its window resets.
    pub key: String,
    pub resets_at: String,
    pub title: String,
    pub body: String,
}

/// Alert key to the reset it belongs to, persisted so restarts do not re-alert.
pub type FiredAlerts = IndexMap<String, String>;

/// Which alerts fire, from the settings.
#[derive(Clone, Copy, Debug)]
pub struct AlertRules {
    /// Percent left at which a limit counts as almost used up.
    pub almost_out_left: f64,
    /// Also alert when a weekly limit is about to reset mostly unused.
    pub unused: bool,
    /// The snapshot could not be refreshed. What it shows as unused still is unless it was used
    /// since, but it cannot tell that a limit is running out now.
    pub stale: bool,
}

const UNUSED_LEFT_PERCENT: f64 = 50.0;
const UNUSED_LEAD_MS: f64 = 24.0 * 3_600_000.0;
const RESET_GRACE_MS: f64 = 5.0 * 60_000.0; // The old window can still be reported just after its reset.

fn is_live(clock: &Clock, resets_at: Option<&String>, now: f64) -> bool {
    resets_at.is_some_and(|at| parse_ms(clock, at) + RESET_GRACE_MS > now)
}

pub fn due_alerts(
    clock: &Clock,
    label: &str,
    snapshot: &QuotaSnapshot,
    rules: AlertRules,
    fired: &FiredAlerts,
    now: f64,
) -> Vec<Alert> {
    let mut alerts = Vec::new();
    for window in &snapshot.windows {
        let Some(resets_at) = window.resets_at.as_ref().filter(|_| window.format == QuotaFormat::Percent) else {
            continue;
        };
        let resets_ms = parse_ms(clock, resets_at);
        if resets_ms.partial_cmp(&now) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        let scope = format!("{}:{}", snapshot.provider, window.id);
        let left = 100.0 - window.used_percent;
        let name = format!("{label} {}", window.label.to_lowercase());
        if !rules.stale && left <= rules.almost_out_left {
            let key = format!("{scope}:almostOut");
            if !is_live(clock, fired.get(&key), now) {
                alerts.push(Alert {
                    key,
                    resets_at: resets_at.clone(),
                    title: format!("{name} almost used up"),
                    body: format!("{}% left until it resets.", 0f64.max(round_half_up(left))),
                });
            }
            continue;
        }
        if rules.unused && window.id == "weekly" && left > UNUSED_LEFT_PERCENT && resets_ms - now <= UNUSED_LEAD_MS {
            let key = format!("{scope}:unused");
            if !is_live(clock, fired.get(&key), now) {
                alerts.push(Alert {
                    key,
                    resets_at: resets_at.clone(),
                    title: format!("{name} resets soon"),
                    body: format!(
                        "{}% is still left, and it resets around {}.",
                        round_half_up(left),
                        format_when(resets_ms, now, clock.zone())
                    ),
                });
            }
            continue;
        }
        if rules.stale {
            continue;
        }
        let pace = project_pace(window, now);
        let key = format!("{scope}:willRunOut");
        if let (PaceSeverity::RunningOut, Some(run_out_at)) = (pace.severity, pace.run_out_at)
            && !is_live(clock, fired.get(&key), now)
        {
            alerts.push(Alert {
                key,
                resets_at: resets_at.clone(),
                title: format!("{name} on pace to run out"),
                body: format!(
                    "At this rate it runs out around {}, before it resets.",
                    format_when(run_out_at, now, clock.zone())
                ),
            });
        }
    }
    alerts
}

/// Once per calendar month for each budget and level.
pub fn budget_alert(clock: &Clock, month: &MonthUsage, budget: f64, fired: &FiredAlerts, now: f64) -> Option<Alert> {
    let today = clock.local_day(from_millis(now)?);
    if month.day?.month_start(0) != today.month_start(0) {
        return None; // Counted before the month ended, so not this month's spend.
    }
    let status = budget_status(month.spent, budget)?;
    let title = match status.level {
        BudgetLevel::Ok => return None,
        BudgetLevel::Warn => "Monthly budget almost used up",
        BudgetLevel::Over => "Monthly budget used up",
    };
    let key = format!("budget:{budget}:{:?}", status.level);
    if is_live(clock, fired.get(&key), now) {
        return None;
    }
    let next_month = today.month_start(1).date();
    let resets_at = iso_millis(next_month.to_zoned_datetime(clock.zone().clone()).ok()?.timestamp());
    let body = format!("{} of {} spent this month, estimated.", fmt_usd_cost(status.spent_usd), fmt_usd_cost(budget));
    Some(Alert { key, resets_at, title: title.into(), body })
}

pub fn prune_fired(clock: &Clock, fired: &FiredAlerts, now: f64) -> FiredAlerts {
    fired.iter().filter(|(_, at)| is_live(clock, Some(at), now)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

#[cfg(test)]
pub mod fixtures {
    use aitrack_core::quota::{QuotaFormat, QuotaSnapshot, QuotaWindow};
    use aitrack_core::time::iso_millis;

    pub const NOW: f64 = 1_780_315_200_000.0; // 2026-06-01T12:00:00.000Z
    pub const HOUR: f64 = 3_600_000.0;

    pub fn iso(ms: f64) -> String {
        iso_millis(aitrack_core::time::from_millis(ms).unwrap())
    }

    pub fn snapshot(windows: Vec<QuotaWindow>) -> QuotaSnapshot {
        QuotaSnapshot { provider: "claude_code".into(), plan: None, windows, values: vec![], fetched_at: iso(NOW) }
    }

    pub fn session_window(used_percent: f64, elapsed_hours: f64) -> QuotaWindow {
        QuotaWindow {
            id: "session".into(),
            label: "Session".into(),
            used_percent,
            resets_at: Some(iso(NOW + (5.0 - elapsed_hours) * HOUR)),
            period_seconds: 5.0 * 3600.0,
            format: QuotaFormat::Percent,
            used_value: None,
            limit_value: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use aitrack_core::quota::{QuotaWindow, WEEK_SECONDS};

    use super::fixtures::*;
    use super::*;

    fn clock() -> Clock {
        Clock::in_zone("UTC").unwrap()
    }

    const RULES: AlertRules = AlertRules { almost_out_left: 10.0, unused: false, stale: false };

    fn fired_from(alerts: &[Alert]) -> FiredAlerts {
        alerts.iter().map(|a| (a.key.clone(), a.resets_at.clone())).collect()
    }

    #[test]
    fn fires_almost_out_once_per_reset() {
        let quota = snapshot(vec![session_window(95.0, 2.0)]);
        let alerts = due_alerts(&clock(), "Claude Code", &quota, RULES, &FiredAlerts::new(), NOW);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Claude Code session almost used up");
        assert_eq!(alerts[0].body, "5% left until it resets.");
        let fired = fired_from(&alerts);
        assert_eq!(due_alerts(&clock(), "Claude Code", &quota, RULES, &fired, NOW), Vec::new());
        let drifted = QuotaWindow { resets_at: Some(iso(NOW + 3.0 * HOUR + 1000.0)), ..session_window(95.0, 2.0) };
        assert_eq!(due_alerts(&clock(), "Claude Code", &snapshot(vec![drifted]), RULES, &fired, NOW), Vec::new());
        let early = AlertRules { almost_out_left: 30.0, ..RULES };
        let quota = snapshot(vec![session_window(75.0, 4.0)]);
        assert_eq!(due_alerts(&clock(), "Claude Code", &quota, RULES, &FiredAlerts::new(), NOW), Vec::new());
        let alerts = due_alerts(&clock(), "Claude Code", &quota, early, &FiredAlerts::new(), NOW);
        assert_eq!(alerts[0].body, "25% left until it resets.");
    }

    #[test]
    fn fires_will_run_out_from_the_pace_and_skips_windows_it_cannot_judge() {
        let at = |resets_at: &str| QuotaWindow { resets_at: Some(resets_at.into()), ..session_window(95.0, 1.0) };
        let windows = vec![
            session_window(80.0, 2.5),
            session_window(10.0, 2.5),
            QuotaWindow { resets_at: None, ..session_window(50.0, 1.0) },
            QuotaWindow { format: QuotaFormat::Dollars, ..session_window(99.0, 1.0) },
            at(&iso(NOW - 1.0)),
            at(&iso(NOW)),
            at("invalid"),
        ];
        let alerts = due_alerts(&clock(), "Codex", &snapshot(windows), RULES, &FiredAlerts::new(), NOW);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Codex session on pace to run out");
        assert_eq!(alerts[0].body, "At this rate it runs out around 12:37\u{202f}PM, before it resets.");
        let fired = fired_from(&alerts);
        assert_eq!(
            due_alerts(&clock(), "Codex", &snapshot(vec![session_window(80.0, 2.5)]), RULES, &fired, NOW),
            Vec::new()
        );
    }

    #[test]
    fn fires_unused_only_for_a_weekly_limit_about_to_reset_mostly_unused() {
        let weekly = |used_percent: f64, hours_left: f64| QuotaWindow {
            id: "weekly".into(),
            label: "Weekly".into(),
            resets_at: Some(iso(NOW + hours_left * HOUR)),
            period_seconds: WEEK_SECONDS,
            ..session_window(used_percent, 0.0)
        };
        let sonnet = QuotaWindow { id: "model:sonnet".into(), label: "Sonnet".into(), ..weekly(20.0, 12.0) };
        let windows =
            vec![weekly(20.0, 12.0), weekly(60.0, 12.0), weekly(20.0, 25.0), session_window(20.0, 4.0), sonnet];
        let quota = snapshot(windows);
        let rules = AlertRules { unused: true, ..RULES };
        let alerts = due_alerts(&clock(), "Codex", &quota, rules, &FiredAlerts::new(), NOW);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Codex weekly resets soon");
        assert_eq!(alerts[0].body, "80% is still left, and it resets around Tue 12:00\u{202f}AM.");
        assert_eq!(due_alerts(&clock(), "Codex", &quota, rules, &fired_from(&alerts), NOW), Vec::new());
        assert_eq!(due_alerts(&clock(), "Codex", &quota, RULES, &FiredAlerts::new(), NOW), Vec::new());

        let cached = snapshot(vec![weekly(20.0, 12.0), session_window(95.0, 2.0), session_window(80.0, 2.5)]);
        let stale = AlertRules { stale: true, ..rules };
        let alerts = due_alerts(&clock(), "Codex", &cached, stale, &FiredAlerts::new(), NOW);
        assert_eq!(alerts.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Codex weekly resets soon"]);
    }

    #[test]
    fn prunes_alerts_for_windows_that_have_reset() {
        let fired: FiredAlerts =
            [("old".into(), iso(NOW - 5.0 * 60_000.0 - 1.0)), ("grace".into(), iso(NOW - 1.0))].into_iter().collect();
        assert_eq!(prune_fired(&clock(), &fired, NOW).keys().collect::<Vec<_>>(), ["grace"]);
    }

    #[test]
    fn alerts_once_a_month_for_each_budget_and_level() {
        let zone = Clock::in_zone("Pacific/Kiritimati").unwrap();
        let mut fired = FiredAlerts::new();
        let mut due = |spent, budget, now| {
            let day = from_millis(now).map(|now| zone.local_day(now));
            let month = MonthUsage { day, spent, ..MonthUsage::default() };
            let ended = MonthUsage { day: day.map(|day| day.month_end(-1)), ..month };
            assert_eq!(budget_alert(&zone, &ended, budget, &fired, now), None, "last month's spend");
            let alert = budget_alert(&zone, &month, budget, &fired, now)?;
            fired.insert(alert.key, alert.resets_at.clone());
            Some((alert.title, alert.resets_at))
        };
        let end = "2026-06-30T10:00:00.000Z";
        assert_eq!(due(79.0, 100.0, NOW), None);
        assert_eq!(due(80.0, 100.0, NOW), Some(("Monthly budget almost used up".into(), end.into())));
        assert_eq!(due(90.0, 100.0, NOW), None);
        assert_eq!(due(100.0, 100.0, NOW), Some(("Monthly budget used up".into(), end.into())));
        assert_eq!(due(170.0, 200.0, NOW).map(|a| a.1), Some(end.into()), "a raised budget starts over");
        assert_eq!(due(90.0, 100.0, NOW + 30.0 * 24.0 * HOUR).map(|a| a.1), Some("2026-07-31T10:00:00.000Z".into()));
    }
}
