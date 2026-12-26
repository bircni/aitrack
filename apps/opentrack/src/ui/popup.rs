//! The popup: what runs out next, what was spent, and the way to the dashboard window.

use eframe::egui::{self, Align, Layout, Ui, Vec2};

use super::format::{
    Availability, Period, ShareBasis, Spend, by_urgency, empty_usage_guidance, format_cost, format_tokens, is_priced,
    spend_label, total_spend, usage_availability, usage_note,
};
use super::limits::{compact, mark, provider_limits};
use super::pages::{daily_chart, model_rows, share_of};
use super::views::budget;
use super::widgets::{bar, empty, fixed, link, section, spread, strong, text};
use super::window::Page;
use super::{Action, Frame, Model, app_notices, notices};

const TOP_MODELS: usize = 3;
const STRIP_DAYS: usize = 14;

pub fn show(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    if model.settings.compact {
        app_notices(ui, model, frame);
        compact(ui, model, frame);
        return;
    }
    notices(ui, model, frame);
    if state.providers.is_empty() {
        empty(ui, &palette, "No providers are turned on. Choose some in Settings.");
        return;
    }
    for provider in by_urgency(model.clock, &state.providers, model.now) {
        section(ui, &palette, |ui| provider_limits(ui, model, frame, provider));
    }
    section(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        spend(ui, model, frame);
        if link(ui, &palette, "Open dashboard", true).clicked() {
            frame.act(Action::OpenWindow(Page::Overview));
        }
    });
}

fn spend(ui: &mut Ui, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    match usage_availability(state) {
        Availability::Ready => {}
        Availability::Empty => {
            let labels: Vec<&str> = state.providers.iter().map(|p| p.label.as_str()).collect();
            ui.add(egui::Label::new(text(empty_usage_guidance(&labels), 12.0, palette.ink2)).wrap());
            return;
        }
        other @ (Availability::Loading | Availability::Failed | Availability::Off) => {
            ui.label(text(format!("{}.", usage_note(other)), 12.0, palette.ink2));
            return;
        }
    }
    ui.columns(3, |columns| {
        for (column, period) in columns.iter_mut().zip([Period::Today, Period::Week, Period::Month]) {
            let spend = total_spend(state.providers.iter().map(|p| p.usage.as_ref()), period);
            column.spacing_mut().item_spacing.y = 2.0;
            column.label(text(period.label(), 11.0, palette.ink2));
            let figure = if is_priced(&spend) { format_cost(spend.cost_usd) } else { "—".into() };
            column.add(egui::Label::new(strong(figure, 15.0, palette.ink)).truncate());
            let partial = if spend.has_cost && spend.has_unpriced_tokens { "partial · " } else { "" };
            let tokens = format!("{partial}{} tokens", format_tokens(spend.tokens));
            column.add(egui::Label::new(text(tokens, 11.0, palette.ink2)).truncate());
        }
    });
    daily_chart(ui, &palette, state, STRIP_DAYS, 40.0, None);
    budget(ui, &palette, state);
    let rows = model_rows(state, Period::Month);
    if !rows.is_empty() {
        spread(ui, text("Top models", 11.0, palette.ink2), text("30 days", 11.0, palette.ink2));
    }
    let basis = ShareBasis::new(rows.iter().map(|row| &row.2));
    for (key, name, spend) in rows.iter().take(TOP_MODELS) {
        model_row(ui, frame, key, name, &basis, spend);
    }
}

/// One line: the model, its share of the last 30 days as a bar, and its cost.
fn model_row(ui: &mut Ui, frame: &Frame<'_>, key: &str, name: &str, basis: &ShareBasis, spend: &Spend) {
    let palette = frame.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        mark(ui, frame, key, 12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let figure =
                if is_priced(spend) { spend_label(spend) } else { format!("{} tokens", format_tokens(spend.tokens)) };
            fixed(ui, 76.0, Align::Max, strong(figure, 12.0, palette.ink));
            ui.allocate_ui(Vec2::new(48.0, 5.0), |ui| {
                bar(ui, &palette, 5.0, [(share_of(basis, spend), palette.ramp(key)[2])], None)
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(text(name, 13.0, palette.ink)).truncate()).on_hover_text(name);
            });
        });
    });
}
