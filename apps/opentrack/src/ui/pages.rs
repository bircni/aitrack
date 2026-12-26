//! The window's pages about usage and limits.

use std::fmt::Write as _;

use aitrack_core::data::trend::{Series, Trend};
use aitrack_core::providers::provider_label;
use aitrack_core::store::machine_tag::{MAX_TAG_CHARS, UPDATE_IT_FIRST, tidy_tag};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame as EguiFrame, Layout, Margin, Role, Sense, Stroke, Ui, Vec2,
    WidgetInfo,
};

use super::charts::{self, Column, Race, columns, heatmap};
use super::format::{
    Availability, INIT_HINT, Period, ShareBasis, Spend, by_cost_then_tokens, combined_daily, cost_or_tokens,
    day_cost_label, empty_usage_guidance, format_cost, format_day, format_duration, format_percent, format_tokens,
    partial_cost, partial_note, period_projects, period_usage, spend_figure, spend_label, total_spend,
    usage_availability, usage_grid, usage_note,
};
use super::icons::{Glyph, paint_glyph};
use super::limits::{mark, provider_limits};
use super::theme::{Palette, bold};
use super::views::{self, machine_status, strip};
use super::widgets::{bar, fixed, link, paint_focus, rule, segmented, strong, text};
use super::{Action, Frame, Model, TrendBy, View};
use crate::state::{AppState, DailyUsage, MachineUsage, ProjectProviderEntry};
use crate::usage::Trends;

const CHART_DAYS: usize = 30;
const TOP_MODELS: usize = 5;

/// What the trends page looks back; whole weeks where it draws weeks.
pub const TREND_SPANS: [(i64, &str); 3] = [(30, "30 days"), (90, "90 days"), (364, "52 weeks")];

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
        if !state.providers.is_empty() {
            limits(ui, model, frame);
        }
        return;
    }
    split(ui, Period::ALL.len(), |ui, index| tile(ui, &palette, state, Period::ALL[index]));
    if state.budget.is_some() && state.month.is_some() {
        card(ui, &palette, |ui| {
            views::budget(ui, &palette, state);
            let every = (!view.tags.is_empty()).then(|| "Covers every machine, whatever the tag".to_owned());
            for line in every.into_iter().chain(views::budget_gap(model.settings)) {
                ui.add(egui::Label::new(text(line, 11.0, palette.ink2)).truncate());
            }
        });
    }
    for pair in state.providers.chunks(2) {
        split(ui, pair.len(), |ui, index| card(ui, &palette, |ui| provider_limits(ui, model, frame, &pair[index])));
    }
    card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(strong("Cost per day", 13.0, palette.ink));
            ui.label(text(format!("last {CHART_DAYS} days"), 12.0, palette.ink2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| legend(ui, &palette, state));
        });
        daily_chart(ui, &palette, state, CHART_DAYS, 180.0, Some(7));
    });
    if let Some(loaded) = &state.loaded {
        let grid = view.built.year.get(loaded, (), || usage_grid(&loaded.year()));
        card(ui, &palette, |ui| {
            ui.label(strong("Activity", 13.0, palette.ink));
            heatmap(ui, &palette, &grid);
            views::stats(ui, &palette, &grid);
        });
    }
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
    let (figure, tokens) = spend_figure(&spend);
    figure_tile(ui, palette, period.label(), figure, &tokens);
}

fn figure_tile(ui: &mut Ui, palette: &Palette, label: &str, figure: String, below: &str) {
    card(ui, palette, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(text(label, 12.0, palette.ink2));
        let wide = ui.painter().layout_no_wrap(figure.clone(), FontId::new(22.0, bold()), palette.ink).size().x;
        let size = 22.0 * (ui.available_width() / wide).min(1.0);
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 26.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(26.0);
            ui.add(egui::Label::new(strong(figure, size.floor(), palette.ink)).extend());
        });
        ui.add(egui::Label::new(text(below, 11.0, palette.ink2)).truncate()).on_hover_text(below);
    });
}

