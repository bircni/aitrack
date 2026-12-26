//! A calendar year as a story to page through, from the recap `aitrack wrapped` prints.

use aitrack_core::data::compact::is_synthetic_model;
use aitrack_core::data::wrapped::{Named, Wrapped};
use aitrack_core::day::Day;
use aitrack_core::display::format::{days_label, fmt_count};
use aitrack_core::display::heatmap::stats::{format_month_label, format_peak_date};
use aitrack_core::display::wrapped::growth_label;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Key, Layout, Painter, Pos2, Rect, Role, Sense, Stroke,
    Ui, Vec2, WidgetInfo,
};

use super::format::{format_cost, format_day, format_percent, intensity_level};
use super::pages::card;
use super::theme::bold;
use super::widgets::{link, paint_focus, segmented, text};
use super::{Frame, Model, View};

/// The years offered, as many as fit beside each other.
const YEARS: usize = 6;

/// How long a slide takes to build up.
const BUILD_SECONDS: f64 = 1.1;

const INITIALS: [&str; 12] = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

const WHITE: Color32 = Color32::WHITE;

/// Which slide is shown, and since when.
#[derive(Clone, Copy, Debug, Default)]
pub struct Story {
    slide: usize,
    since: Option<f64>,
}

impl Story {
    pub const START: Self = Self { slide: 0, since: None };

