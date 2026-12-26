//! The window's pages about usage and limits.

use std::fmt::Write as _;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame as EguiFrame, Layout, Margin, Role, Sense, Stroke, Ui, Vec2,
    WidgetInfo,
};

use super::charts::{Column, columns, heatmap};
use super::dashboard::{mark, provider_limits};
use super::format::{
    Availability, INIT_HINT, Period, ShareBasis, Spend, UsageGrid, YEAR_WEEKS, by_cost_then_tokens, combined_daily,
    day_cost_label, empty_usage_guidance, format_cost, format_day, format_percent, format_tokens, is_priced,
    period_projects, period_usage, spend_label, total_spend, usage_availability, usage_grid, usage_note,
};
use super::icons::{Glyph, paint_glyph};
use super::theme::{Palette, bold};
use super::views::{self, machine_status, strip};
use super::widgets::{bar, fixed, link, paint_focus, segmented, strong, text};
use super::{Frame, Model, View};
use crate::state::{AppState, DailyUsage};

const CHART_DAYS: usize = 30;
const TOP_MODELS: usize = 5;

/// A block of a page; the window has room to set its blocks apart as cards.
pub fn card<R>(ui: &mut Ui, palette: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    EguiFrame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.rule))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui)
        })
        .inner
}

fn note(ui: &mut Ui, palette: &Palette, message: &str) {
    card(ui, palette, |ui| ui.add(egui::Label::new(text(message, 13.0, palette.ink2)).wrap()));
}

pub fn period(ui: &mut Ui, palette: &Palette, view: &mut View) {
    let options: Vec<(Period, &str)> = Period::ALL.iter().map(|period| (*period, period.label())).collect();
    if segmented(ui, palette, &mut view.period, &options) {
        view.open_row = None;
    }
}

/// Says why there is nothing to show yet; whether there is something.
fn ready(ui: &mut Ui, palette: &Palette, state: &AppState) -> bool {
    match usage_availability(state) {
        Availability::Ready => return true,
        Availability::Off => note(ui, palette, "No providers are turned on. Choose some in Settings."),
        Availability::Empty => {
            let labels: Vec<&str> = state.providers.iter().map(|p| p.label.as_str()).collect();
            note(ui, palette, &empty_usage_guidance(&labels));
        }
        other @ (Availability::Loading | Availability::Failed) => note(ui, palette, usage_note(other)),
    }
    false
}

/// `count` equal columns, each as tall as its content.
fn split(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.columns(count, |columns| {
            for (index, column) in columns.iter_mut().enumerate() {
                column.spacing_mut().item_spacing.x = 8.0;
                add(column, index);
            }
        });
    });
}

pub fn overview(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    if !ready(ui, &palette, state) {
        limits(ui, model, frame);
        return;
    }
    split(ui, Period::ALL.len(), |ui, index| tile(ui, &palette, state, Period::ALL[index]));
    for pair in state.providers.chunks(2) {
        split(ui, pair.len(), |ui, index| card(ui, &palette, |ui| provider_limits(ui, model, frame, &pair[index])));
    }
    card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(strong("Cost per day", 13.0, palette.ink));
            ui.label(text(format!("last {CHART_DAYS} days"), 12.0, palette.ink2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| legend(ui, &palette, state));
        });
        daily_chart(ui, &palette, state);
    });
    let grid = year(view, state);
    card(ui, &palette, |ui| {
        ui.label(strong("Activity", 13.0, palette.ink));
        heatmap(ui, &palette, &grid);
        views::stats(ui, &palette, &grid);
    });
    card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(strong("Top models", 13.0, palette.ink));
            ui.label(text("last 30 days", 12.0, palette.ink2));
        });
        let rows = model_rows(state, Period::Month);
        let basis = ShareBasis::new(rows.iter().map(|row| &row.2));
        for (key, name, spend) in rows.iter().take(TOP_MODELS) {
            top_row(ui, frame, key, name, &basis, spend);
        }
        if rows.is_empty() {
            ui.label(text("No model usage in the last 30 days.", 12.0, palette.ink2));
        }
    });
}