/// `+12%`, or a dash where there is nothing to compare with.
fn change(now: f64, before: Option<f64>) -> String {
    let Some(before) = before.filter(|before| *before > 0.0) else { return "—".into() };
    let change = now / before - 1.0;
    let sign = if change < 0.0 { "−" } else { "+" };
    format!("{sign}{}", format_percent(change.abs()))
}

pub fn trends(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    if !ready(ui, &palette, model.state) {
        return;
    }
    let Some(loaded) = &model.state.loaded else {
        note(ui, &palette, "Trends show after the next refresh.");
        return;
    };
    let length = view.trend_days;
    let shown = view.built.trend.get(loaded, length, || loaded.trends(length));
    let Trends { trend, month, .. } = &*shown;
    let span = TREND_SPANS.iter().find(|(days, _)| *days == length).map_or("", |(_, label)| label);
    split(ui, 3, |ui, index| match index {
        0 => {
            let partial = partial_note(trend.partial);
            let below = trend.previous.map_or_else(
                || "Not enough history to compare".to_owned(),
                |before| {
                    let from = partial_cost(before, trend.previous_partial);
                    format!("{} from {from}", change(trend.cost, Some(before)))
                },
            );
            let label = format!("Last {span}");
            figure_tile(ui, &palette, &label, format_cost(trend.cost), &format!("{partial}{below}"));
        }
        1 => {
            #[expect(clippy::cast_precision_loss, reason = "at most a year of days")]
            let mean = trend.cost / length as f64;
            figure_tile(ui, &palette, "Per day", format_cost(mean), &format!("mean of the last {span}"));
        }
        _ => {
            let partial = partial_note(month.partial);
            let (label, figure, below) = month.forecast.map_or_else(
                || ("This month so far", month.spent, "A forecast needs a week of usage".to_owned()),
                |cost| ("This month, forecast", cost, format!("estimate · {} so far", format_cost(month.spent))),
            );
            figure_tile(ui, &palette, label, format_cost(figure), &format!("{partial}{below}"));
        }
    });
    let weekly = length > 90;
    card(ui, &palette, |ui| {
        let by = &mut view.trend_by;
        ui.horizontal(|ui| {
            ui.label(strong(if weekly { "Cost per week" } else { "Cost per day" }, 13.0, palette.ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                segmented(ui, &palette, by, &[(TrendBy::Model, "By model"), (TrendBy::Provider, "By provider")]);
            });
        });
        let layers = match *by {
            TrendBy::Model => model_layers(&palette, &shown),
            TrendBy::Provider => provider_layers(&palette, trend),
        };
        trend_chart(ui, &palette, trend, &layers, if weekly { 7 } else { 1 });
        layer_legend(ui, &palette, &layers);
    });
    card(ui, &palette, |ui| month_race(ui, &palette, model.state, &shown));
    beside(
        ui,
        |ui| movers(ui, frame, "Models", &shown.models, trend.previous.is_some()),
        |ui| movers(ui, frame, "Projects", &shown.projects, trend.previous.is_some()),
    );
}

/// One colour of the stacked chart.
struct Layer {
    name: String,
    color: Color32,
    days: Vec<f64>,
}

fn provider_layers(palette: &Palette, trend: &Trend) -> Vec<Layer> {
    let layers = trend.providers.iter().map(|p| Layer {
        name: provider_label(p.provider).to_owned(),
        color: palette.ramp(p.provider)[2],
        days: p.days.clone(),
    });
    layers.collect()
}

/// The leading models, each in its own colour, and the rest as one.
fn model_layers(palette: &Palette, trends: &Trends) -> Vec<Layer> {
    let mut layers: Vec<Layer> = Vec::new();
    for (key, color) in trends.leaders.iter().zip(palette.series()) {
        if let Some(series) = trends.models.iter().find(|s| s.provider == key.0 && s.name == key.1 && s.cost > 0.0) {
            layers.push(Layer { name: series.name.clone(), color, days: series.days.clone() });
        }
    }
    let mut rest = vec![0.0; trends.trend.providers.first().map_or(0, |p| p.days.len())];
    for series in trends.models.iter().filter(|s| !trends.leaders.iter().any(|l| l.0 == s.provider && l.1 == s.name)) {
        for (sum, cost) in rest.iter_mut().zip(&series.days) {
            *sum += cost;
        }
    }
    if rest.iter().any(|cost| *cost > 0.0) {
        layers.push(Layer { name: "Other".to_owned(), color: palette.ink3, days: rest });
    }
    layers
}

