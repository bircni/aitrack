//! The popup: placing and hiding the popup, routing background events to the UI, and carrying out
//! what the UI asks for.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use aitrack_core::output::Level;
use aitrack_core::time::Clock;
use eframe::egui::{self, Pos2, Vec2, ViewportCommand};
use raw_window_handle::HasWindowHandle;

use crate::background::{Background, Event, TrayImage};
use crate::instance::{Listener, Request};
use crate::panel::{PanelState, ToggleAction};
use crate::platform;
use crate::position::{Rect, window_bounds};
use crate::settings::Settings;
use crate::state::AppState;
use crate::system::{SettingErrors, System, notify, open_provider_page, open_release_notes};
use crate::tray::Tray;
use crate::ui::format::refresh_outcome;
use crate::ui::icons::ProviderMarks;
use crate::ui::theme::{Palette, install_fonts};
use crate::ui::window::Page;
use crate::ui::{Action, INITIAL_HEIGHT, Shown, UpdateCheck, UpdateStatus, View, WIDTH, draw};
use crate::updater::Updater;
use crate::window::Window;

/// How long the footer shows the outcome of a sync the user started.
const SYNC_NOTE_FOR: Duration = Duration::from_secs(6);

pub enum Msg {
    Toggle(Option<Rect>),
    /// Brings the popup forward.
    Show,
    Open(Page),
    CloseWindow,
    /// What the window was asked for; it has no other way to reach the app.
    Act(Action),
    Refresh,
    Quit,
    State(Arc<AppState>),
    Settings(Box<Settings>),
    /// A numbered save's normalized settings, or why it failed.
    Saved(u64, Result<Box<Settings>, String>),
    LaunchAtLogin(Option<String>),
    Alert {
        title: String,
        body: String,
    },
    Tray(TrayImage),
    UpdateFound(Option<String>),
    UpdateCheckFailed(String),
    UpdateInstallFailed(String),
}

/// Sends to the UI thread and wakes it, hidden or not.
#[derive(Clone)]
pub struct Bus {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Bus {
    pub fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        // Not the current viewport, which is the window while it draws.
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Sync,
    Refresh,
}

pub struct App {
    background: Arc<Background>,
    data_dir: PathBuf,
    rx: Receiver<Msg>,
    bus: Bus,
    saves: Sender<(u64, Settings)>,
    /// The newest save sent, so an older one's outcome is ignored.
    save_seq: u64,
    shown: Shown,
    view: View,
    marks: Arc<ProviderMarks>,
    window: Window,
    panel: PanelState,
    /// Whether the popup is meant to be on screen.
    visible: bool,
    /// Shown, waiting for a frame laid out at its content; `true` places it at the tray first.
    /// eframe shows the window after its first frame; the app starts in the tray.
    started: bool,
    /// Content height in points, as last laid out.
    content_height: f32,
    tray: Tray,
    system: System,
    /// What the theme and OS hooks were last set from.
    applied: Option<Settings>,
    updater: Updater,
    /// What the user started, so its outcome is reported when it ends.
    user_run: Option<Run>,
    /// Until when the outcome of the user's sync is shown.
    sync_note_until: Option<Instant>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        background: Arc<Background>,
        data_dir: PathBuf,
        listener: Listener,
        request: Option<Request>,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        let fresh = crate::whats_new::is_fresh(&data_dir);
        install_fonts(&ctx);
        let (tx, rx) = channel();
        let bus = Bus { tx, ctx: ctx.clone() };
        let show_bus = bus.clone();
        crate::instance::listen(listener, request, move |request| {
            show_bus.send(Msg::Open(if request == Request::Settings { Page::Settings } else { Page::Overview }));
        });
        let tray = Tray::new(&bus, background.log());
        let system = System::new(&bus, background.log());
        let updater = Updater::new(background.log().clone());
        updater.watch(bus.clone());
        let events = bus.clone();
        background.start(move |event| {
            events.send(match event {
                Event::State(state) => Msg::State(state),
                Event::Settings(settings) => Msg::Settings(Box::new(settings.clone())),
                Event::Alert { title, body } => Msg::Alert { title: title.into(), body: body.into() },
                Event::Tray(image) => Msg::Tray(image),
            });
        });
        let saved = bus.clone();
        let save_count = background.saver(move |seq, result| saved.send(Msg::Saved(seq, result.map(Box::new))));
        platform::round_corners(cc);
        let shown = Shown {
            state: Arc::new(background.service.state()),
            settings: background.service.settings(),
            update: UpdateStatus { manual: crate::updater::manual_update(), ..UpdateStatus::default() },
            setting_errors: SettingErrors::default(),
            settings_error: None,
            sync_note: None,
        };
        let marks = Arc::new(ProviderMarks::load(&ctx));
        let mut app = Self {
            window: Window::new(&data_dir, bus.clone(), shown.clone(), Arc::clone(&marks)),
            shown,
            background,
            data_dir,
            rx,
            bus,
            saves: save_count,
            save_seq: 0,
            view: View::default(),
            marks,
            panel: PanelState::default(),
            visible: false,
            started: false,
            content_height: INITIAL_HEIGHT,
            tray,
            system,
            applied: None,
            updater,
            user_run: None,
            sync_note_until: None,
        };
        app.apply_settings(&ctx, cc);
        if let Some(settings) = crate::whats_new::on_start(&app.shown.settings, fresh) {
            app.act(&ctx, cc, Action::Save(Box::new(settings)));
        }
        app
    }