fn tile(ui: &mut Ui, palette: &Palette, state: &AppState, period: Period) {
    let spend = total_spend(state.providers.iter().map(|p| p.usage.as_ref()), period);
    card(ui, palette, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(text(period.label(), 12.0, palette.ink2));
        let figure = if is_priced(&spend) { format_cost(spend.cost_usd) } else { "—".into() };
        let wide = ui.painter().layout_no_wrap(figure.clone(), FontId::new(22.0, bold()), palette.ink).size().x;
        let size = 22.0 * (ui.available_width() / wide).min(1.0);
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 26.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(26.0);
            ui.add(egui::Label::new(strong(figure, size.floor(), palette.ink)).extend());
        });
        let partial = if spend.has_cost && spend.has_unpriced_tokens { "partial · " } else { "" };
        ui.label(text(format!("{partial}{} tokens", format_tokens(spend.tokens)), 11.0, palette.ink2));
    });
}

fn legend(ui: &mut Ui, palette: &Palette, state: &AppState) {
    ui.spacing_mut().item_spacing.x = 6.0;
    for provider in state.providers.iter().rev() {
        ui.label(text(&provider.label, 11.0, palette.ink2));
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().rect_filled(dot, CornerRadius::same(2), palette.ramp(&provider.key)[2]);
        ui.add_space(6.0);
    }
}

fn daily_chart(ui: &mut Ui, palette: &Palette, state: &AppState) {
    let series: Vec<(&str, Color32, Vec<DailyUsage>)> = state
        .providers
        .iter()
        .filter_map(|p| {
            Some((p.label.as_str(), palette.ramp(&p.key)[2], combined_daily([Some(p.usage.as_ref()?)], CHART_DAYS)))
        })
        .collect();
    let totals = combined_daily(state.providers.iter().map(|p| p.usage.as_ref()), CHART_DAYS);
    let on = |daily: &[DailyUsage], date: &str| daily.iter().find(|day| day.date == date).map_or(0.0, |d| d.cost_usd);
    let days: Vec<Column> = totals
        .iter()
        .map(|day| {
            let parts: Vec<(f64, Color32)> =
                series.iter().map(|(_, color, daily)| (on(daily, &day.date), *color)).collect();
            let mut tip = format!("{} · {}", format_day(&day.date), day_cost_label(day));
            for ((label, ..), (cost, _)) in series.iter().zip(&parts).filter(|(_, (cost, _))| *cost > 0.0) {
                let _ = write!(tip, "\n{label} {}", format_cost(*cost));
            }
            Column { label: format_day(&day.date), parts, tip }
        })
        .collect();
    let peak = totals.iter().max_by(|a, b| a.cost_usd.total_cmp(&b.cost_usd));
    let summary = peak.map_or_else(
        || "Estimated cost per day, nothing yet".to_owned(),
        |day| format!("Estimated cost per day, highest {} on {}", format_cost(day.cost_usd), format_day(&day.date)),
    );
    columns(ui, palette, 180.0, &days, 7, &summary);
}

/// A year of days once this run has read them, else the ones remembered from the last run.
fn year(view: &mut View, state: &std::sync::Arc<AppState>) -> std::sync::Arc<UsageGrid> {
    let details = view.details(state);
    view.year.get(state, (), || {
        let days = YEAR_WEEKS * 7;
        let daily = details.map_or_else(
            || combined_daily(state.providers.iter().map(|p| p.usage.as_ref()), days),
            |details| details.daily.clone(),
        );
        usage_grid(&daily, Period::All, YEAR_WEEKS)
    })
}

fn model_rows(state: &AppState, period: Period) -> Vec<(&str, &str, Spend)> {
    let mut rows: Vec<(&str, &str, Spend)> = state
        .providers
        .iter()
        .filter_map(|provider| provider.usage.as_ref().map(|usage| (provider.key.as_str(), usage)))
        .flat_map(|(key, usage)| {
            period_usage(usage, period).models.iter().map(move |m| (key, m.model.as_str(), Spend::from(m)))
        })
        .filter(|(.., spend)| spend.tokens > 0.0)
        .collect();
    rows.sort_by(|a, b| by_cost_then_tokens(&a.2, &b.2));
    rows
}

#[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
fn share_of(basis: &ShareBasis, spend: &Spend) -> f32 {
    if basis.total > 0.0 { (basis.measure(spend) / basis.total) as f32 } else { 0.0 }
}