/// Each colour with its name and sum, so no hue has to be told apart by itself.
fn layer_legend(ui: &mut Ui, palette: &Palette, layers: &[Layer]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for layer in layers {
            let cost = format_cost(layer.days.iter().sum());
            let font = FontId::proportional(12.0);
            let wide = |value: &str| ui.painter().layout_no_wrap(value.to_owned(), font.clone(), palette.ink).size().x;
            // An entry moves to the next line as a whole.
            if ui.available_size_before_wrap().x < 9.0 + wide(&layer.name) + wide(&cost) + 14.0 {
                ui.end_row();
            }
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
            ui.painter().rect_filled(dot, CornerRadius::same(2), layer.color);
            ui.label(text(&layer.name, 12.0, palette.ink));
            ui.label(text(cost, 12.0, palette.ink2));
            ui.add_space(10.0);
        }
    });
}

/// How this month adds up against the last one, and where it is heading.
fn month_race(ui: &mut Ui, palette: &Palette, state: &AppState, trends: &Trends) {
    let (run, month) = (&trends.run, &trends.month);
    let spent = run.this.last().copied().unwrap_or(0.0);
    let by_now =
        run.this.len().checked_sub(1).and_then(|day| run.before.get(day).or_else(|| run.before.last())).copied();
    let reading = by_now.filter(|before| *before > 0.0).map_or_else(
        || format!("{} so far", format_cost(spent)),
        |before| {
            let more = if spent < before { "less" } else { "more" };
            format!("{} {more} than last month by this day", format_cost((spent - before).abs()))
        },
    );
    ui.horizontal(|ui| {
        ui.label(strong("This month", 13.0, palette.ink));
        ui.label(text(&reading, 12.0, palette.ink2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (name, color) in [("Last month", palette.ink3), ("This month", palette.series()[0])] {
                ui.label(text(name, 11.0, palette.ink2));
                let (key, _) = ui.allocate_exact_size(Vec2::new(12.0, 8.0), Sense::hover());
                ui.painter().hline(key.x_range(), key.center().y, Stroke::new(2.0, color));
                ui.add_space(6.0);
            }
        });
    });
    let race = Race {
        this: &run.this,
        before: &run.before,
        length: usize::try_from(run.length).unwrap_or(31),
        forecast: month.forecast,
        // It covers every machine, so it says nothing about some of them.
        budget: state.budget.filter(|_| state.month == Some(*month)),
    };
    charts::race(ui, palette, 190.0, &race, &format!("Cost of this month as it adds up: {reading}"));
}

/// How far a cost moved, from the middle to either side; without a comparison just how much it is.
fn change_bar(ui: &mut Ui, palette: &Palette, moved: f64, peak: f64, compared: bool) {
    const TRACK: f32 = 72.0;
    let (track, _) = ui.allocate_exact_size(Vec2::new(TRACK, 8.0), Sense::hover());
    #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
    let share = (moved.abs() / peak) as f32;
    let (from, room) = if compared { (track.center().x, TRACK / 2.0) } else { (track.left(), TRACK) };
    let to = if moved < 0.0 { from - (room * share).max(2.0) } else { from + (room * share).max(2.0) };
    let fill = egui::Rect::from_x_y_ranges(from.min(to)..=from.max(to), track.y_range());
    let color = if moved < 0.0 { palette.ink3 } else { palette.series()[0] };
    ui.painter().rect_filled(fill, CornerRadius::same(2), color);
    if compared {
        ui.painter().vline(from, track.expand(2.0).y_range(), Stroke::new(1.0, palette.ink3));
    }
}

