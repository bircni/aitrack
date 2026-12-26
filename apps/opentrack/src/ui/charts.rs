//! Charts drawn with the painter: columns per day and the heatmap.

use eframe::egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo};

use super::format::{UsageGrid, day_cost_label, format_cost, format_day};
use super::theme::Palette;

/// One column: its day, its parts from the baseline up, and what hovering says.
pub struct Column {
    pub label: String,
    pub parts: Vec<(f64, Color32)>,
    pub tip: String,
}

/// The next of 1, 2 or 5 times a power of ten that splits `peak` into at most four steps.
fn axis_step(peak: f64) -> f64 {
    let rough = peak / 4.0;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().find(|m| m * power >= rough).unwrap_or(10.0);
    step * power
}

fn axis_label(value: f64) -> String {
    if value >= 1.0 || value == 0.0 { format!("${}", super::format::format_number(value)) } else { format_cost(value) }
}

/// Stacked columns over a cost axis, labelled every `every` columns counted from the last one; `None`
/// draws the columns alone.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a few hundred columns and shares of at most 1, drawn in f32"
)]
pub fn columns(ui: &mut Ui, palette: &Palette, height: f32, columns: &[Column], every: Option<usize>, summary: &str) {
    const AXIS: f32 = 44.0;
    const LABELS: f32 = 18.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, summary));
    let plot = if every.is_some() {
        Rect::from_min_max(Pos2::new(rect.left() + AXIS, rect.top() + 6.0), rect.max - Vec2::new(0.0, LABELS))
    } else {
        rect
    };
    let total = |column: &Column| column.parts.iter().map(|(value, _)| value).sum::<f64>();
    let peak = columns.iter().map(total).fold(0.0, f64::max);
    let step = axis_step(if peak > 0.0 { peak } else { 1.0 });
    let steps = (peak / step).ceil().max(1.0);
    let top = if every.is_some() || peak <= 0.0 { step * steps } else { peak };
    let y = |value: f64| plot.bottom() - (value / top) as f32 * plot.height();
    let font = FontId::proportional(10.0);
    if every.is_none() {
        ui.painter().hline(plot.x_range(), plot.bottom() - 0.5, Stroke::new(1.0, palette.rule));
    }
    let ticks = if every.is_some() { steps as usize + 1 } else { 0 };
    for tick in 0..ticks {
        let value = tick as f64 * step;
        let line = y(value).round() + 0.5;
        ui.painter().hline(plot.x_range(), line, Stroke::new(1.0, palette.rule));
        let at = Pos2::new(plot.left() - 8.0, line);
        ui.painter().text(at, Align2::RIGHT_CENTER, axis_label(value), font.clone(), palette.ink2);
    }
    let slot = plot.width() / columns.len().max(1) as f32;
    let width = (slot - 2.0).clamp(1.0, 24.0);
    let hovered = response.hover_pos().filter(|p| plot.x_range().contains(p.x));
    for (index, column) in columns.iter().enumerate() {
        let left = plot.left() + index as f32 * slot;
        let hit = Rect::from_min_max(Pos2::new(left, plot.top()), Pos2::new(left + slot, plot.bottom()));
        let on = hovered.is_some_and(|p| p.x >= hit.left() && p.x < hit.right());
        if on {
            ui.painter().rect_filled(hit, CornerRadius::same(3), palette.raised);
        }
        let mut base = 0.0;
        let last = column.parts.iter().rposition(|(value, _)| *value > 0.0);
        for (part, (value, color)) in column.parts.iter().enumerate().filter(|(_, (value, _))| *value > 0.0) {
            let gap = if base > 0.0 { 1.0 } else { 0.0 };
            let bottom = y(base) - gap;
            base += value;
            let top = y(base).min(bottom - 1.0);
            let x = left + (slot - width) / 2.0;
            let shape = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + width, bottom));
            let round = if Some(part) == last { (width / 3.0).min(4.0) as u8 } else { 0 };
            ui.painter().rect_filled(shape, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, *color);
        }
        if every.is_some_and(|every| (columns.len() - 1 - index).is_multiple_of(every)) {
            let half = ui.painter().layout_no_wrap(column.label.clone(), font.clone(), palette.ink2).size().x / 2.0;
            let x = (left + slot / 2.0).clamp(plot.left() + half, plot.right() - half);
            ui.painter().text(
                Pos2::new(x, rect.bottom()),
                Align2::CENTER_BOTTOM,
                &column.label,
                font.clone(),
                palette.ink2,
            );
        }
        if on {
            response.clone().on_hover_text_at_pointer(&column.tip);
        }
    }
}

/// A column per week, Monday first.
pub fn heatmap(ui: &mut Ui, palette: &Palette, grid: &UsageGrid) {
    const LABELS: f32 = 26.0;
    const MONTHS: f32 = 14.0;
    let gap = if grid.weeks > 26 { 2.0 } else { 3.0 };
    #[expect(clippy::cast_precision_loss, reason = "a few dozen columns and rows")]
    let at = |index: usize, cell: f32| index as f32 * (cell + gap);
    let columns = grid.cells.last().map_or(1, |cell| cell.column + 1).max(grid.weeks);
    #[expect(clippy::cast_precision_loss, reason = "a few dozen columns")]
    let cell = (ui.available_width() - LABELS - gap * (columns - 1) as f32) / columns as f32;
    let size = Vec2::new(ui.available_width(), MONTHS + at(7, cell) - gap);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let origin = Pos2::new(rect.left() + LABELS, rect.top() + MONTHS);
    let ramp = palette.ramp("all");
    let font = FontId::proportional(9.5);
    for (column, month) in &grid.months {
        let place = Pos2::new(origin.x + at(*column, cell), rect.top());
        ui.painter().text(place, Align2::LEFT_TOP, *month, font.clone(), palette.ink2);
    }
    for (row, day) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
        let place = Pos2::new(rect.left(), origin.y + at(row, cell) + cell / 2.0);
        ui.painter().text(place, Align2::LEFT_CENTER, day, font.clone(), palette.ink2);
    }
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a quarter of a few points")]
    let radius = CornerRadius::same((cell / 4.0).min(3.0) as u8);
    let pointer = response.hover_pos();
    for day in &grid.cells {
        let min = Pos2::new(origin.x + at(day.column, cell), origin.y + at(day.row, cell));
        let square = Rect::from_min_size(min, Vec2::splat(cell));
        let color = if day.level == 0 { palette.track } else { ramp[usize::from(day.level - 1)] };
        ui.painter().rect_filled(square, radius, color);
        if pointer.is_some_and(|p| square.expand(gap / 2.0).contains(p)) {
            let tip = format!("{} · {}", format_day(&day.day.date), day_cost_label(&day.day));
            response.clone().on_hover_text_at_pointer(tip);
        }
    }
    response.widget_info(|| {
        let weeks = grid.weeks;
        let peak = grid.peak.as_ref().map_or_else(
            || "nothing priced".to_owned(),
            |day| format!("peak {} on {}", format_cost(day.cost_usd), format_day(&day.date)),
        );
        WidgetInfo::labeled(Role::Image, true, format!("Estimated cost per day, last {weeks} weeks, {peak}"))
    });
}

#[cfg(test)]
mod tests {
    use super::axis_step;

    #[test]
    fn steps_an_axis_by_round_amounts() {
        let steps = [0.03, 1.0, 9.0, 130.0, 1200.0].map(axis_step);
        for (step, want) in steps.into_iter().zip([0.01, 0.5, 5.0, 50.0, 500.0]) {
            assert!((step - want).abs() < 1e-9, "{step} is not {want}");
        }
    }
}