fn top_row(ui: &mut Ui, frame: &Frame<'_>, key: &str, name: &str, basis: &ShareBasis, spend: &Spend) {
    let palette = frame.palette;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            mark(ui, frame, key, 13.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let figure = if is_priced(spend) {
                    spend_label(spend)
                } else {
                    format!("{} tokens", format_tokens(spend.tokens))
                };
                ui.label(strong(figure, 12.0, palette.ink));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(text(name, 13.0, palette.ink)).truncate()).on_hover_text(name);
                });
            });
        });
        bar(ui, &palette, 5.0, [(share_of(basis, spend), palette.ramp(key)[2])], None);
    });
}

const BAR: f32 = 150.0;
const SHARE: f32 = 48.0;
const TOKENS: f32 = 76.0;
const COST: f32 = 104.0;

fn table_head(ui: &mut Ui, palette: &Palette, what: &str, basis: &ShareBasis) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fixed(ui, COST, Align::Max, text("Est. cost", 11.0, palette.ink2));
            fixed(ui, TOKENS, Align::Max, text("Tokens", 11.0, palette.ink2));
            let of = if basis.by_cost { "of cost" } else { "of tokens" };
            fixed(ui, SHARE + BAR + 8.0, Align::Min, text(format!("Share {of}"), 11.0, palette.ink2));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.label(text(what, 11.0, palette.ink2)));
        });
    });
}

/// A table row; `open` makes it a button that folds what follows it.
struct Line<'a> {
    lead: &'a dyn Fn(&mut Ui),
    name: &'a str,
    muted: bool,
    spend: Spend,
    parts: Vec<(f32, Color32)>,
    open: Option<bool>,
}

fn line(ui: &mut Ui, palette: &Palette, basis: &ShareBasis, line: &Line<'_>) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, palette.rule));
    let row = ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        (line.lead)(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fixed(ui, COST, Align::Max, strong(spend_label(&line.spend), 13.0, palette.ink));
            fixed(ui, TOKENS, Align::Max, text(format_tokens(line.spend.tokens), 12.0, palette.ink2));
            let share = format_percent(f64::from(share_of(basis, &line.spend)));
            ui.allocate_ui(Vec2::new(BAR, 6.0), |ui| bar(ui, palette, 6.0, line.parts.iter().copied(), None));
            fixed(ui, SHARE, Align::Max, text(share, 12.0, palette.ink2));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let color = if line.muted { palette.ink2 } else { palette.ink };
                ui.add(egui::Label::new(text(line.name, 13.0, color)).truncate()).on_hover_text(line.name);
            });
        });
    });
    let Some(open) = line.open else { return false };
    let rect = row.response.rect;
    let response = ui.interact(rect, ui.scope_id().with(("line", line.name)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, open, line.name));
    paint_focus(ui, palette, &response, rect, 6);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn toggle(view: &mut View, id: &str) {
    view.open_row = if view.open_row.as_deref() == Some(id) { None } else { Some(id.to_owned()) };
}

fn chevron(ui: &mut Ui, palette: &Palette, open: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
    let turn = if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 };
    paint_glyph(ui.painter(), rect, Glyph::ChevronDown, palette.ink2, turn);
}

/// The line under a table that repeats its total, so every row's share has its whole.
fn total(ui: &mut Ui, palette: &Palette, state: &AppState, period: Period) {
    let spend = total_spend(state.providers.iter().map(|p| p.usage.as_ref()), period);
    let reading = format!("{} · {} tokens", spend_label(&spend), format_tokens(spend.tokens));
    ui.label(text(format!("{}: {reading}", period.label()), 12.0, palette.ink2));
}

pub fn models(ui: &mut Ui, view: &View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    if !ready(ui, &palette, model.state) {
        return;
    }
    let rows = model_rows(model.state, view.period);
    if rows.is_empty() {
        note(ui, &palette, &format!("No model usage {}.", views::span(view.period)));
        return;
    }
    let basis = ShareBasis::new(rows.iter().map(|row| &row.2));
    total(ui, &palette, model.state, view.period);
    card(ui, &palette, |ui| {
        table_head(ui, &palette, "Model", &basis);
        for (key, name, spend) in &rows {
            let parts = vec![(share_of(&basis, spend), palette.ramp(key)[2])];
            let lead = |ui: &mut Ui| mark(ui, frame, key, 14.0);
            let row = Line { lead: &lead, name, muted: false, spend: *spend, parts, open: None };
            line(ui, &palette, &basis, &row);
        }
    });
}

