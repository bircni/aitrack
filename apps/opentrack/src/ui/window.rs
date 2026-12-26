//! The dashboard window's frame: the sidebar, the page beside it and the keys that move between them.

use std::sync::Arc;

use aitrack_core::time::Clock;
use eframe::egui::{
    self, Align, Align2, CornerRadius, FontId, Key, Layout, Modifiers, Pos2, Rect, Role, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2, WidgetInfo,
};

use super::icons::{Glyph, ProviderMarks, paint_glyph, square};
use super::theme::{Palette, bold};
use super::widgets::{IconButton, icon_button, paint_focus, segmented, spin_angle, strong, text};
use super::{Action, Built, Frame, Memo, Model, Shown, View, notes, notices, pages, settings_screen, wrapped};
use crate::state::{AppState, UsageSummary};
use crate::usage::{LoadedUsage, Scope};

const SIDEBAR: f32 = 188.0;
const MARGIN: f32 = 28.0;
const MAX_WIDTH: f32 = 940.0;
const ITEM: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Overview,
    Trends,
    Models,
    Projects,
    Machines,
    Limits,
    Wrapped,
    Settings,
    Notes,
}

const PAGES: [(Page, &str, Glyph); 7] = [
    (Page::Overview, "Overview", Glyph::Grid),
    (Page::Trends, "Trends", Glyph::Trend),
    (Page::Models, "Models", Glyph::Layers),
    (Page::Projects, "Projects", Glyph::Folder),
    (Page::Machines, "Machines", Glyph::Laptop),
    (Page::Limits, "Limits", Glyph::Gauge),
    (Page::Wrapped, "Wrapped", Glyph::Calendar),
];

const KEYS: [Key; 7] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7];

impl Page {
    fn title(self) -> String {
        match self {
            Self::Settings => "Settings".into(),
            Self::Notes => format!("What's new in {}", crate::whats_new::VERSION),
            Self::Overview
            | Self::Trends
            | Self::Models
            | Self::Projects
            | Self::Machines
            | Self::Limits
            | Self::Wrapped => {
                PAGES.iter().find(|(page, ..)| *page == self).map_or_else(String::new, |(_, title, _)| (*title).into())
            }
        }
    }
}

/// What the window shows and remembers.
pub struct Pane {
    view: View,
    page: Page,
    shown: Shown,
    scope: Scope,
    /// The usage of the machines in the scope, and the state it goes into.
    scoped: (Memo<Scope, UsageSummary, LoadedUsage>, Memo<Scope, AppState>),
    marks: Arc<ProviderMarks>,
}

impl Pane {
    pub fn new(shown: Shown, marks: Arc<ProviderMarks>) -> Self {
        let view = View::default();
        Self { view, page: Page::default(), shown, scope: Scope::All, scoped: Default::default(), marks }
    }

    pub const fn go(&mut self, page: Page) {
        self.page = page;
        self.view.scroll_to_top = true;
        self.view.story = wrapped::Story::START;
    }

    /// Frees what was worked out for the pages, for a window that is closed.
    pub fn forget(&mut self) {
        self.view.built = Built::default();
        self.scoped = Default::default();
    }

    /// Whether anything changed.
    pub fn update(&mut self, shown: &Shown) -> bool {
        let changed = self.shown != *shown;
        if changed {
            self.shown = shown.clone();
        }
        changed
    }

    pub fn draw(&mut self, ui: &mut Ui) -> Vec<Action> {
        let palette = Palette::for_dark(ui.ctx().theme() == egui::Theme::Dark);
        let clock = Clock::system();
        self.draw_at(ui, palette, &clock)
    }