/// What changed the most in cost, or what cost the most while there is nothing to compare with.
fn movers(ui: &mut Ui, frame: &Frame<'_>, what: &str, series: &[Series], compared: bool) {
    const ROWS: usize = 5;
    const AMOUNT: f32 = 84.0;
    let palette = frame.palette;
    let weight = |s: &Series| if compared { s.cost - s.previous } else { s.cost };
    let mut rows: Vec<&Series> = series.iter().filter(|s| weight(s).abs() >= 0.005).collect();
    rows.sort_by(|a, b| weight(b).abs().total_cmp(&weight(a).abs()));
    rows.truncate(ROWS);
    let peak = rows.first().map_or(1.0, |s| weight(s).abs());
    card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(strong(what, 13.0, palette.ink));
            let note = if compared { "biggest changes" } else { "by cost" };
            ui.label(text(note, 12.0, palette.ink2));
        });
        if rows.is_empty() {
            ui.label(text("Nothing to compare yet.", 12.0, palette.ink2));
        }
        let wide = ui.available_width() > 260.0; // A narrow window gives up the bars rather than the names.
        for row in rows {
            let moved = weight(row);
            let line = ui.horizontal(|ui| {
                if let Some(key) = row.provider {
                    mark(ui, frame, key, 13.0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sign = if !compared {
                        ""
                    } else if moved < 0.0 {
                        "−"
                    } else {
                        "+"
                    };
                    let amount = format!("{sign}{}", format_cost(moved.abs()));
                    fixed(ui, AMOUNT, Align::Max, strong(amount, 12.0, palette.ink));
                    if wide {
                        change_bar(ui, &palette, moved, peak, compared);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(text(&row.name, 13.0, palette.ink)).truncate());
                    });
                });
            });
            let was = if compared { format!(", {} before", format_cost(row.previous)) } else { String::new() };
            line.response.on_hover_text(format!("{} · {}{was}", row.name, format_cost(row.cost)));
        }
    });
}

/// A column per `step` days.
fn trend_chart(ui: &mut Ui, palette: &Palette, trend: &Trend, layers: &[Layer], step: usize) {
    let count = layers.first().map_or(0, |layer| layer.days.len().div_ceil(step));
    let bars: Vec<Column> = (0..count)
        .zip((0_i64..).step_by(step))
        .map(|(index, offset)| {
            let label = format_day(&trend.start.shift(offset).to_string());
            let parts = layers.iter().map(|layer| {
                let cost = layer.days.chunks(step).nth(index).map_or(0.0, |days| days.iter().sum());
                (layer.name.as_str(), cost, layer.color)
            });
            let parts: Vec<_> = parts.collect();
            let total = format_cost(parts.iter().map(|(_, cost, _)| cost).sum());
            let head = if step > 1 { format!("Week from {label} · {total}") } else { format!("{label} · {total}") };
            stacked(label, head, &parts)
        })
        .collect();
    let every = if step > 1 { 8 } else { (count / 4).max(1) };
    let summary = format!("Estimated cost from {} to {}, {}", trend.start, trend.end, format_cost(trend.cost));
    columns(ui, palette, 220.0, &bars, Some(every), &summary);
}

/// A chart column whose tip names each provider's part under `head`.
fn stacked(label: String, mut tip: String, parts: &[(&str, f64, Color32)]) -> Column {
    for (provider, cost, _) in parts.iter().filter(|(_, cost, _)| *cost > 0.0) {
        let _ = write!(tip, "\n{provider} {}", format_cost(*cost));
    }
    Column { label, parts: parts.iter().map(|(_, cost, color)| (*cost, *color)).collect(), tip }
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

/// Cost per day, stacked by provider; an axis when `every` says how often to name a day.
pub fn daily_chart(ui: &mut Ui, palette: &Palette, state: &AppState, days: usize, height: f32, every: Option<usize>) {
    let series: Vec<(&str, Color32, Vec<DailyUsage>)> = state
        .providers
        .iter()
        .filter_map(|p| {
            Some((p.label.as_str(), palette.ramp(&p.key)[2], combined_daily([Some(p.usage.as_ref()?)], days)))
        })
        .collect();
    let totals = combined_daily(state.providers.iter().map(|p| p.usage.as_ref()), days);
    let on = |daily: &[DailyUsage], date: &str| daily.iter().find(|day| day.date == date).map_or(0.0, |d| d.cost_usd);
    let days: Vec<Column> = totals
        .iter()
        .map(|day| {
            let parts: Vec<_> =
                series.iter().map(|(label, color, daily)| (*label, on(daily, &day.date), *color)).collect();
            let label = format_day(&day.date);
            stacked(label.clone(), format!("{label} · {}", day_cost_label(day)), &parts)
        })
        .collect();
    let peak = totals.iter().max_by(|a, b| a.cost_usd.total_cmp(&b.cost_usd));
    let summary = peak.map_or_else(
        || "Estimated cost per day, nothing yet".to_owned(),
        |day| format!("Estimated cost per day, highest {} on {}", format_cost(day.cost_usd), format_day(&day.date)),
    );
    columns(ui, palette, height, &days, every, &summary);
}

pub fn model_rows(state: &AppState, period: Period) -> Vec<(&str, &str, Spend)> {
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
pub fn share_of(basis: &ShareBasis, spend: &Spend) -> f32 {
    if basis.total > 0.0 { (basis.measure(spend) / basis.total) as f32 } else { 0.0 }
}

fn top_row(ui: &mut Ui, frame: &Frame<'_>, key: &str, name: &str, basis: &ShareBasis, spend: &Spend) {
    let palette = frame.palette;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            mark(ui, frame, key, 13.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(strong(cost_or_tokens(spend), 12.0, palette.ink));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(text(name, 13.0, palette.ink)).truncate()).on_hover_text(name);
                });
            });
        });
        bar(ui, &palette, 5.0, [(share_of(basis, spend), palette.ramp(key)[2])], None);
    });
}

