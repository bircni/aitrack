use std::io::{IsTerminal, Read};

use aitrack_core::Core;
use aitrack_core::data::usage_periods::{PeriodArgs, UsagePeriod};
use aitrack_core::data::usage_report::{ReportContext, ReportOptions, build_usage_report};
use aitrack_core::display::format::{fmt_usd_cost, to_fixed};
use serde_json::Value;

use super::report::load;

/// What every machine and provider spent today, or `None` when nothing priced is known.
fn today(core: &Core) -> Option<f64> {
    let loaded = match load(core, None, None) {
        Ok(loaded) => loaded?,
        Err(failure) => {
            core.output.warn(&failure.message);
            return None;
        }
    };
    let rates = core.pricing().current();
    let context = ReportContext { pricing: &rates, clock: &core.clock, now: core.clock.now() };
    let options = ReportOptions { period: UsagePeriod::Today, args: PeriodArgs::default(), project: None };
    let totals = build_usage_report(&context, &loaded.zoned, &options).ok()?.totals;
    totals.has_cost.then_some(totals.cost_usd)
}

/// `session` is the JSON Claude Code pipes to its status line; it leaves out what it does not know.
fn status_line(session: &Value, today: Option<f64>) -> String {
    let cost = session["cost"]["total_cost_usd"].as_f64();
    let limit = |name: &str, key: &str| {
        let used = session["rate_limits"][key]["used_percentage"].as_f64()?;
        Some(format!("{name} {}%", to_fixed(used, 0)))
    };
    [
        cost.map(|c| format!("{} session", fmt_usd_cost(c))),
        today.map(|c| format!("{} today", fmt_usd_cost(c))),
        limit("5h", "five_hour"),
        limit("7d", "seven_day"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

pub fn run(core: &Core) {
    let mut input = String::new();
    let mut stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let _ = stdin.read_to_string(&mut input); // Today's cost is still worth showing without it.
    }
    let session = serde_json::from_str(&input).unwrap_or_default();
    println!("{}", status_line(&session, today(core)));
}