pub fn projects(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    if !ready(ui, &palette, model.state) {
        return;
    }
    let Some(details) = view.details(model.state) else {
        note(ui, &palette, "Projects show after the next refresh.");
        return;
    };
    let entries = period_projects(&details.projects, view.period);
    if entries.is_empty() {
        note(ui, &palette, &format!("No project usage {}.", views::span(view.period)));
        return;
    }
    let spends: Vec<Spend> = entries.iter().map(Spend::from).collect();
    let basis = ShareBasis::new(spends.iter());
    total(ui, &palette, model.state, view.period);
    card(ui, &palette, |ui| {
        table_head(ui, &palette, "Project", &basis);
        for (entry, spend) in entries.iter().zip(&spends) {
            let parts: Vec<(f32, Color32)> =
                entry.providers.iter().map(|p| (share_of(&basis, &Spend::from(p)), palette.ramp(&p.key)[2])).collect();
            let open = view.open_row.as_deref() == Some(&entry.project);
            let lead = |ui: &mut Ui| chevron(ui, &palette, open);
            let row = Line {
                lead: &lead,
                name: &entry.project,
                muted: entry.unattributed,
                spend: *spend,
                parts,
                open: Some(open),
            };
            if line(ui, &palette, &basis, &row) {
                toggle(view, &entry.project);
            }
            if open {
                views::inset(ui, &palette, |ui| {
                    for part in &entry.providers {
                        views::provider_spend_row(ui, frame, &part.key, &part.label, &Spend::from(part));
                    }
                });
            }
        }
    });
}

pub fn machines(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    if !ready(ui, &palette, state) {
        return;
    }
    let Some(details) = view.details(state) else {
        note(ui, &palette, "Machines show after the next refresh.");
        return;
    };
    let period = view.period;
    let rows = view.machine_rows.get(state, period, || views::rows(state, &details.machines, period));
    let basis = ShareBasis::new(rows.iter().map(|r| &r.spend));
    let peak = rows.iter().flat_map(|r| r.daily.iter().map(|d| d.cost_usd)).fold(0.0, f64::max);
    total(ui, &palette, state, period);
    for row in rows.iter() {
        let Some(machine) = details.machines.get(row.machine) else { continue };
        card(ui, &palette, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                let color = if machine.current { palette.focus } else { palette.ink2 };
                paint_glyph(ui.painter(), rect, Glyph::Laptop, color, 0.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(strong(spend_label(&row.spend), 14.0, palette.ink));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(strong(&row.name, 14.0, palette.ink)).truncate());
                    });
                });
            });
            machine_status(ui, model, &palette, machine);
            if !row.daily.is_empty() {
                strip(ui, &palette, &row.daily, peak);
            }
            let open = view.open_row.as_deref() == Some(&row.id);
            let label = if open { "Hide details" } else { "Details" };
            ui.horizontal(|ui| {
                let share = format_percent(f64::from(share_of(&basis, &row.spend)));
                let of = if basis.by_cost { "cost" } else { "tokens" };
                let reading = format!("{share} of {of} · {} tokens", format_tokens(row.spend.tokens));
                ui.label(text(reading, 12.0, palette.ink2));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link(ui, &palette, label, true).clicked() {
                        toggle(view, &row.id);
                    }
                });
            });
            if open {
                views::inset(ui, &palette, |ui| views::machine_details(ui, period, state, frame, row));
            }
        });
    }
    if details.machines.len() == 1 {
        let hint = format!("Run {INIT_HINT} with the same data repo on another machine to compare them here.");
        note(ui, &palette, &hint);
    }
}

pub fn limits(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    if model.state.providers.is_empty() {
        note(ui, &palette, "No providers are turned on. Choose some in Settings.");
    }
    for provider in &model.state.providers {
        card(ui, &palette, |ui| provider_limits(ui, model, frame, provider));
    }
}

/// Two cards of a page beside each other when there is room for both.
pub fn beside(ui: &mut Ui, mut left: impl FnMut(&mut Ui), mut right: impl FnMut(&mut Ui)) {
    split(ui, 2, |ui, index| if index == 0 { left(ui) } else { right(ui) });
}