/// A narrow window gives up bar rather than names.
fn bar_width(ui: &Ui) -> f32 {
    if ui.available_width() < 560.0 { 56.0 } else { 150.0 }
}

const SHARE: f32 = 48.0;
const TOKENS: f32 = 76.0;
const COST: f32 = 104.0;

fn table_head(ui: &mut Ui, palette: &Palette, what: &str, basis: &ShareBasis) {
    let bar = bar_width(ui);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fixed(ui, COST, Align::Max, text("Est. cost", 11.0, palette.ink2));
            fixed(ui, TOKENS, Align::Max, text("Tokens", 11.0, palette.ink2));
            let of = if basis.by_cost { "of cost" } else { "of tokens" };
            fixed(ui, SHARE + bar + 8.0, Align::Min, text(format!("Share {of}"), 11.0, palette.ink2));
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
    rule(ui, palette);
    let width = bar_width(ui);
    let row = ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        (line.lead)(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fixed(ui, COST, Align::Max, strong(spend_label(&line.spend), 13.0, palette.ink));
            fixed(ui, TOKENS, Align::Max, text(format_tokens(line.spend.tokens), 12.0, palette.ink2));
            let share = format_percent(f64::from(share_of(basis, &line.spend)));
            ui.allocate_ui(Vec2::new(width, 6.0), |ui| bar(ui, palette, 6.0, line.parts.iter().copied(), None));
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

/// An opened project's models with their share of it, in the columns of the table; the provider itself where they are not known.
fn project_models(ui: &mut Ui, frame: &Frame<'_>, basis: &ShareBasis, part: &ProjectProviderEntry, several: bool) {
    let palette = frame.palette;
    let lead = |ui: &mut Ui| {
        ui.add_space(21.0);
        mark(ui, frame, &part.key, 12.0);
    };
    let mut row = |name: &str, spend: Spend, muted: bool| {
        let parts = vec![(share_of(basis, &spend), palette.ramp(&part.key)[2])];
        line(ui, &palette, basis, &Line { lead: &lead, name, muted, spend, parts, open: None });
    };
    for model in &part.models {
        row(&model.model, Spend::from(model), false);
    }
    let known = part.models.iter().fold(Spend::default(), |sum, m| Spend {
        tokens: sum.tokens + m.tokens,
        cost_usd: sum.cost_usd + m.cost_usd,
        ..sum
    });
    if known.tokens < part.tokens {
        let rest = Spend {
            tokens: part.tokens - known.tokens,
            cost_usd: (part.cost_usd - known.cost_usd).max(0.0),
            has_cost: part.has_cost,
            has_unpriced_tokens: part.has_unpriced_tokens && part.models.iter().all(|m| !m.has_unpriced_tokens),
        };
        let name =
            if several { format!("{}, model not recorded", part.label) } else { "Model not recorded".to_owned() };
        row(&name, rest, true);
    }
}

pub fn projects(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    if !ready(ui, &palette, model.state) {
        return;
    }
    let Some(loaded) = &model.state.loaded else {
        note(ui, &palette, "Projects show after the next refresh.");
        return;
    };
    let projects = view.built.projects.get(loaded, (), || loaded.projects());
    let entries = period_projects(&projects, view.period);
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
                let own = ShareBasis::new([spend]);
                for part in &entry.providers {
                    project_models(ui, frame, &own, part, entry.providers.len() > 1);
                }
                ui.add_space(4.0);
            }
        }
    });
}