    fn work_area(ctx: &egui::Context, point: Option<(i32, i32)>) -> (Rect, f32) {
        platform::work_area(point).unwrap_or_else(|| {
            let (size, scale) = ctx.input(|i| {
                let viewport = i.viewport();
                (
                    viewport.monitor_size.unwrap_or(Vec2::new(1920.0, 1080.0)),
                    viewport.native_pixels_per_point.unwrap_or(1.0),
                )
            });
            #[expect(clippy::cast_possible_truncation, reason = "monitor sizes in pixels, far inside i32")]
            let rect = Rect { x: 0, y: 0, width: (size.x * scale) as i32, height: (size.y * scale) as i32 };
            (rect, scale)
        })
    }

    /// Size and position for the content height: at the tray for a popup, grown in place when kept open,
    /// on the screen the kept-open window was dragged to.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "window and screen coordinates in pixels: far inside i32 and exact in f32"
    )]
    fn place(&self, ctx: &egui::Context, in_place: bool) {
        let window_scale = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
        let kept = in_place.then(|| ctx.input(|i| i.viewport().outer_rect)).flatten();
        let tray = self.panel.tray;
        let point = kept.map_or_else(
            || tray.map(|t| (t.x + t.width / 2, t.y + t.height / 2)),
            |r| Some(((r.center().x * window_scale) as i32, (r.center().y * window_scale) as i32)),
        );
        let (work, scale) = Self::work_area(ctx, point);
        let position_scale = platform::position_scale(scale, window_scale);
        let kept_at =
            kept.map(|r| ((r.left() * position_scale).round() as i32, (r.top() * position_scale).round() as i32));
        let width = (WIDTH * scale).round() as i32;
        let height = (self.content_height * scale).round() as i32;
        let bounds = window_bounds(tray, kept_at, work, width, height, platform::TRAY_ON_TOP);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(bounds.width as f32, bounds.height as f32) / scale));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(
            Pos2::new(bounds.x as f32, bounds.y as f32) / position_scale,
        ));
    }

    fn show(&mut self, ctx: &egui::Context) {
        // eframe runs no UI frames for a hidden window, so it is placed with the last measured height and
        // shown here; the next frame refits it if the content changed.
        if !self.panel.floating || !self.visible {
            self.place(ctx, false);
        }
        self.visible = true;
        self.panel.shown();
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn quit(&self) -> ! {
        self.window.remember();
        std::process::exit(0)
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn apply_settings(&mut self, ctx: &egui::Context, window: &impl HasWindowHandle) {
        if self.applied.as_ref() == Some(&self.shown.settings) {
            return;
        }
        let old = self.applied.replace(self.shown.settings.clone());
        let theme = match self.shown.settings.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "dark" => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        };
        ctx.set_theme(theme);
        ctx.set_visuals_of(egui::Theme::Light, Palette::for_dark(false).visuals());
        ctx.set_visuals_of(egui::Theme::Dark, Palette::for_dark(true).visuals());
        let settings = &self.shown.settings;
        if old.as_ref().is_none_or(|old| old.keep_open != settings.keep_open) {
            self.panel.floating = settings.keep_open;
            platform::show_in_taskbar(window, settings.keep_open);
        }
        if old.as_ref().is_none_or(|old| old.launch_at_login != settings.launch_at_login) {
            self.system.set_launch_at_login(settings.launch_at_login);
        }
        if old.as_ref().is_none_or(|old| old.global_shortcut != settings.global_shortcut) {
            self.shown.setting_errors.global_shortcut = self.system.set_shortcut(&settings.global_shortcut);
            if let Some(error) = &self.shown.setting_errors.global_shortcut {
                self.background.log().later(Level::Warn, format!("shortcut failed: {error}"));
            }
        }
    }

    /// An equal state keeps the one the UI's caches were built from.
    fn on_state(&mut self, state: Arc<AppState>) {
        if *state == *self.shown.state {
            return;
        }
        let was_busy = self.shown.state.syncing || self.shown.state.refreshing;
        if was_busy && !(state.syncing || state.refreshing) {
            match self.user_run.take() {
                Some(Run::Sync) => {
                    if let Some(result) = state.sync_result.as_ref().filter(|r| r.ok) {
                        self.shown.sync_note = Some(result.message.clone());
                        self.sync_note_until = Some(Instant::now() + SYNC_NOTE_FOR);
                    }
                }
                Some(Run::Refresh) => {
                    self.background.log().later(Level::Info, format!("refresh asked: {}", refresh_outcome(&state)));
                }
                _ => {}
            }
        }
        self.shown.state = state;
    }

    fn receive(&mut self, ctx: &egui::Context, window: &impl HasWindowHandle) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Toggle(tray) => match self.panel.toggle(self.visible, tray, Instant::now()) {
                    ToggleAction::Hide => self.hide(ctx),
                    ToggleAction::Show => self.show(ctx),
                    ToggleAction::Ignore => {}
                },
                Msg::Show => self.show(ctx),
                Msg::Open(page) => self.window.open(ctx, page),
                Msg::CloseWindow => self.window.close(ctx),
                Msg::Act(action) => self.act(ctx, window, action),
                Msg::Refresh => self.background.refresh_in_background(true),
                Msg::Quit => self.quit(),
                Msg::State(state) => self.on_state(state),
                // Edits a failed save left pending are newer than what another machine shared.
                Msg::Settings(settings) if self.shown.settings_error.is_none() => {
                    self.shown.settings = *settings;
                    self.apply_settings(ctx, window);
                }
                Msg::Saved(seq, result) if seq == self.save_seq => match result {
                    Ok(saved) => {
                        self.shown.settings_error = None;
                        if *saved != self.shown.settings {
                            self.shown.settings = *saved;
                            self.apply_settings(ctx, window);
                        }
                    }
                    Err(error) => self.shown.settings_error = Some(error),
                },
                Msg::Settings(_) | Msg::Saved(..) => {}
                Msg::LaunchAtLogin(error) => {
                    if let Some(error) = &error {
                        self.background.log().later(Level::Warn, format!("launch-at-login failed: {error}"));
                    }
                    self.shown.setting_errors.launch_at_login = error;
                }
                Msg::Alert { title, body } => notify(self.background.log().clone(), title, body),
                Msg::Tray(image) => self.tray.set(image),
                Msg::UpdateFound(version) => {
                    self.shown.update.check = if version.is_some() { UpdateCheck::Idle } else { UpdateCheck::Current };
                    if version.is_none() {
                        self.shown.update.error = None;
                    }
                    self.shown.update.available = version;
                }
                Msg::UpdateCheckFailed(error) => self.shown.update.check = UpdateCheck::Failed(error),
                Msg::UpdateInstallFailed(error) => {
                    self.shown.update.installing = false;
                    self.shown.update.error = Some(error);
                }
            }
        }
    }

    fn act(&mut self, ctx: &egui::Context, window: &impl HasWindowHandle, action: Action) {
        match action {
            Action::Refresh => {
                self.user_run = Some(Run::Refresh);
                self.background.refresh_in_background(true);
            }
            Action::Sync => {
                self.user_run = Some(Run::Sync);
                self.background.sync_in_background();
            }
            Action::SetTag(machine, name) => self.background.tag_in_background(machine, name),
            Action::SetBudget(monthly) => self.background.set_budget_in_background(monthly),
            Action::Save(settings) => {
                self.save_seq += 1;
                let _ = self.saves.send((self.save_seq, (*settings).clone()));
                self.shown.settings = *settings;
                self.apply_settings(ctx, window);
            }
            Action::OpenProviderPage(provider) => {
                if let Err(error) = open_provider_page(&provider) {
                    let event = format!("dashboard-open failed provider={provider}: {error}");
                    self.background.log().later(Level::Warn, event);
                }
            }
            Action::Hide => self.hide(ctx),
            Action::OpenWindow(page) => self.window.open(ctx, page),
            Action::CloseWindow => self.window.close(ctx),
            Action::Quit => self.quit(),
            Action::CheckUpdate => {
                self.shown.update.check = UpdateCheck::Checking;
                let (updater, bus) = (self.updater.clone(), self.bus.clone());
                std::thread::spawn(move || updater.check(&bus, true));
            }
            Action::InstallUpdate => {
                self.shown.update.installing = true;
                self.shown.update.error = None;
                self.updater.install(self.bus.clone());
            }
            Action::OpenReleaseNotes => {
                if let Err(error) = open_release_notes() {
                    self.background.log().later(Level::Warn, format!("release-notes-open failed: {error}"));
                }
            }
            Action::ExportLogs => {
                crate::logs::export(
                    self.data_dir.clone(),
                    crate::logs::archive_name(&Clock::system()),
                    self.bus.clone(),
                );
            }
            Action::StartDrag => ctx.send_viewport_cmd(ViewportCommand::StartDrag),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.started {
            self.started = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.receive(ctx, frame);
        // Focus changes, not the polled flag: that one can be stale from before the window was hidden.
        let changes: Vec<bool> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| if let egui::Event::WindowFocused(f) = e { Some(*f) } else { None })
                .collect()
        });
        for focused in changes {
            if self.panel.blurred(self.visible, focused, Instant::now()) {
                self.hide(ctx);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            // Quitting is the tray's job; Alt+F4 or the taskbar's Close only dismiss the window.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide(ctx);
        }
        if let Some(until) = self.sync_note_until {
            if let Some(left) = until.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(left);
            } else {
                self.sync_note_until = None;
                self.shown.sync_note = None;
            }
        }
        self.window.update(ctx, &self.shown);
        if self.visible {
            // The footer's age and reset countdowns move on their own.
            ctx.request_repaint_after(Duration::from_secs(15));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.window.register(&ctx);
        if !self.visible {
            return;
        }
        let palette = Palette::for_dark(ctx.theme() == egui::Theme::Dark);
        let clock = Clock::system(); // Each frame, so a changed system zone shows without a restart.
        let (actions, height) = draw(ui, &mut self.view, &self.shown.model(&clock), &self.marks, palette);
        for action in actions {
            self.act(&ctx, frame, action);
        }
        let resized = (height - self.content_height).abs() > 0.5;
        if resized {
            self.content_height = height.ceil();
        }
        if resized {
            self.place(&ctx, self.panel.floating);
            platform::refresh_shadow(frame);
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}
