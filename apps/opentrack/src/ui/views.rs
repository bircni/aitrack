//! What the pages about usage share: streaks, a machine's row, and the inside of an opened row.

use aitrack_core::data::budget::{BudgetLevel, budget_status};
use eframe::egui::{
    self, Align, CornerRadius, Frame as EguiFrame, Layout, Margin, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo,
};

use super::format::{
    Period, Spend, UsageGrid, by_cost_then_tokens, combined_daily, day_cost_label, format_cost, format_day,
    format_percent, intensity_level, period_usage, spend_reading, sync_status, total_spend, zone_clock,
};
use super::limits::mark;
use super::theme::Palette;
use super::widgets::{bar, spread, strong, text};
use super::{Frame, Model};
use crate::settings::Settings;
use crate::state::{AppState, DailyUsage, MachineUsage, ModelUsage, ProviderUsages};

/// The figures `aitrack show` prints under its heatmap, for the weeks shown here.
pub fn stats(ui: &mut Ui, palette: &Palette, grid: &UsageGrid) {
    let days = |count: usize| if count == 1 { "1 day".to_owned() } else { format!("{count} days") };
    let current = format!("{}{}", days(grid.current_streak), if grid.streak_capped { " or more" } else { "" });
    let peak = grid.peak.as_ref();
    let figures = [
        ("Current streak", current, String::new()),
        ("Longest streak", days(grid.longest_streak), format!("in {} weeks", grid.weeks)),
        (
            "Peak day",
            peak.map_or_else(|| "—".into(), |day| format_day(&day.date)),
            peak.map_or_else(String::new, |day| format_cost(day.cost_usd)),
        ),
    ];
    ui.columns(3, |columns| {
        for (column, (label, value, note)) in columns.iter_mut().zip(figures) {
            column.spacing_mut().item_spacing.y = 3.0;
            column.label(text(label, 11.0, palette.ink2));
            column.label(strong(value, 13.0, palette.ink));
            if !note.is_empty() {
                column.label(text(note, 11.0, palette.ink2));
            }
        }
    });
}

/// The month's spend against the budget, if there is one.
pub fn budget(ui: &mut Ui, palette: &Palette, state: &AppState) {
    let Some(month) = state.month else { return };
    let Some(status) = state.budget.and_then(|budget| budget_status(month.spent, budget)) else { return };
    let (fill, ink) = match status.level {
        BudgetLevel::Ok => (palette.meter, palette.ink2),
        BudgetLevel::Warn => (palette.warn, palette.warn_text),
        BudgetLevel::Over => (palette.crit, palette.crit_text),
    };
    let partial = if month.partial { "partial · " } else { "" };
    let reading = if status.level == BudgetLevel::Over {
        format!("{partial}{} over", format_cost(status.over_usd))
    } else {
        format!("{partial}{} spent", format_percent(status.ratio))
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let of = format!("{} of {}", format_cost(status.spent_usd), format_cost(status.budget_usd));
        spread(ui, text("Budget this month", 12.0, palette.ink), strong(of, 12.0, palette.ink));
        #[expect(clippy::cast_possible_truncation, reason = "a share of the budget, drawn in f32")]
        let share = status.ratio as f32;
        bar(ui, palette, 5.0, [(share, fill)], None);
        let forecast = month.forecast.map_or_else(String::new, |cost| format!("forecast {}", format_cost(cost)));
        spread(ui, text(reading, 11.0, ink), text(forecast, 11.0, palette.ink2));
    });
}

/// The providers turned off, whose cost the budget misses.
pub fn budget_gap(settings: &Settings) -> Option<String> {
    let off: Vec<&str> = settings.providers.iter().filter(|p| !p.enabled).map(|p| p.label.as_str()).collect();
    (!off.is_empty()).then(|| format!("Without what is turned off: {}", off.join(", ")))
}

pub fn span(period: Period) -> String {
    match period {
        Period::All => "yet".to_owned(),
        Period::Today => "today".to_owned(),
        period @ (Period::Week | Period::Month) => format!("in the last {}", period.label()),
    }
}

/// What an opened row holds, set apart from the rows around it.
pub fn inset(ui: &mut Ui, palette: &Palette, add: impl FnOnce(&mut Ui)) {
    EguiFrame::new()
        .fill(palette.card)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui);
        });
}

/// A provider's name and spend, one line of an opened row.
pub fn provider_spend_row(ui: &mut Ui, frame: &Frame<'_>, key: &str, label: &str, spend: &Spend) {
    let palette = frame.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        mark(ui, frame, key, 12.0);
        ui.label(text(label, 12.0, palette.ink2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(text(spend_reading(spend), 12.0, palette.ink));
        });
    });
}

/// A machine in the machine breakdown, worked out once per state and period.
pub struct Row {
    pub id: String,
    pub name: String,
    /// Its index in the state's machines.
    pub machine: usize,
    pub parts: Vec<(String, Spend)>,
    pub spend: Spend,
    pub daily: Vec<DailyUsage>,
    pub models: Vec<ModelUsage>,
}

