//! The popup, drawn from the service's state; what the user asks for comes back as [`Action`]s.

mod charts;
mod dashboard;
pub mod format;
pub mod icons;
mod notes;
mod pages;
mod settings_screen;
pub mod theme;
mod views;
mod widgets;
pub mod window;
mod wrapped;

use std::sync::Arc;

use aitrack_core::time::Clock;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Mesh, Rect, ScrollArea, Sense, Stroke, Ui, Vec2};

use self::format::{Period, UsageGrid, freshness_line};
use self::icons::{Glyph, ProviderMarks};
use self::theme::Palette;
use self::widgets::{IconButton, banner, closable_banner, icon_button, link, spin_angle, text};
use self::window::Page;
use crate::settings::Settings;
use crate::state::AppState;
use crate::system::SettingErrors;
use crate::usage::{LoadedUsage, UsageDetails};
use crate::whats_new;

pub const WIDTH: f32 = 340.0;
/// The height before the first layout measures the content.
pub const INITIAL_HEIGHT: f32 = 560.0;
const FOOTER_HEIGHT: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Limits,
    Usage,
}

/// What the Usage tab splits the period's spend by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Model,
    Project,
    Machine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Refresh,
    Sync,
    Save(Box<Settings>),
    /// The provider's own web page.
    OpenProviderPage(String),
    OpenWindow(Page),
    CloseWindow,
    Hide,
    Quit,
    CheckUpdate,
    InstallUpdate,
    ExportLogs,
    OpenReleaseNotes,
    StartDrag,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateCheck {
    #[default]
    Idle,
    Checking,
    Current,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    /// A newer version the latest release offers.
    pub available: Option<String>,
    /// How to get it when this install cannot update itself, as a `.deb` one cannot.
    pub manual: Option<String>,
    pub installing: bool,
    pub error: Option<String>,
    pub check: UpdateCheck,
}

impl UpdateStatus {
    /// How the banner and Settings describe the offered update, `name` being what they call it.
    fn offer(&self, name: &str) -> String {
        if self.installing {
            return format!("Installing {name}…");
        }
        if let Some(how) = &self.manual {
            return format!("{name} is available. {how}");
        }
        self.error.as_ref().map_or_else(|| format!("{name} is available"), |e| format!("Could not install {name}: {e}"))
    }

    /// The install action, unless one is running or could only fail.
    const fn install_label(&self) -> Option<&'static str> {
        if self.installing || self.manual.is_some() {
            None
        } else if self.error.is_some() {
            Some("Retry")
        } else {
            Some("Install and restart")
        }
    }
}

/// What the popup and the window both show.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub state: Arc<AppState>,
    pub settings: Settings,
    pub update: UpdateStatus,
    pub setting_errors: SettingErrors,
    pub settings_error: Option<String>,
    pub sync_note: Option<String>,
}

impl Shown {
    pub fn model<'a>(&'a self, clock: &'a Clock) -> Model<'a> {
        #[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
        let now = clock.now().as_millisecond() as f64;
        Model {
            state: &self.state,
            settings: &self.settings,
            clock,
            now,
            update: &self.update,
            setting_errors: &self.setting_errors,
            settings_error: self.settings_error.as_deref(),
            sync_note: self.sync_note.as_deref(),
        }
    }
}

/// [`Shown`] at one moment; read-only to the drawing code.
pub struct Model<'a> {
    pub state: &'a Arc<AppState>,
    pub settings: &'a Settings,
    pub clock: &'a Clock,
    pub now: f64,
    pub update: &'a UpdateStatus,
    pub setting_errors: &'a SettingErrors,
    pub settings_error: Option<&'a str>,
    /// The footer's note after a sync the user started.
    pub sync_note: Option<&'a str>,
}

/// A value built from one source, kept until the source or the rest of its key changes; the source is
/// held so its address cannot be reused by a newer one.
pub struct Memo<K, V, S = AppState> {
    slot: Option<(Arc<S>, K, Arc<V>)>,
}

impl<K, V, S> Default for Memo<K, V, S> {
    fn default() -> Self {
        Self { slot: None }
    }
}

impl<K: PartialEq, V, S> Memo<K, V, S> {
    pub fn get(&mut self, source: &Arc<S>, key: K, build: impl FnOnce() -> V) -> Arc<V> {
        if let Some((held, held_key, value)) = &self.slot
            && Arc::ptr_eq(held, source)
            && *held_key == key
        {
            return Arc::clone(value);
        }
        let value = Arc::new(build());
        self.slot = Some((Arc::clone(source), key, Arc::clone(&value)));
        value
    }
}

