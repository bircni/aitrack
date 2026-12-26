//! A calendar year as a recap, the same one `aitrack wrapped` prints.

use aitrack_core::data::wrapped::{Named, Wrapped};
use aitrack_core::display::format::fmt_count;
use aitrack_core::display::heatmap::stats::{format_month_label, format_peak_date};
use aitrack_core::display::wrapped::{cost_label, days_label, growth_label};
use eframe::egui::{self, Align2, CornerRadius, FontId, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo};

use super::dashboard::mark;
use super::format::format_percent;
use super::icons::Glyph;
use super::theme::Palette;
use super::widgets::{IconButton, bar, empty, fixed, icon_button, section, segmented, strong, text};
use super::{Frame, Model, Screen, View};

/// The years offered, as many as fit beside each other.
const YEARS: usize = 6;

pub fn show(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.set_min_height(48.0);
        if icon_button(ui, &palette, IconButton::new(Glyph::Back, "Back")).clicked() {
            view.screen = Screen::Dashboard;
        }
        ui.label(strong("Wrapped", 15.0, palette.ink));
    });
    let details = view.details(model.state);
    let recaps = details.as_ref().map_or(&[][..], |details| &details.wrapped);
    let Some(recap) = recaps.iter().find(|r| Some(r.year) == view.wrapped_year).or_else(|| recaps.first()) else {
        empty(ui, &palette, "No usage to recap yet.");
        return;
    };
    section(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if recaps.len() > 1 {
            let labels: Vec<(i16, String)> = recaps.iter().take(YEARS).map(|r| (r.year, r.year.to_string())).collect();
            let options: Vec<(i16, &str)> = labels.iter().map(|(year, label)| (*year, label.as_str())).collect();
            let mut year = recap.year;
            if segmented(ui, &palette, &mut year, &options) {
                view.wrapped_year = Some(year);
            }
            ui.add_space(4.0);
        }
        headline(ui, &palette, recap);
    });
    section(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        months(ui, &palette, recap);
        facts(ui, &palette, recap);
    });
    ranking(ui, frame, "Top models", &recap.models, recap.total.tokens);
    if recap.providers.len() > 1 {
        ranking(ui, frame, "Providers", &recap.providers, recap.total.tokens);
    }
}

fn headline(ui: &mut Ui, palette: &Palette, recap: &Wrapped) {
    let range = format!("{} to {}", format_peak_date(recap.from), format_peak_date(recap.to));
    ui.label(text(range, 11.0, palette.ink2));
    ui.label(strong(format!("{} tokens", fmt_count(recap.total.tokens)), 30.0, palette.ink));
    if let Some(cost) = cost_label(&recap.total) {
        ui.label(strong(cost, 14.0, palette.ink));
    }
    if let Some(growth) = growth_label(recap) {
        ui.label(text(growth, 12.0, palette.ink2));
    }
}

/// A column per month of the year, the busiest in the strongest colour.
fn months(ui: &mut Ui, palette: &Palette, recap: &Wrapped) {
    const HEIGHT: f32 = 72.0;
    const LABELS: f32 = 16.0;
    const GAP: f32 = 5.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT + LABELS), Sense::hover());
    let width = (rect.width() - 11.0 * GAP) / 12.0;
    let peak = recap.months.iter().map(|m| m.amount.tokens).max().unwrap_or(0);
    let ramp = palette.ramp("all");
    let pointer = response.hover_pos();
    let mut left = rect.left();
    for (index, initial) in ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"].into_iter().enumerate() {
        let column = Rect::from_min_size(Pos2::new(left, rect.top()), Vec2::new(width, HEIGHT));
        left += width + GAP;
        let below = Pos2::new(column.center().x, rect.bottom());
        ui.painter().text(below, Align2::CENTER_BOTTOM, initial, FontId::proportional(9.5), palette.ink2);
        let month = recap.months.get(index);
        #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
        let share = month.map_or(0.0, |m| m.amount.share_of(peak) as f32);
        let mut filled = column;
        filled.set_top(column.bottom() - if share > 0.0 { (HEIGHT * share).max(3.0) } else { 2.0 });
        let color = if share <= 0.0 {
            palette.track
        } else if share >= 1.0 {
            ramp[3]
        } else {
            ramp[1]
        };
        ui.painter().rect_filled(filled, CornerRadius::same(3), color);
        if let Some(month) = month.filter(|_| pointer.is_some_and(|p| column.expand(GAP / 2.0).contains(p))) {
            let cost = cost_label(&month.amount).map_or_else(String::new, |cost| format!(" · {cost}"));
            let tip = format!("{} · {} tokens{cost}", format_month_label(&month.month), fmt_count(month.amount.tokens));
            response.clone().on_hover_text_at_pointer(tip);
        }
    }
    response.widget_info(|| {
        let busiest = recap.months.iter().find(|m| m.amount.tokens == peak);
        let busiest = busiest.map_or_else(String::new, |m| format_month_label(&m.month));
        WidgetInfo::labeled(Role::Image, true, format!("Tokens per month, most in {busiest}"))
    });
}

fn facts(ui: &mut Ui, palette: &Palette, recap: &Wrapped) {
    let busiest = &recap.busiest_day;
    let day = format_peak_date(busiest.date);
    let day = day.split(',').next().unwrap_or_default().to_owned();
    let projects = if recap.project_count > 0 { recap.project_count.to_string() } else { "—".to_owned() };
    let facts = [
        ("Active days", recap.active_days.to_string(), format!("of {}", recap.calendar_days)),
        ("Longest streak", days_label(recap.longest_streak), String::new()),
        ("Busiest day", day, format!("{} tokens", fmt_count(busiest.amount.tokens))),
        ("Top weekday", recap.busiest_weekday.to_owned(), String::new()),
        ("Projects", projects, String::new()),
    ];
    for row in facts.chunks(3) {
        ui.columns(3, |columns| {
            for (column, (label, value, note)) in columns.iter_mut().zip(row) {
                column.spacing_mut().item_spacing.y = 3.0;
                column.label(text(*label, 11.0, palette.ink2));
                column.label(strong(value, 13.0, palette.ink));
                if !note.is_empty() {
                    column.label(text(note, 11.0, palette.ink2));
                }
            }
        });
    }
}

fn ranking(ui: &mut Ui, frame: &Frame<'_>, title: &str, items: &[Named], total: u64) {
    let palette = frame.palette;
    if items.is_empty() {
        return;
    }
    section(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(strong(title, 13.0, palette.ink));
        for item in items {
            let key = item.provider.unwrap_or_default();
            let share = item.amount.share_of(total);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                mark(ui, frame, key, 12.0);
                fixed(ui, 116.0, egui::Align::Min, text(&item.name, 13.0, palette.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    fixed(ui, 34.0, egui::Align::Max, strong(format_percent(share), 12.0, palette.ink));
                    #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
                    let part = (share as f32, palette.ramp(key)[2]);
                    let reading = format!("{} · {} tokens", item.name, fmt_count(item.amount.tokens));
                    let response = bar(ui, &palette, 6.0, [part], None);
                    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &reading));
                    response.on_hover_text(reading);
                });
            });
        }
    });
}
