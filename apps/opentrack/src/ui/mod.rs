//! The popup and the dashboard window, drawn from the service's state; what the user asks for comes back as [`Action`]s.

mod charts;
pub mod format;
pub mod icons;
mod limits;
mod notes;
mod pages;
mod popup;
mod settings_screen;
pub mod theme;
mod views;
mod widgets;
pub mod window;
mod wrapped;

use std::sync::{Arc, Weak};

use aitrack_core::data::wrapped::Wrapped;
use aitrack_core::time::Clock;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Mesh, Rect, Role, ScrollArea, Sense, Stroke, Ui, Vec2,
    WidgetInfo,
};

use self::format::{Period, UsageGrid, freshness_line};
use self::icons::{Glyph, ProviderMarks, paint_glyph, square};
use self::theme::{Palette, bold};
use self::widgets::{IconButton, banner, closable_banner, icon_button, link, paint_focus, spin_angle, text};
use self::window::Page;
use crate::settings::Settings;
use crate::state::{AppState, MachineUsage, ProjectUsages};
use crate::system::SettingErrors;
use crate::usage::{LoadedUsage, Trends};
use crate::whats_new;

pub const WIDTH: f32 = 340.0;
/// The height before the first layout measures the content.
pub const INITIAL_HEIGHT: f32 = 560.0;
const FOOTER_HEIGHT: f32 = 48.0;
const DASHBOARD_HEIGHT: f32 = 46.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Refresh,
    Sync,
    /// Names a machine, or clears its name.
    SetTag(String, Option<String>),
    /// The monthly budget in USD, or none.
    SetBudget(Option<f64>),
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

impl Model<'_> {
    /// What runs, how a sync ended or how old the numbers are.
    fn status(&self) -> String {
        if self.state.syncing {
            "Syncing…".to_owned()
        } else if self.state.refreshing {
            "Updating…".to_owned()
        } else {
            self.sync_note.map_or_else(|| freshness_line(self.clock, self.state, self.now), str::to_owned)
        }
    }
}

/// A value built from one source, kept until the source or the rest of its key changes. The source is
/// held weakly: that frees what is in it, but its address cannot be reused by a newer one.
pub struct Memo<K, V, S = AppState> {
    slot: Option<(Weak<S>, K, Arc<V>)>,
}

impl<K, V, S> Default for Memo<K, V, S> {
    fn default() -> Self {
        Self { slot: None }
    }
}

impl<K: PartialEq, V, S> Memo<K, V, S> {
    pub fn get(&mut self, source: &Arc<S>, key: K, build: impl FnOnce() -> V) -> Arc<V> {
        if let Some((held, held_key, value)) = &self.slot
            && std::ptr::eq(held.as_ptr(), Arc::as_ptr(source))
            && *held_key == key
        {
            return Arc::clone(value);
        }
        let value = Arc::new(build());
        self.slot = Some((Arc::downgrade(source), key, Arc::clone(&value)));
        value
    }
}

/// What the pages work out from a load, each when it is first looked at.
#[derive(Default)]
pub struct Built {
    year: Memo<(), UsageGrid, LoadedUsage>,
    projects: Memo<(), ProjectUsages, LoadedUsage>,
    machines: Memo<(), Vec<MachineUsage>, LoadedUsage>,
    machine_rows: Memo<Period, Vec<views::Row>>,
    trend: Memo<i64, Trends, LoadedUsage>,
    wrapped: Memo<(), Vec<Wrapped>, LoadedUsage>,
}

/// What the columns of the trends page are stacked by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrendBy {
    #[default]
    Model,
    Provider,
}

/// What the window remembers between frames.
pub struct View {
    pub period: Period,
    /// The days the trends page looks back.
    pub trend_days: i64,
    pub trend_by: TrendBy,
    pub open_row: Option<String>,
    /// The year recapped; the newest until one is picked.
    pub wrapped_year: Option<i16>,
    pub story: wrapped::Story,
    pub shortcut: Option<String>,
    /// The monthly budget as it is being typed.
    pub budget: Option<String>,
    pub scroll_to_top: bool,
    /// The machine whose tag is being edited, and the text so far.
    pub tag_edit: Option<(String, String)>,
    /// Every tag in use, whatever the pages are narrowed to.
    pub tags: Vec<String>,
    built: Built,
}