pub fn machines(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    if !ready(ui, &palette, state) {
        return;
    }
    let Some(loaded) = &state.loaded else {
        note(ui, &palette, "Machines show after the next refresh.");
        return;
    };
    let period = view.period;
    let machines = view.built.machines.get(loaded, (), || loaded.machines());
    let rows = view.built.machine_rows.get(state, period, || views::rows(state, &machines, period));
    let basis = ShareBasis::new(rows.iter().map(|r| &r.spend));
    let peak = rows.iter().flat_map(|r| r.daily.iter().map(|d| d.cost_usd)).fold(0.0, f64::max);
    total(ui, &palette, state, period);
    for row in rows.iter() {
        let Some(machine) = machines.get(row.machine) else { continue };
        card(ui, &palette, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                let color = if machine.current { palette.focus } else { palette.ink2 };
                paint_glyph(ui.painter(), rect, Glyph::Laptop, color, 0.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(strong(spend_label(&row.spend), 14.0, palette.ink));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(strong(&machine.name, 14.0, palette.ink)).truncate());
                        if let Some(tag) = &machine.tag {
                            chip(ui, &palette, &tag.to_uppercase());
                        }
                    });
                });
            });
            machine_status(ui, model, &palette, machine);
            if !row.daily.is_empty() {
                strip(ui, &palette, &row.daily, peak);
            }
            let id = format!("machine:{}", machine.name);
            let open = view.open_row.as_deref() == Some(&id);
            let label = if open { "Hide details" } else { "Details" };
            ui.horizontal(|ui| {
                let share = format_percent(f64::from(share_of(&basis, &row.spend)));
                let of = if basis.by_cost { "cost" } else { "tokens" };
                let reading = format!("{share} of {of} · {} tokens", format_tokens(row.spend.tokens));
                ui.label(text(reading, 12.0, palette.ink2));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link(ui, &palette, label, true).clicked() {
                        toggle(view, &id);
                    }
                    ui.add_space(8.0);
                    tag_link(ui, &palette, view, state, machine);
                });
            });
            tag_editor(ui, view, state, frame, machine);
            if open {
                views::inset(ui, |ui| views::machine_details(ui, period, state, frame, row));
            }
        });
    }
    if machines.len() == 1 {
        let hint = format!("Run {INIT_HINT} with the same data repo on another machine to compare them here.");
        note(ui, &palette, &hint);
    }
}

fn chip(ui: &mut Ui, palette: &Palette, label: &str) {
    EguiFrame::new()
        .fill(palette.raised)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| ui.label(strong(label, 10.0, palette.ink2)));
}

/// Opens the tag editor, or says why there is none. A machine that never synced has no file to name it in.
fn tag_link(ui: &mut Ui, palette: &Palette, view: &mut View, state: &AppState, machine: &MachineUsage) {
    if machine.last_updated.is_empty() {
        return;
    }
    if !machine.taggable {
        ui.label(text(UPDATE_IT_FIRST, 12.0, palette.ink3)).on_hover_text("Its aitrack is too old to read a tag");
    } else if state.tagging.as_ref() == Some(&machine.name) {
        ui.label(text("Saving tag…", 12.0, palette.ink3));
    } else if view.tag_edit.as_ref().is_none_or(|(name, _)| *name != machine.name) {
        let label = if machine.tag.is_some() { "Edit tag" } else { "Add tag" };
        if link(ui, palette, label, state.tagging.is_none()).clicked() {
            view.tag_edit = Some((machine.name.clone(), machine.tag.clone().unwrap_or_default()));
            ui.memory_mut(|memory| memory.request_focus(tag_field()));
        }
    }
}