fn row(state: &AppState, id: String, name: String, usages: &ProviderUsages, machine: usize, period: Period) -> Row {
    let keys: Vec<&str> = state.providers.iter().map(|p| p.key.as_str()).collect();
    let spends: Vec<_> =
        keys.iter().filter_map(|key| usages.get(*key).map(|usage| (*key, period_usage(usage, period)))).collect();
    let parts = spends
        .iter()
        .map(|(key, spend)| ((*key).to_owned(), Spend::from(*spend)))
        .filter(|(_, spend)| spend.tokens > 0.0)
        .collect();
    let mut models: Vec<&ModelUsage> = spends.iter().flat_map(|(_, spend)| &spend.models).collect();
    let by_spend = |a: &&ModelUsage, b: &&ModelUsage| by_cost_then_tokens(&Spend::from(*a), &Spend::from(*b));
    models.sort_by(by_spend);
    models.truncate(3);
    Row {
        id,
        name,
        machine,
        spend: total_spend(keys.iter().map(|k| usages.get(*k)), period),
        daily: combined_daily(keys.iter().map(|k| usages.get(*k)), 30),
        parts,
        models: models.into_iter().cloned().collect(),
    }
}

pub fn rows(state: &AppState, machines: &[MachineUsage], period: Period) -> Vec<Row> {
    let mut rows: Vec<Row> = machines
        .iter()
        .enumerate()
        .map(|(i, m)| row(state, format!("machine:{}", m.name), m.name.clone(), &m.providers, i, period))
        .collect();
    rows.sort_by(|a, b| by_cost_then_tokens(&a.spend, &b.spend));
    rows
}

/// Whether the machine's numbers are current, and its local time when that differs from here.
pub fn machine_status(ui: &mut Ui, model: &Model<'_>, palette: &Palette, machine: &MachineUsage) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (status, stale) = sync_status(model.clock, machine, model.now);
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.0, if stale { palette.warn } else { palette.ok });
        let here = if machine.current { "This machine · " } else { "" };
        let clock = zone_clock(model.clock, &machine.timezone, model.now);
        let meta = clock.map_or_else(|| format!("{here}{status}"), |clock| format!("{here}{status} · {clock} there"));
        ui.add(egui::Label::new(text(meta, 11.0, palette.ink2)).truncate())
            .on_hover_text(if machine.timezone.is_empty() { status } else { machine.timezone.clone() });
    });
}

/// The 30-day heatmap strip; one scale for every machine, so a busy day looks busy next to the others.
pub fn strip(ui: &mut Ui, palette: &Palette, daily: &[DailyUsage], peak: f64) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    let cell = (rect.width() - 2.0 * 29.0) / 30.0;
    let ramp = palette.ramp("all");
    let colors = [palette.track, ramp[0], ramp[1], ramp[2], ramp[3]];
    let pointer = response.hover_pos();
    for (index, day) in daily.iter().enumerate() {
        let level =
            if day.cost_usd > 0.0 { intensity_level(day.cost_usd, peak) } else { u8::from(day.has_unpriced_tokens) };
        #[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
        let x = rect.left() + index as f32 * (cell + 2.0);
        let cell_rect = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(cell, 8.0));
        ui.painter().rect_filled(cell_rect, CornerRadius::same(2), colors[usize::from(level)]);
        if pointer.is_some_and(|p| cell_rect.expand(1.0).contains(p)) {
            response.clone().on_hover_text_at_pointer(format!("{} · {}", format_day(&day.date), day_cost_label(day)));
        }
    }
    response.widget_info(|| {
        let busiest = daily.iter().fold(None::<&DailyUsage>, |best, day| {
            if day.cost_usd > best.map_or(0.0, |b| b.cost_usd) { Some(day) } else { best }
        });
        let label = busiest.map_or_else(
            || "Estimated cost per day, last 30 days, nothing priced".to_owned(),
            |day| {
                format!(
                    "Estimated cost per day, last 30 days, peak {} on {}",
                    format_cost(day.cost_usd),
                    format_day(&day.date)
                )
            },
        );
        WidgetInfo::labeled(Role::Image, true, label)
    });
}

/// The open row: each provider's spend and the machine's top models.
pub fn machine_details(ui: &mut Ui, period: Period, state: &AppState, frame: &Frame<'_>, row: &Row) {
    let palette = frame.palette;
    if row.parts.is_empty() {
        ui.label(text(format!("No usage · {}", period.label()), 12.0, palette.ink2));
    }
    for (key, spend) in &row.parts {
        let label = state.providers.iter().find(|p| &p.key == key).map_or(key.as_str(), |p| p.label.as_str());
        provider_spend_row(ui, frame, key, label, spend);
    }
    if !row.models.is_empty() {
        ui.label(text("Top models", 11.0, palette.ink2));
        for model in &row.models {
            spread(
                ui,
                text(&model.model, 12.0, palette.ink2),
                text(spend_reading(&Spend::from(model)), 12.0, palette.ink),
            );
        }
    }
}