impl Default for View {
    fn default() -> Self {
        Self {
            period: Period::Month,
            trend_days: pages::TREND_SPANS[0].0,
            trend_by: TrendBy::default(),
            open_row: None,
            wrapped_year: None,
            story: wrapped::Story::default(),
            shortcut: None,
            budget: None,
            scroll_to_top: false,
            tag_edit: None,
            tags: Vec::new(),
            built: Built::default(),
        }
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

    /// A settings change, saved right away.
    fn patch(&mut self, settings: &Settings, change: impl FnOnce(&mut Settings)) {
        let mut next = settings.clone();
        change(&mut next);
        if next != *settings {
            self.act(Action::Save(Box::new(next)));
        }
    }
}

/// Draws the whole popup; returns the actions and the height that shows everything without scrolling.
pub fn draw(ui: &mut Ui, model: &Model<'_>, marks: &ProviderMarks, palette: Palette) -> (Vec<Action>, f32) {
    let mut frame = Frame { palette, marks, actions: Vec::new() };
    handle_keys(ui, model, &mut frame);
    let full = ui.max_rect();
    ui.painter().rect_filled(full, CornerRadius::ZERO, palette.surface);
    // The compact view has an icon for it in the footer instead.
    let button = if model.settings.compact { 0.0 } else { DASHBOARD_HEIGHT };
    let body_height = full.height() - FOOTER_HEIGHT - button;
    let mut content_height = 0.0;
    ui.allocate_ui_with_layout(Vec2::new(full.width(), body_height), Layout::top_down(Align::Min), |ui| {
        let area = ScrollArea::vertical().max_height(body_height).auto_shrink([false, false]);
        let output = area.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            ui.set_width(full.width());
            ui.set_max_width(full.width());
            popup::show(ui, model, &mut frame);
        });
        content_height = output.content_size.y;
        let below = output.state.clamped_offset().y + output.inner_rect.height() < output.content_size.y - 1.0;
        if below {
            fade(ui, output.inner_rect, palette.surface);
        }
    });
    let footer = Rect::from_min_max(egui::pos2(full.left(), full.bottom() - FOOTER_HEIGHT), full.max);
    if button > 0.0 {
        dashboard_button(ui, &mut frame, footer.translate(Vec2::new(0.0, -button)).with_max_y(footer.top()));
    }
    footer_bar(ui, model, &mut frame, footer);
    (frame.actions, content_height + FOOTER_HEIGHT + button)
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

fn handle_keys(ui: &Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let typing = ui.ctx().egui_wants_keyboard_input();
    if !typing && !model.settings.keep_open && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        frame.act(Action::Hide);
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

/// Everything that needs the user's attention, above a page.
fn notices(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let state = model.state;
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

/// The way to the window, always in sight below what scrolls.
fn dashboard_button(ui: &Ui, frame: &mut Frame<'_>, area: Rect) {
    const LABEL: &str = "Open dashboard";
    let palette = frame.palette;
    ui.painter().hline(area.x_range(), area.top(), Stroke::new(1.0, palette.rule));
    let rect = area.shrink2(Vec2::new(12.0, 7.0));
    let response = ui.interact(rect, ui.scope_id().with("dashboard"), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let share = if response.hovered() { 0.16 } else { 0.09 };
    ui.painter().rect_filled(rect, CornerRadius::same(8), Palette::mix(palette.ink, share, palette.surface));
    let galley = ui.painter().layout_no_wrap(LABEL.to_owned(), FontId::new(13.0, bold()), palette.ink);
    let left = rect.center().x - f32::midpoint(galley.size().x, 22.0);
    paint_glyph(ui.painter(), square(egui::pos2(left + 7.0, rect.center().y), 15.0), Glyph::Grid, palette.ink, 0.0);
    ui.painter().galley(egui::pos2(left + 22.0, rect.center().y - galley.size().y / 2.0), galley, palette.ink);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, LABEL));
    paint_focus(ui, &palette, &response, rect, 8);
    if response.clicked() {
        frame.act(Action::OpenWindow(Page::Overview));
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
    let busy = state.syncing || state.refreshing;
    let spin = if state.refreshing { spin_angle(ui) } else { 0.0 };
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    inner.add_space(16.0);
    inner.spacing_mut().item_spacing.x = 4.0;
    inner.label(text(model.status(), 11.5, palette.ink3));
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
        if compact && icon_button(ui, &palette, IconButton::new(Glyph::Grid, "Open dashboard")).clicked() {
            frame.act(Action::OpenWindow(Page::Overview));
        }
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