fn tag_field() -> egui::Id {
    egui::Id::unique("tag")
}

fn tag_editor(ui: &mut Ui, view: &mut View, state: &AppState, frame: &mut Frame<'_>, machine: &MachineUsage) {
    let palette = frame.palette;
    if let Some((_, error)) = state.tag_error.as_ref().filter(|(name, _)| *name == machine.name) {
        ui.add(egui::Label::new(text(format!("Could not save the tag: {error}"), 12.0, palette.crit_text)).wrap());
    }
    let Some((name, mut draft)) = view.tag_edit.take_if(|(name, _)| *name == machine.name) else { return };
    let mut save = None;
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let edit = egui::TextEdit::singleline(&mut draft)
            .id(tag_field())
            .hint_text("work, personal, …")
            .char_limit(MAX_TAG_CHARS)
            .desired_width(180.0);
        let response = ui.add(edit);
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("Tag for {name}")));
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        cancel = escape;
        if link(ui, &palette, "Save", true).clicked() || (response.lost_focus() && enter) {
            save = Some(draft.clone());
        }
        if machine.tag.is_some() && link(ui, &palette, "Remove", true).clicked() {
            save = Some(String::new());
        }
        cancel |= link(ui, &palette, "Cancel", true).clicked();
        for tag in view.tags.iter().filter(|tag| Some(*tag) != machine.tag.as_ref()) {
            if link(ui, &palette, &tag.to_uppercase(), true).on_hover_text("Use this tag").clicked() {
                save = Some(tag.clone());
            }
        }
    });
    if let Some(tag) = save {
        frame.act(Action::SetTag(name, tidy_tag(&tag)));
    } else if !cancel {
        view.tag_edit = Some((name, draft));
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

/// How full each limit got in the windows that have reset since opentrack began to watch.
pub fn limit_history(ui: &mut Ui, model: &Model<'_>, frame: &Frame<'_>) {
    const WIDE: f32 = 116.0;
    if model.state.providers.is_empty() {
        return;
    }
    let palette = frame.palette;
    let history = &model.state.limits;
    let rows: Vec<_> = model
        .state
        .providers
        .iter()
        .flat_map(|p| history.tracks(&p.key).filter_map(move |track| Some((p, track, track.summary()?))))
        .collect();
    card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(strong("History", 13.0, palette.ink));
            ui.label(text("up to 180 days", 12.0, palette.ink2)).on_hover_text("Kept on this machine only");
            if !rows.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    fixed(ui, WIDE, Align::Max, text("Ran out early by", 11.0, palette.ink2));
                    fixed(ui, WIDE, Align::Max, text("Used up", 11.0, palette.ink2));
                    fixed(ui, TOKENS, Align::Max, text("Typical peak", 11.0, palette.ink2));
                });
            }
        });
        if rows.is_empty() {
            let empty = "Nothing yet. opentrack notes how full each limit gets while it runs, and shows it here once \
                         the limit has reset.";
            ui.add(egui::Label::new(text(empty, 12.0, palette.ink2)).wrap());
        }
        for (provider, track, summary) in rows {
            ui.horizontal(|ui| {
                mark(ui, frame, &provider.key, 14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let early = summary.early.map_or_else(|| "—".to_owned(), format_duration);
                    fixed(ui, WIDE, Align::Max, text(early, 12.0, palette.ink));
                    let hit = format!("{} of {}", summary.hit, summary.windows);
                    fixed(ui, WIDE, Align::Max, text(hit, 12.0, palette.ink));
                    let peak = format_percent(summary.peak / 100.0);
                    fixed(ui, TOKENS, Align::Max, strong(peak, 13.0, palette.ink));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(text(&track.label, 13.0, palette.ink)).truncate());
                    });
                });
            });
        }
    });
}

/// Two cards of a page beside each other.
pub fn beside(ui: &mut Ui, mut left: impl FnMut(&mut Ui), mut right: impl FnMut(&mut Ui)) {
    split(ui, 2, |ui, index| if index == 0 { left(ui) } else { right(ui) });
}