/// What the popup, or the window, remembers between frames.
pub struct View {
    pub period: Period,
    pub tab: Tab,
    pub by: By,
    pub open_row: Option<String>,
    /// Whether the open breakdown lists every row.
    pub show_all: bool,
    /// The year recapped; the newest until one is picked.
    pub wrapped_year: Option<i16>,
    pub shortcut: Option<String>,
    pub scroll_to_top: bool,
    grid: Memo<Period, UsageGrid>,
    year: Memo<(), UsageGrid>,
    details: Memo<(), UsageDetails, LoadedUsage>,
    machine_rows: Memo<Period, Vec<views::Row>>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            period: Period::Today,
            tab: Tab::Limits,
            by: By::Model,
            open_row: None,
            show_all: false,
            wrapped_year: None,
            shortcut: None,
            scroll_to_top: false,
            grid: Memo::default(),
            year: Memo::default(),
            details: Memo::default(),
            machine_rows: Memo::default(),
        }
    }
}

impl View {
    /// None until this run has read the usage.
    fn details(&mut self, state: &AppState) -> Option<Arc<UsageDetails>> {
        state.loaded.as_ref().map(|loaded| self.details.get(loaded, (), || loaded.details()))
    }
}

pub struct Frame<'a> {
    pub palette: Palette,
    pub marks: &'a ProviderMarks,
    pub actions: Vec<Action>,
}

impl Frame<'_> {
    fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    /// A settings change, saved right away like the renderer's `patch`.
    fn patch(&mut self, settings: &Settings, change: impl FnOnce(&mut Settings)) {
        let mut next = settings.clone();
        change(&mut next);
        if next != *settings {
            self.act(Action::Save(Box::new(next)));
        }
    }
}

/// Draws the whole popup; returns the actions and the height that shows everything without scrolling.
pub fn draw(
    ui: &mut Ui,
    view: &mut View,
    model: &Model<'_>,
    marks: &ProviderMarks,
    palette: Palette,
) -> (Vec<Action>, f32) {
    let mut frame = Frame { palette, marks, actions: Vec::new() };
    handle_keys(ui, view, model, &mut frame);
    let full = ui.max_rect();
    ui.painter().rect_filled(full, CornerRadius::ZERO, palette.surface);
    let body_height = full.height() - FOOTER_HEIGHT;
    let mut content_height = 0.0;
    ui.allocate_ui_with_layout(Vec2::new(full.width(), body_height), Layout::top_down(Align::Min), |ui| {
        let mut area = ScrollArea::vertical().max_height(body_height).auto_shrink([false, false]);
        if std::mem::take(&mut view.scroll_to_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        let output = area.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            ui.set_width(full.width());
            ui.set_max_width(full.width());
            body(ui, view, model, &mut frame);
        });
        content_height = output.content_size.y;
        let below = output.state.clamped_offset().y + output.inner_rect.height() < output.content_size.y - 1.0;
        if below {
            fade(ui, output.inner_rect, palette.surface);
        }
    });
    let footer = Rect::from_min_max(egui::pos2(full.left(), full.bottom() - FOOTER_HEIGHT), full.max);
    footer_bar(ui, model, &mut frame, footer);
    (frame.actions, content_height + FOOTER_HEIGHT)
}

/// The cue that more follows, since overlay scrollbars stay hidden until scrolling starts.
fn fade(ui: &Ui, rect: Rect, surface: Color32) {
    let band = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 28.0), rect.max);
    let mut mesh = Mesh::default();
    let clear = Color32::from_rgba_unmultiplied(surface.r(), surface.g(), surface.b(), 0);
    mesh.colored_vertex(band.left_top(), clear);
    mesh.colored_vertex(band.right_top(), clear);
    mesh.colored_vertex(band.right_bottom(), surface);
    mesh.colored_vertex(band.left_bottom(), surface);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

fn handle_keys(ui: &Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    let typing = ui.ctx().egui_wants_keyboard_input();
    let (escape, left, right) = ui.input(|i| {
        (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight))
    });
    if escape && !typing && !model.settings.keep_open {
        frame.act(Action::Hide);
    }
    if !typing && (left || right) {
        let tabs = dashboard::TABS;
        let index = tabs.iter().position(|(tab, _)| *tab == view.tab).unwrap_or(0);
        let step = if right { 1 } else { tabs.len() - 1 };
        view.tab = tabs[(index + step) % tabs.len()].0;
    }
}

/// A note with a link that asks for `action` again.
fn retry_banner(ui: &mut Ui, frame: &mut Frame<'_>, message: impl Into<String>, action: impl FnOnce() -> Action) {
    let palette = frame.palette;
    banner(ui, &palette, |ui| {
        ui.label(text(message, 12.0, palette.ink2));
        if link(ui, &palette, "Retry", true).clicked() {
            frame.act(action());
        }
    });
}