    pub fn draw_at(&mut self, ui: &mut Ui, palette: Palette, clock: &Clock) -> Vec<Action> {
        let marks = Arc::clone(&self.marks);
        let mut frame = Frame { palette, marks: &marks, actions: Vec::new() };
        self.keys(ui, &mut frame);
        let mut shown = self.shown.clone();
        let scopes = shown.state.loaded.as_ref().map_or_default(|loaded| loaded.scopes());
        if !scopes.contains(&self.scope) {
            self.scope = Scope::All;
        }
        self.view.tags =
            scopes.iter().filter_map(|s| if let Scope::Tag(tag) = s { Some(tag.clone()) } else { None }).collect();
        if self.scope != Scope::All
            && let Some(loaded) = &self.shown.state.loaded
        {
            let (part, state) = &mut self.scoped;
            let part = part.get(loaded, self.scope.clone(), || loaded.scoped(&self.scope).summary());
            shown.state = state.get(&self.shown.state, self.scope.clone(), || self.shown.state.narrowed(&part));
        }
        let model = shown.model(clock);
        let full = ui.max_rect();
        let side = Rect::from_min_size(full.min, Vec2::new(SIDEBAR, full.height()));
        let rest = Rect::from_min_max(Pos2::new(side.right(), full.top()), full.max);
        ui.painter().rect_filled(full, CornerRadius::ZERO, palette.surface);
        ui.painter().rect_filled(side, CornerRadius::ZERO, palette.card);
        ui.painter().vline(side.right(), side.y_range(), Stroke::new(1.0, palette.rule));
        self.sidebar(&mut ui.new_child(UiBuilder::new().id_salt("sidebar").max_rect(side)), &model, &mut frame);
        self.content(
            &mut ui.new_child(UiBuilder::new().id_salt("content").max_rect(rest)),
            &model,
            &scopes,
            &mut frame,
        );
        if model.state.syncing || model.state.refreshing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(15));
        }
        frame.actions
    }

    fn keys(&mut self, ui: &Ui, frame: &mut Frame<'_>) {
        let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key));
        for (key, (page, ..)) in KEYS.into_iter().zip(PAGES) {
            if pressed(key) {
                self.go(page);
            }
        }
        if pressed(Key::Comma) {
            self.go(Page::Settings);
        }
        if pressed(Key::R) {
            frame.act(Action::Refresh);
        }
        if pressed(Key::W) {
            frame.act(Action::CloseWindow);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
        let palette = frame.palette;
        let area = ui.max_rect().shrink2(Vec2::new(10.0, 14.0));
        let mut top = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
        top.spacing_mut().item_spacing.y = 2.0;
        for (page, label, glyph) in PAGES {
            if item(&mut top, &palette, glyph, label, self.page == page) {
                self.go(page);
            }
        }
        let mut bottom = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::bottom_up(Align::Min)));
        bottom.spacing_mut().item_spacing.y = 2.0;
        status(&mut bottom, model, frame);
        bottom.add_space(6.0);
        if item(&mut bottom, &palette, Glyph::Sliders, "Settings", self.page == Page::Settings) {
            self.go(Page::Settings);
        }
    }

    fn content(&mut self, ui: &mut Ui, model: &Model<'_>, scopes: &[Scope], frame: &mut Frame<'_>) {
        let area = ui.max_rect();
        let mut scroll = ScrollArea::vertical().id_salt(self.page.title()).auto_shrink([false, false]);
        if std::mem::take(&mut self.view.scroll_to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            let width = (area.width() - 2.0 * MARGIN).min(MAX_WIDTH);
            let left = area.left() + (area.width() - width) / 2.0;
            let column = Rect::from_min_size(Pos2::new(left, ui.cursor().top()), Vec2::new(width, f32::INFINITY));
            let mut inner = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
            inner.set_width(width);
            inner.spacing_mut().item_spacing = Vec2::new(8.0, 16.0);
            inner.add_space(8.0);
            self.page(&mut inner, model, scopes, frame);
            inner.add_space(8.0);
            ui.allocate_rect(Rect::from_min_max(area.min, inner.min_rect().max), Sense::hover());
        });
    }

    fn page(&mut self, ui: &mut Ui, model: &Model<'_>, scopes: &[Scope], frame: &mut Frame<'_>) {
        let palette = frame.palette;
        let view = &mut self.view;
        let by_period = matches!(self.page, Page::Models | Page::Projects | Page::Machines);
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(strong(self.page.title(), 20.0, palette.ink));
            if by_period {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| pages::period(ui, &palette, view));
            } else if self.page == Page::Trends {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    segmented(ui, &palette, &mut view.trend_days, &pages::TREND_SPANS);
                });
            }
        });
        let about_usage = by_period || matches!(self.page, Page::Overview | Page::Trends | Page::Wrapped);
        if about_usage && !scopes.is_empty() {
            scope_strip(ui, &palette, scopes, &mut self.scope);
        }
        notices(ui, model, frame);
        let view = &mut self.view;
        match self.page {
            Page::Overview => pages::overview(ui, view, model, frame),
            Page::Trends => pages::trends(ui, view, model, frame),
            Page::Models => pages::models(ui, view, model, frame),
            Page::Projects => pages::projects(ui, view, model, frame),
            Page::Machines => pages::machines(ui, view, model, frame),
            Page::Limits => {
                pages::limits(ui, model, frame);
                pages::limit_history(ui, model, frame);
            }
            Page::Wrapped => wrapped::show(ui, view, model, frame),
            Page::Settings => settings_screen::show(ui, view, model, frame),
            Page::Notes => notes::show(ui, frame),
        }
    }
}

