//! `aitrack wrapped` in the terminal.

use super::format::{fmt_count, fmt_usd_cost, pad, to_fixed};
use super::heatmap::stats::{format_month_label, format_peak_date};
use super::style::{BOLD, BOLD_CYAN, CYAN, DIM};
use crate::data::wrapped::{Amount, Named, Wrapped};

const BAR: usize = 28;

/// A cost, marked when some of its tokens have no price; `None` when nothing was priced.
#[must_use]
pub fn cost_label(amount: &Amount) -> Option<String> {
    let cost = fmt_usd_cost(amount.cost_usd?);
    Some(if amount.has_unpriced_tokens { format!("{cost} partial est.") } else { format!("{cost} est.") })
}

/// `42% more than the same days of 2025`.
#[must_use]
pub fn growth_label(recap: &Wrapped) -> Option<String> {
    let growth = recap.growth()?;
    let days = if recap.to.date().day_of_year() == recap.to.date().days_in_year() { "" } else { "the same days of " };
    let year = recap.year - 1;
    let percent = to_fixed(growth.abs() * 100.0, 0);
    Some(if percent == "0" {
        format!("As much as {days}{year}")
    } else if growth >= 1.0 {
        format!("{}x {days}{year}", to_fixed(growth + 1.0, usize::from(growth < 9.0)))
    } else {
        format!("{percent}% {} than {days}{year}", if growth > 0.0 { "more" } else { "less" })
    })
}

#[must_use]
pub fn days_label(days: u64) -> String {
    if days == 1 { "1 day".to_owned() } else { format!("{days} days") }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a share of a short bar"
)]
fn bar(share: f64) -> String {
    let filled = if share > 0.0 { ((share * BAR as f64).round() as usize).clamp(1, BAR) } else { 0 };
    format!("{}{}", "█".repeat(filled), " ".repeat(BAR - filled))
}

fn list(lines: &mut Vec<String>, title: &str, items: &[Named], total: u64, color: bool) {
    if items.is_empty() {
        return;
    }
    lines.extend([String::new(), BOLD.paint(title, color)]);
    let width = items.iter().map(|i| i.name.encode_utf16().count()).max().unwrap_or(0);
    for item in items {
        let share = item.amount.share_of(total);
        let percent = pad(&format!("{}%", to_fixed(share * 100.0, 0)), 4, false);
        let tokens = DIM.paint(&pad(&fmt_count(item.amount.tokens), 7, false), color);
        lines.push(format!("{}  {} {percent}  {tokens}", pad(&item.name, width, true), CYAN.paint(&bar(share), color)));
    }
}

/// Names projects only when `projects` is set, since a recap is made to be shared.
#[must_use]
pub fn render_wrapped(recap: &Wrapped, projects: bool, color: bool) -> String {
    let total = recap.total.tokens;
    let mut lines = vec![
        BOLD_CYAN.paint(&format!("aitrack wrapped {}", recap.year), color),
        DIM.paint(&format!("{} to {}", format_peak_date(recap.from), format_peak_date(recap.to)), color),
        String::new(),
    ];
    let cost = cost_label(&recap.total).map_or_else(String::new, |cost| format!("  ·  {cost}"));
    lines.push(BOLD.paint(&format!("{} tokens{cost}", fmt_count(total)), color));
    lines.extend(growth_label(recap));

    let busiest = &recap.busiest_day;
    let busiest_cost = cost_label(&busiest.amount).map_or_else(String::new, |cost| format!(", {cost}"));
    let mut facts = vec![
        ("Active days", format!("{} of {}", recap.active_days, recap.calendar_days)),
        ("Longest streak", days_label(recap.longest_streak)),
        (
            "Busiest day",
            format!("{} ({} tokens{busiest_cost})", format_peak_date(busiest.date), fmt_count(busiest.amount.tokens)),
        ),
        ("Top weekday", recap.busiest_weekday.to_owned()),
    ];
    if recap.project_count > 0 {
        facts.push(("Projects", recap.project_count.to_string()));
    }
    lines.push(String::new());
    lines.extend(facts.iter().map(|(name, value)| format!("{}  {value}", DIM.paint(&pad(name, 14, true), color))));

    lines.extend([String::new(), BOLD.paint("By month", color)]);
    let peak = recap.months.iter().map(|m| m.amount.tokens).max().unwrap_or(0);
    for month in &recap.months {
        let label = format_month_label(&month.month);
        let tokens = DIM.paint(&pad(&fmt_count(month.amount.tokens), 7, false), color);
        lines.push(format!("{}  {} {tokens}", &label[..3], CYAN.paint(&bar(month.amount.share_of(peak)), color)));
    }

    list(&mut lines, "Top models", &recap.models, total, color);
    if recap.providers.len() > 1 {
        list(&mut lines, "Providers", &recap.providers, total, color);
    }
    if projects {
        list(&mut lines, "Top projects", &recap.projects, total, color);
    }
    lines.join("\n")
}