    const fn at(slide: usize) -> Self {
        Self { slide, since: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slide {
    Tokens,
    Days,
    Model,
    Rhythm,
    Cost,
    Projects,
    Summary,
}

impl Slide {
    /// Dark enough for white text in either theme.
    const fn color(self) -> Color32 {
        match self {
            Self::Tokens => Color32::from_rgb(0x3a, 0x2b, 0xb8),
            Self::Days => Color32::from_rgb(0x0b, 0x5a, 0x4c),
            Self::Model => Color32::from_rgb(0xa0, 0x3a, 0x1a),
            Self::Rhythm => Color32::from_rgb(0x12, 0x3f, 0x86),
            Self::Cost => Color32::from_rgb(0x7a, 0x1d, 0x58),
            Self::Projects => Color32::from_rgb(0x8a, 0x1c, 0x34),
            Self::Summary => Color32::from_rgb(0x20, 0x20, 0x34),
        }
    }
}

fn slides(recap: &Wrapped) -> Vec<Slide> {
    let mut slides = vec![Slide::Tokens, Slide::Days];
    if !recap.models.is_empty() {
        slides.push(Slide::Model);
    }
    slides.push(Slide::Rhythm);
    if recap.total.cost_usd.is_some_and(|cost| cost > 0.0) {
        slides.push(Slide::Cost);
    }
    if recap.project_count > 0 {
        slides.push(Slide::Projects);
    }
    slides.push(Slide::Summary);
    slides
}

pub fn show(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &Frame<'_>) {
    let palette = frame.palette;
    let loaded = model.state.loaded.as_ref();
    let recaps = loaded.map_or_default(|loaded| view.built.wrapped.get(loaded, (), || loaded.wrapped()));
    let Some(recap) = recaps.iter().find(|r| Some(r.year) == view.wrapped_year).or_else(|| recaps.first()) else {
        card(ui, &palette, |ui| ui.label(text("No usage to recap yet.", 13.0, palette.ink2)));
        return;
    };
    let slides = slides(recap);
    let last = slides.len() - 1;
    let now = ui.input(|i| i.time);
    let shown = view.story.slide.min(last);
    let since = *view.story.since.get_or_insert(now);
    let progress = ((now - since) / BUILD_SECONDS).clamp(0.0, 1.0);
    if progress < 1.0 {
        ui.ctx().request_repaint();
    }
    // The page leaves room for the controls below the slide.
    let height = (ui.clip_rect().bottom() - ui.cursor().top() - 64.0).clamp(360.0, 600.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    #[expect(clippy::cast_possible_truncation, reason = "0 to 1, drawn in f32")]
    let grown = 1.0 - (1.0 - progress as f32).powi(3);
    let mut stage = Stage { painter: ui.painter_at(rect), rect, grown, said: Vec::new() };
    stage.backdrop(slides[shown], shown, slides.len());
    match slides[shown] {
        Slide::Tokens => tokens(&mut stage, recap),
        Slide::Days => days(&mut stage, recap),
        Slide::Model => models(&mut stage, recap),
        Slide::Rhythm => rhythm(&mut stage, recap),
        Slide::Cost => cost(&mut stage, recap),
        Slide::Projects => projects(&mut stage, recap),
        Slide::Summary => summary(&mut stage, recap),
    }
    let said = stage.said.join(". ");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
    paint_focus(ui, &palette, &response, rect, 16);

    let (left, right) = ui.input(|i| (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
    let mut go = None;
    if (response.clicked() || right) && shown < last {
        go = Some(shown + 1);
    } else if left && shown > 0 {
        go = Some(shown - 1);
    }
    ui.horizontal(|ui| {
        if recaps.len() > 1 {
            let labels: Vec<(i16, String)> = recaps.iter().take(YEARS).map(|r| (r.year, r.year.to_string())).collect();
            let options: Vec<(i16, &str)> = labels.iter().map(|(year, label)| (*year, label.as_str())).collect();
            let mut year = recap.year;
            if segmented(ui, &palette, &mut year, &options) {
                view.wrapped_year = Some(year);
                go = Some(0);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let (label, to) = if shown < last { ("Next", shown + 1) } else { ("Start over", 0) };
            if link(ui, &palette, label, true).clicked() {
                go = Some(to);
            }
            if link(ui, &palette, "Back", shown > 0).clicked() {
                go = Some(shown - 1);
            }
            ui.label(text(format!("{} of {}", shown + 1, slides.len()), 12.0, palette.ink2));
        });
    });
    if let Some(slide) = go {
        view.story = Story::at(slide);
        ui.ctx().request_repaint();
    }
}

/// A slide being painted; everything on it grows with `grown`, and `said` is what a screen reader gets.
struct Stage {
    painter: Painter,
    rect: Rect,
    grown: f32,
    said: Vec<String>,
}

const fn faint(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

/// Bright enough beside the white, on every slide's colour.
const SOFT: Color32 = Color32::from_rgba_premultiplied(205, 205, 205, 205);

impl Stage {
    fn backdrop(&self, slide: Slide, index: usize, count: usize) {
        let (rect, painter) = (self.rect, &self.painter);
        painter.rect_filled(rect, CornerRadius::same(16), slide.color());
        // Rings cross the straight part of the right edge only, as the painter cannot clip to a round corner.
        let centre = Pos2::new(rect.right() - rect.height() * 0.12, rect.center().y);
        for (ring, alpha) in [(0.44, 10), (0.33, 12), (0.21, 14)] {
            painter.circle_filled(centre, rect.height() * ring * (0.7 + 0.3 * self.grown), faint(alpha));
        }
        #[expect(clippy::cast_precision_loss, reason = "at most seven slides")]
        let width = (rect.width() - 48.0 + 6.0) / count as f32;
        let mut left = rect.left() + 24.0;
        for each in 0..count {
            let bar = Rect::from_min_size(Pos2::new(left, rect.top() + 18.0), Vec2::new(width - 6.0, 3.0));
            painter.rect_filled(bar, CornerRadius::same(1), faint(if each <= index { 230 } else { 60 }));
            left += width;
        }
    }

    /// The part below the progress bars.
    fn body(&self) -> Rect {
        Rect::from_min_max(self.rect.min + Vec2::new(40.0, 48.0), self.rect.max - Vec2::new(40.0, 32.0))
    }

    /// Text that is read out too, no wider than the body; returns the y below it.
    fn say(&mut self, at: Pos2, value: impl Into<String>, size: f32, color: Color32, family: FontFamily) -> f32 {
        let value = value.into();
        let room = self.body().right() - at.x;
        let wide = self.painter.layout_no_wrap(value.clone(), FontId::new(size, family.clone()), color).size().x;
        let font = FontId::new((size * (room / wide).min(1.0)).floor(), family);
        let galley = self.painter.layout_no_wrap(value.clone(), font, color);
        let bottom = at.y + galley.size().y;
        self.painter.galley(at, galley, color);
        self.said.push(value);
        bottom
    }

    /// A small line, a huge one and what follows from it; returns the y below.
    fn headline(&mut self, above: &str, hero: impl Into<String>, below: &[String]) -> f32 {
        let body = self.body();
        let y = self.say(body.min, above, 17.0, SOFT, FontFamily::Proportional);
        let size = (body.height() * 0.2).clamp(52.0, 92.0);
        let mut y = self.say(Pos2::new(body.left(), y + 2.0), hero, size, WHITE, bold()) + 4.0;
        for line in below {
            y = self.say(Pos2::new(body.left(), y), line, 16.0, WHITE, FontFamily::Proportional) + 4.0;
        }
        y
    }

    fn small(&self, at: Pos2, align: Align2, value: &str, color: Color32) {
        self.painter.text(at, align, value, FontId::proportional(11.0), color);
    }

    /// Columns that grow from the bottom of `area`, the tallest one in white with its value on top.
    fn columns(&self, area: Rect, values: &[f64], labels: &[&str], reading: impl Fn(f64) -> String) {
        const GAP: f32 = 8.0;
        let peak = values.iter().copied().fold(0.0, f64::max);
        #[expect(clippy::cast_precision_loss, reason = "at most twelve columns")]
        let width = (area.width() + GAP) / labels.len() as f32 - GAP;
        let plot = Rect::from_min_max(area.min + Vec2::new(0.0, 18.0), area.max - Vec2::new(0.0, 18.0));
        let mut left = area.left();
        let mut marked = false;
        for (index, label) in labels.iter().enumerate() {
            let value = values.get(index).copied().unwrap_or(0.0);
            #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
            let share = if peak > 0.0 { (value / peak) as f32 } else { 0.0 };
            let top = plot.bottom() - (plot.height() * share * self.grown).max(3.0);
            let column = Rect::from_min_max(Pos2::new(left, top), Pos2::new(left + width, plot.bottom()));
            let best = !marked && share >= 1.0;
            marked |= best;
            self.painter.rect_filled(column, CornerRadius::same(5), if best { WHITE } else { faint(90) });
            self.small(Pos2::new(column.center().x, area.bottom()), Align2::CENTER_BOTTOM, label, SOFT);
            if best {
                self.small(Pos2::new(column.center().x, top - 4.0), Align2::CENTER_BOTTOM, &reading(value), WHITE);
            }
            left += width + GAP;
        }
    }

    /// The room between `top` and the bottom of the body, `height` at most, standing on the bottom.
    fn lower(&self, top: f32, height: f32) -> Rect {
        let body = self.body();
        Rect::from_min_max(Pos2::new(body.left(), (body.bottom() - height).max(top + 14.0)), body.max)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a count on its way up to a real one, shown rounded"
)]
fn part_of(count: u64, grown: f32) -> u64 {
    if grown >= 1.0 { count } else { (count as f64 * f64::from(grown)) as u64 }
}

/// A 90,000-word novel at three words for four tokens.
const NOVEL: u64 = 120_000;

fn tokens(stage: &mut Stage, recap: &Wrapped) {
    let total = recap.total.tokens;
    let mut below = Vec::new();
    if total >= 2 * NOVEL {
        below.push(format!(
            "As much text as {} novels",
            aitrack_core::display::format::group_thousands(&(total / NOVEL).to_string())
        ));
    }
    let growth = recap.growth().zip(recap.previous).map(|(growth, before)| {
        // "512x" says less than where it started.
        if growth >= 9.0 {
            format!("Up from {} in the same days of {}", fmt_count(before.tokens), recap.year - 1)
        } else {
            growth_label(recap).unwrap_or_default()
        }
    });
    below.extend(growth);
    let y = stage.headline(&format!("Your {} in tokens", recap.year), fmt_count(part_of(total, stage.grown)), &below);
    #[expect(clippy::cast_precision_loss, reason = "token counts stay far below 2^53")]
    let months: Vec<f64> = recap.months.iter().map(|m| m.amount.tokens as f64).collect();
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "was a token count")]
    stage.columns(stage.lower(y, 240.0), &months, &INITIALS, |value| fmt_count(value as u64));
}

/// The longest run of days in a row: its first and last.
fn streak(days: &[(Day, u64)]) -> Option<(Day, Day)> {
    let mut best: Option<(Day, Day)> = None;
    let mut run: Option<(Day, Day)> = None;
    for (day, _) in days {
        run = Some(run.filter(|(_, end)| end.shift(1) == *day).map_or((*day, *day), |(start, _)| (start, *day)));
        let length = |run: Option<(Day, Day)>| run.map_or(0, |(start, end)| start.inclusive_days_to(end));
        if length(run) > length(best) {
            best = run;
        }
    }
    best
}

#[expect(clippy::cast_precision_loss, reason = "the weeks and days of a year; token counts far below 2^53")]
fn days(stage: &mut Stage, recap: &Wrapped) {
    const GAP: f32 = 2.5;
    let run = streak(&recap.days);
    let span = run.map_or_else(String::new, |(start, end)| {
        format!(", {} to {}", format_day(&start.to_string()), format_day(&end.to_string()))
    });
    let below = [
        format!("of {} days with an agent at work", recap.calendar_days),
        format!("Longest streak: {}{span}", days_label(recap.longest_streak)),
    ];
    let y = stage.headline("You showed up on", part_of(recap.active_days, stage.grown).to_string(), &below);
    let body = stage.body();
    let first = Day::year_start(recap.year).monday_of_week();
    let weeks = (first.inclusive_days_to(Day::year_end(recap.year)) as f32 / 7.0).ceil();
    let cell = ((body.width() + GAP) / weeks - GAP).min((body.bottom() - y - 34.0) / 7.0 - GAP).max(3.0);
    let top = body.bottom() - 7.0 * (cell + GAP);
    let place = |day: Day| {
        let index = first.inclusive_days_to(day) - 1;
        Pos2::new(body.left() + (index / 7) as f32 * (cell + GAP), top + (index % 7) as f32 * (cell + GAP))
    };
    let peak = recap.days.iter().map(|(_, tokens)| *tokens).max().unwrap_or(0) as f64;
    let mut used = recap.days.iter().peekable();
    let length = Day::year_start(recap.year).inclusive_days_to(Day::year_end(recap.year));
    for index in 0..length {
        let day = Day::year_start(recap.year).shift(index);
        let tokens = used.next_if(|(on, _)| *on == day).map_or(0, |(_, tokens)| *tokens);
        let reached = index as f32 <= stage.grown * length as f32;
        let level = if tokens > 0 && reached { intensity_level(tokens as f64, peak) } else { 0 };
        let color = [faint(22), faint(80), faint(130), faint(185), WHITE][usize::from(level)];
        let square = Rect::from_min_size(place(day), Vec2::splat(cell));
        stage.painter.rect_filled(square, CornerRadius::same(2), color);
        if day.date().day() == 1 {
            let name = &format_day(&day.to_string())[..3];
            stage.small(Pos2::new(square.left(), top - 4.0), Align2::LEFT_BOTTOM, name, SOFT);
        }
    }
}

fn models(stage: &mut Stage, recap: &Wrapped) {
    let Some(top) = recap.models.first() else { return };
    let share = format!("{} of all your tokens", format_percent(top.amount.share_of(recap.total.tokens)));
    let y = stage.headline("Your model of the year", top.name.clone(), &[share]);
    let area = stage.lower(y, 128.0);
    let heading = Pos2::new(area.left(), area.top());
    stage.say(heading, "Your favourite, month by month", 13.0, SOFT, FontFamily::Proportional);
    let row = Rect::from_min_max(area.min + Vec2::new(0.0, 26.0), area.max - Vec2::new(0.0, 18.0));
    let width = (row.width() + 5.0) / 12.0;
    let mut before: Option<&str> = None;
    let mut left = row.left();
    for (index, initial) in INITIALS.into_iter().enumerate() {
        let cell = Rect::from_min_size(Pos2::new(left, row.top()), Vec2::new(width - 5.0, row.height()));
        left += width;
        stage.small(Pos2::new(cell.center().x, area.bottom()), Align2::CENTER_BOTTOM, initial, SOFT);
        #[expect(clippy::cast_precision_loss, reason = "at most twelve months")]
        let reached = stage.grown * 12.0 >= index as f32;
        let named: Option<&Named> = recap.months.get(index).and_then(|m| m.model.as_ref()).filter(|_| reached);
        let favourite = named.is_some_and(|model| model.name == top.name);
        let (fill, ink) = if favourite {
            (WHITE, Slide::Model.color())
        } else {
            (faint(if named.is_some() { 60 } else { 22 }), WHITE)
        };
        stage.painter.rect_filled(cell, CornerRadius::same(6), fill);
        let Some(model) = named else { continue };
        let changed = before != Some(model.name.as_str());
        before = Some(&model.name);
        let family = if changed { bold() } else { FontFamily::Proportional };
        let wide =
            |word: &str| stage.painter.layout_no_wrap(word.to_owned(), FontId::new(11.5, family.clone()), ink).size().x;
        let longest = model.name.split(' ').map(wide).fold(1.0, f32::max);
        let font = FontId::new(11.5 * ((cell.width() - 6.0) / longest).min(1.0), family.clone()); // Words stay whole.
        let mut job = LayoutJob::simple(model.name.clone(), font, ink, cell.width() - 6.0);
        job.halign = Align::Center;
        let galley = stage.painter.layout_job(job);
        let at = Pos2::new(cell.center().x, cell.center().y - galley.size().y / 2.0);
        stage.painter.with_clip_rect(cell).galley(at, galley, ink);
    }
}

fn rhythm(stage: &mut Stage, recap: &Wrapped) {
    let busiest = &recap.busiest_day;
    let weekend = recap.weekdays[5] + recap.weekdays[6];
    let below = [
        format!("Your busiest day was {}: {} tokens", format_peak_date(busiest.date), fmt_count(busiest.amount.tokens)),
        format!("{} of your tokens fell on a weekend", format_percent(share(weekend, recap.total.tokens))),
    ];
    let y = stage.headline("Your strongest weekday", recap.busiest_weekday, &below);
    #[expect(clippy::cast_precision_loss, reason = "token counts stay far below 2^53")]
    let values = recap.weekdays.map(|tokens| tokens as f64);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "was a token count")]
    stage.columns(stage.lower(y, 240.0), &values, &WEEKDAYS, |value| fmt_count(value as u64));
}

fn cost(stage: &mut Stage, recap: &Wrapped) {
    let total = recap.total.cost_usd.unwrap_or(0.0);
    let months: Vec<f64> = recap.months.iter().map(|m| m.amount.cost_usd.unwrap_or(0.0)).collect();
    let priciest = recap.months.iter().zip(&months).max_by(|a, b| a.1.total_cmp(b.1));
    #[expect(clippy::cast_precision_loss, reason = "at most a year of days")]
    let mean = total / recap.active_days.max(1) as f64;
    let mut below = vec![format!("{} on a day you used it", format_cost(mean))];
    below.extend(priciest.map(|(month, _)| format!("{} was the priciest month", format_month_label(&month.month))));
    let partial = if recap.total.has_unpriced_tokens { ", as far as it has a price" } else { "" };
    let above = format!("At API prices that is an estimated{partial}");
    let y = stage.headline(&above, format_cost(total * f64::from(stage.grown)), &below);
    stage.columns(stage.lower(y, 240.0), &months, &INITIALS, format_cost);
}

/// Projects are counted, never named: a recap is made to be shown around.
fn projects(stage: &mut Stage, recap: &Wrapped) {
    let count = recap.project_count as u64;
    let below =
        if count == 1 { "repository, and all your attention" } else { "repositories got some of your attention" };
    let y = stage.headline("You worked in", part_of(count, stage.grown).to_string(), &[below.to_owned()]);
    let area = stage.lower(y, 150.0);
    stage.say(area.min, "Where the tokens went", 13.0, SOFT, FontFamily::Proportional);
    let bar = Rect::from_min_size(area.min + Vec2::new(0.0, 28.0), Vec2::new(area.width(), 40.0));
    stage.painter.rect_filled(bar, CornerRadius::same(6), faint(30));
    let mut left = bar.left();
    let mut named = 0;
    for (index, project) in recap.projects.iter().enumerate() {
        named += project.amount.tokens;
        #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
        let width = project.amount.share_of(recap.total.tokens) as f32 * bar.width() * stage.grown;
        let part = Rect::from_min_size(Pos2::new(left, bar.top()), Vec2::new((width - 3.0).max(1.0), bar.height()));
        left += width;
        let color = [WHITE, faint(200), faint(160), faint(120), faint(85)][index.min(4)];
        stage.painter.rect_filled(part, CornerRadius::same(6), color);
        if index == 0 && part.width() > 44.0 {
            let share = format_percent(project.amount.share_of(recap.total.tokens));
            let font = FontId::new(14.0, bold());
            stage.painter.text(part.center(), Align2::CENTER_CENTER, share, font, Slide::Projects.color());
        }
    }
    let first = recap.projects.first().map_or(0, |p| p.amount.tokens);
    let mut line = format!("{} went into a single one", format_percent(share(first, recap.total.tokens)));
    if recap.projects.len() > 2 {
        line = format!(
            "{line}, {} into the top {}",
            format_percent(share(named, recap.total.tokens)),
            recap.projects.len()
        );
    }
    stage.say(bar.left_bottom() + Vec2::new(0.0, 10.0), line, 14.0, WHITE, FontFamily::Proportional);
}

#[expect(clippy::cast_precision_loss, reason = "token counts stay far below 2^53")]
fn share(part: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { part as f64 / total as f64 }
}

/// What kind of year it was: the first that fits, the rarest first.
fn character(recap: &Wrapped) -> (&'static str, String) {
    let top = recap.models.first();
    let loyal = top.map_or(0.0, |model| model.amount.share_of(recap.total.tokens));
    let weekend = share(recap.weekdays[5] + recap.weekdays[6], recap.total.tokens);
    if recap.longest_streak >= 100 {
        ("The Unstoppable", format!("{} in a row", days_label(recap.longest_streak)))
    } else if weekend >= 0.4 {
        ("The Weekend Hacker", format!("{} of your tokens on weekends", format_percent(weekend)))
    } else if recap.project_count >= 25 {
        ("The Project Hopper", format!("{} repositories in one year", recap.project_count))
    } else if loyal >= 0.85 {
        ("The Loyalist", format!("{} on {}", format_percent(loyal), top.map_or("", |model| &model.name)))
    } else if recap.longest_streak >= 30 {
        ("The Streak Keeper", format!("{} in a row", days_label(recap.longest_streak)))
    } else {
        ("The Explorer", format!("{} active days", recap.active_days))
    }
}

fn summary(stage: &mut Stage, recap: &Wrapped) {
    let (title, because) = character(recap);
    let y = stage.headline(&format!("Your {} made you", recap.year), title, &[because]);
    let body = stage.body();
    let mut facts = vec![
        ("Tokens", fmt_count(recap.total.tokens)),
        ("Active days", format!("{} of {}", recap.active_days, recap.calendar_days)),
        ("Longest streak", days_label(recap.longest_streak)),
        ("Busiest day", format_day(&recap.busiest_day.date.to_string())),
    ];
    if let Some(cost) = recap.total.cost_usd {
        facts.insert(1, ("Est. cost", format_cost(cost)));
    }
    if recap.project_count > 0 {
        facts.push(("Projects", recap.project_count.to_string()));
    }
    let half = (body.width() - 32.0) / 2.0;
    let top = y + 18.0;
    stage.painter.hline(body.x_range(), top - 6.0, Stroke::new(1.0, faint(50)));
    let row = ((body.bottom() - top) / 3.0).min(76.0);
    for (index, (label, value)) in facts.into_iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "at most six facts")]
        let at = Vec2::new((index % 2) as f32 * half / 2.0, (index / 2) as f32 * row + 6.0);
        let y = stage.say(Pos2::new(body.left(), top) + at, label, 12.0, SOFT, FontFamily::Proportional);
        stage.say(Pos2::new(body.left() + at.x, y), value, 18.0, WHITE, bold());
    }
    let left = body.left() + half + 32.0;
    let models = recap.models.iter().filter(|model| !is_synthetic_model(&model.name));
    #[expect(clippy::cast_precision_loss, reason = "at most five models")]
    for (index, model) in models.enumerate() {
        let y = top + 8.0 + index as f32 * (row * 3.0 / 5.0);
        let share = model.amount.share_of(recap.total.tokens);
        stage.say(Pos2::new(left, y), &model.name, 13.0, WHITE, FontFamily::Proportional);
        let track = Rect::from_min_max(Pos2::new(left + 116.0, y + 5.0), Pos2::new(body.right() - 44.0, y + 12.0));
        stage.painter.rect_filled(track, CornerRadius::same(3), faint(35));
        #[expect(clippy::cast_possible_truncation, reason = "a share of at most 1, drawn in f32")]
        let width = (track.width() * share as f32 * stage.grown).max(4.0);
        let fill = Rect::from_min_size(track.min, Vec2::new(width, track.height()));
        stage.painter.rect_filled(fill, CornerRadius::same(3), WHITE);
        stage.say(Pos2::new(body.right() - 34.0, y), format_percent(share), 13.0, WHITE, bold());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_first_of_the_longest_streaks() {
        let day = |text: &str| Day::parse(text).unwrap();
        let days = ["2026-01-01", "2026-02-27", "2026-02-28", "2026-03-01", "2026-05-01", "2026-05-02", "2026-05-03"];
        let days = days.map(|text| (day(text), 1));
        assert_eq!(streak(&days), Some((day("2026-02-27"), day("2026-03-01"))));
        assert_eq!(streak(&[]), None);
    }
}