fn body(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    app_notices(ui, model, frame);
    if model.settings.compact {
        dashboard::compact(ui, model, frame);
    } else {
        dashboard::show(ui, view, model, frame);
    }
}

/// Everything that needs the user's attention, above a page; whether they asked for the release notes.
fn notices(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) -> bool {
    let state = model.state;
    let before = frame.actions.len();
    app_notices(ui, model, frame);
    if let Some(error) = &state.pull_error {
        retry_banner(ui, frame, error, || Action::Refresh);
    }
    if let Some(result) = state.sync_result.as_ref().filter(|r| !r.ok) {
        retry_banner(ui, frame, format!("Sync failed: {}", result.message), || Action::Sync);
    }
    if let Some(error) = &state.usage_error {
        retry_banner(ui, frame, format!("Could not read usage: {error}"), || Action::Refresh);
    }
    frame.actions[before..].contains(&Action::OpenWindow(Page::Notes))
}

/// What the app itself has to say: a failed save, an update, a new version.
fn app_notices(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    if let Some(error) = model.settings_error {
        retry_banner(ui, frame, format!("Could not save settings: {error}"), || {
            Action::Save(Box::new(model.settings.clone()))
        });
    }
    if let Some(version) = &model.update.available {
        let update = model.update;
        banner(ui, &palette, |ui| {
            ui.label(text(update.offer(&format!("opentrack {version}")), 12.0, palette.ink2));
            if update.install_label().is_some_and(|label| link(ui, &palette, label, true).clicked()) {
                frame.act(Action::InstallUpdate);
            }
        });
    } else if let Some(title) = whats_new::banner(model.settings) {
        let mut open = false;
        let closed = closable_banner(ui, &palette, |ui| {
            ui.label(text(title, 12.0, palette.ink2));
            open = link(ui, &palette, "What's new", true).clicked();
        });
        if open {
            frame.act(Action::OpenWindow(Page::Notes));
        }
        if open || closed {
            frame.patch(model.settings, whats_new::dismiss);
        }
    }
}

fn footer_bar(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>, rect: Rect) {
    let palette = frame.palette;
    let state = model.state;
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, palette.rule));
    let drag = ui.interact(rect, ui.scope_id().with("footer-drag"), Sense::drag());
    if model.settings.keep_open && drag.drag_started() {
        frame.act(Action::StartDrag);
    }
    let status = if state.syncing {
        "Syncing…".to_owned()
    } else if state.refreshing {
        "Updating…".to_owned()
    } else {
        model.sync_note.map_or_else(|| freshness_line(model.clock, state, model.now), str::to_owned)
    };
    let busy = state.syncing || state.refreshing;
    let spin = if state.refreshing { spin_angle(ui) } else { 0.0 };
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    inner.add_space(16.0);
    inner.spacing_mut().item_spacing.x = 4.0;
    inner.label(text(status, 11.5, palette.ink3));
    inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(10.0);
        if icon_button(ui, &palette, IconButton::new(Glyph::Sliders, "Settings")).clicked() {
            frame.act(Action::OpenWindow(Page::Settings));
        }
        if icon_button(
            ui,
            &palette,
            IconButton { enabled: !busy, rotation: spin, ..IconButton::new(Glyph::Refresh, "Refresh") },
        )
        .clicked()
        {
            frame.act(Action::Refresh);
        }
        let sync_label = state.sync_result.as_ref().map_or("Sync this machine (aitrack sync)", |r| r.message.as_str());
        let pulse = if state.syncing { 0.55 + 0.45 * crate::ui::widgets::phase(ui, 5.2).cos().abs() } else { 1.0 };
        let sync = ui.scope(|ui| {
            ui.set_opacity(pulse);
            icon_button(ui, &palette, IconButton { enabled: !busy, ..IconButton::new(Glyph::Sync, sync_label) })
        });
        if sync.inner.clicked() {
            frame.act(Action::Sync);
        }
        let compact = model.settings.compact;
        let label = if compact { "Full view" } else { "Compact view" };
        if icon_button(ui, &palette, IconButton { active: compact, ..IconButton::new(Glyph::Compact, label) }).clicked()
        {
            frame.patch(model.settings, |s| s.compact = !compact);
        }
    });
    if busy {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
}

#[cfg(test)]
mod tests {
    use super::UpdateStatus;

    #[test]
    fn offers_no_install_to_a_copy_that_cannot_update_itself() {
        let mut update = UpdateStatus { available: Some("9.0.0".into()), ..UpdateStatus::default() };
        assert_eq!(update.install_label(), Some("Install and restart"));
        assert_eq!(update.offer("9.0.0"), "9.0.0 is available");
        update.manual = Some("Use your package manager.".into());
        assert_eq!(update.install_label(), None);
        assert_eq!(update.offer("9.0.0"), "9.0.0 is available. Use your package manager.");
    }
}