/// Narrows every number on the page to the machines with one tag.
fn scope_strip(ui: &mut Ui, palette: &Palette, scopes: &[Scope], scope: &mut Scope) {
    let labels: Vec<String> = scopes
        .iter()
        .map(|scope| match scope {
            Scope::All => "ALL".to_owned(),
            Scope::Tag(tag) => tag.to_uppercase(),
            Scope::Untagged => "UNTAGGED".to_owned(),
        })
        .collect();
    let options: Vec<(usize, &str)> = labels.iter().map(String::as_str).enumerate().collect();
    let mut index = scopes.iter().position(|each| each == scope).unwrap_or(0);
    ScrollArea::horizontal().id_salt("scopes").show(ui, |ui| {
        if segmented(ui, palette, &mut index, &options) {
            scope.clone_from(&scopes[index]);
        }
    });
}

fn item(ui: &mut Ui, palette: &Palette, glyph: Glyph, label: &str, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ITEM), Sense::click());
    if selected || response.hovered() {
        let fill = if selected { palette.raised } else { Palette::mix(palette.raised, 0.6, palette.card) };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    }
    let color = if selected { palette.ink } else { palette.ink2 };
    paint_glyph(ui.painter(), square(Pos2::new(rect.left() + 18.0, rect.center().y), 16.0), glyph, color, 0.0);
    let at = Pos2::new(rect.left() + 34.0, rect.center().y);
    let font = if selected { FontId::new(13.0, bold()) } else { FontId::proportional(13.0) };
    ui.painter().text(at, Align2::LEFT_CENTER, label, font, color);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, label));
    paint_focus(ui, palette, &response, rect, 8);
    response.clicked()
}

fn status(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let state = model.state;
    let busy = state.syncing || state.refreshing;
    ui.horizontal(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let rotation = if state.refreshing { spin_angle(ui) } else { 0.0 };
            let refresh = IconButton { enabled: !busy, rotation, ..IconButton::new(Glyph::Refresh, "Refresh") };
            if icon_button(ui, &palette, refresh).clicked() {
                frame.act(Action::Refresh);
            }
            let sync =
                IconButton { enabled: !busy, ..IconButton::new(Glyph::Sync, "Sync this machine (aitrack sync)") };
            if icon_button(ui, &palette, sync).clicked() {
                frame.act(Action::Sync);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(8.0);
                let line = model.status();
                ui.add(egui::Label::new(text(&line, 11.0, palette.ink3)).truncate()).on_hover_text(line);
            });
        });
    });
}
