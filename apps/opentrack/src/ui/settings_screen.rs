//! Settings: providers, appearance, tray, alerts, data repo, general and about.

use eframe::egui::{self, Align, FontId, Layout, Role, Sense, Stroke, Ui, Vec2, WidgetInfo};

use super::format::INIT_HINT;
use super::icons::Glyph;
use super::limits::mark;
use super::pages::card;
use super::theme::{Palette, bold};
use super::widgets::{IconButton, icon_button, link, paint_focus, segmented, strong, switch, text};
use super::window::Page;
use super::{Action, Frame, Model, UpdateCheck, View, views};
use crate::settings::{ALERT_THRESHOLDS, Settings};
use crate::whats_new;

const ROW_HEIGHT: f32 = 32.0;

/// A titled card, as the release notes use too.
pub fn group(ui: &mut Ui, palette: &Palette, title: &str, add: impl FnOnce(&mut Ui)) {
    card(ui, palette, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(strong(title, 13.0, palette.ink));
        ui.add_space(8.0);
        add(ui);
    });
}

pub fn rule(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, palette.rule));
}

/// One setting under a rule: its label over a `hint`, and `control` on the right; an error shows below.
fn line(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    hint: Option<&str>,
    error: Option<&str>,
    control: impl FnOnce(&mut Ui),
) {
    rule(ui, palette);
    let height = if hint.is_some() { ROW_HEIGHT + 16.0 } else { ROW_HEIGHT };
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), height), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_height(height);
        control(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(if hint.is_some() { 6.0 } else { 8.0 });
                ui.label(text(label, 13.0, palette.ink));
                if let Some(hint) = hint {
                    ui.add(egui::Label::new(text(hint, 11.0, palette.ink2)).truncate()).on_hover_text(hint);
                }
            });
        });
    });
    if let Some(error) = error {
        ui.add(egui::Label::new(text(error, 11.0, palette.crit_text)).wrap());
        ui.add_space(6.0);
    }
}

fn choice_line<T: Copy + PartialEq>(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    settings: &Settings,
    label: &str,
    current: T,
    options: &[(T, &str)],
    set: impl FnOnce(&mut Settings, T),
) {
    let palette = frame.palette;
    let mut value = current;
    let mut changed = false;
    line(ui, &palette, label, None, None, |ui| changed = segmented(ui, &palette, &mut value, options));
    if changed {
        frame.patch(settings, |s| set(s, value));
    }
}

fn switch_line(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    settings: &Settings,
    (label, hint, error): (&str, Option<&str>, Option<&str>),
    value: bool,
    set: impl FnOnce(&mut Settings, bool),
) {
    let palette = frame.palette;
    let mut on = value;
    let mut changed = false;
    line(ui, &palette, label, hint, error, |ui| changed = switch(ui, &palette, &mut on, label));
    if changed {
        frame.patch(settings, |s| set(s, on));
    }
}

pub fn show(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    providers(ui, model, frame);
    appearance(ui, model, frame);
    tray(ui, model, frame);
    budget(ui, view, model, frame);
    alerts(ui, model, frame);
    data_repo(ui, model, frame);
    general(ui, view, model, frame);
    about(ui, model, frame);
}

fn providers(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    group(ui, &palette, "Providers", |ui| {
        let count = settings.providers.len();
        for (index, provider) in settings.providers.iter().enumerate() {
            let mut moved = None;
            let mut enabled = provider.enabled;
            let mut toggled = false;
            rule(ui, &palette);
            ui.horizontal(|ui| {
                ui.set_min_height(ROW_HEIGHT);
                ui.spacing_mut().item_spacing.x = 8.0;
                mark(ui, frame, &provider.key, 14.0);
                ui.label(text(&provider.label, 13.0, palette.ink));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let track = format!("Track {}", provider.label);
                    toggled = switch(ui, &palette, &mut enabled, &track);
                    ui.add_space(6.0);
                    let down = format!("Move {} down", provider.label);
                    let down = IconButton {
                        enabled: index + 1 < count,
                        size: 22.0,
                        ..IconButton::new(Glyph::ChevronDown, &down)
                    };
                    if icon_button(ui, &palette, down).clicked() {
                        moved = Some(index + 1);
                    }
                    let up = format!("Move {} up", provider.label);
                    let up = IconButton { enabled: index > 0, size: 22.0, ..IconButton::new(Glyph::ChevronUp, &up) };
                    if icon_button(ui, &palette, up).clicked() {
                        moved = index.checked_sub(1);
                    }
                });
            })
            .response
            .on_hover_text("A provider turned off is not read or contacted.");
            if let Some(target) = moved {
                frame.patch(settings, |s| {
                    let entry = s.providers.remove(index);
                    s.providers.insert(target.min(s.providers.len()), entry);
                });
            }
            if toggled {
                let key = provider.key.clone();
                frame.patch(settings, |s| {
                    if let Some(entry) = s.providers.iter_mut().find(|p| p.key == key) {
                        entry.enabled = enabled;
                    }
                });
            }
        }
    });
}

const THEMES: &[(&str, &str)] = &[("system", "System"), ("light", "Light"), ("dark", "Dark")];
const DISPLAYS: &[(&str, &str)] = &[("used", "Used"), ("left", "Left")];
const RESETS: &[(&str, &str)] = &[("absolute", "Clock time"), ("relative", "Countdown")];
const TRAY_STYLES: &[(&str, &str)] = &[("icon", "Icon"), ("bars", "Bars")];
const TRAY_WINDOWS: &[(&str, &str)] = &[("highest", "Most used"), ("session", "Session"), ("weekly", "Weekly")];

fn appearance(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    group(ui, &palette, "Appearance", |ui| {
        choice_line(ui, frame, settings, "Theme", settings.theme.as_str(), THEMES, |s, v| v.clone_into(&mut s.theme));
        choice_line(ui, frame, settings, "Limits show", settings.display.as_str(), DISPLAYS, |s, v| {
            v.clone_into(&mut s.display);
        });
        choice_line(ui, frame, settings, "Reset times", settings.reset_display.as_str(), RESETS, |s, v| {
            v.clone_into(&mut s.reset_display);
        });
    });
}

fn tray(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    let auto = if settings.tray_style == "bars" { "All" } else { "Most used" };
    let mut providers: Vec<(&str, &str)> = vec![("auto", auto)];
    providers.extend(settings.providers.iter().filter(|p| p.enabled).map(|p| (p.key.as_str(), p.label.as_str())));
    let current = if providers.iter().any(|(k, _)| *k == settings.tray_provider) {
        settings.tray_provider.as_str()
    } else {
        "auto"
    };
    group(ui, &palette, "Tray", |ui| {
        choice_line(ui, frame, settings, "Style", settings.tray_style.as_str(), TRAY_STYLES, |s, v| {
            v.clone_into(&mut s.tray_style);
        });
        choice_line(ui, frame, settings, "Provider", current, &providers, |s, v| v.clone_into(&mut s.tray_provider));
        if settings.tray_style == "icon" {
            choice_line(ui, frame, settings, "Limit", settings.tray_window.as_str(), TRAY_WINDOWS, |s, v| {
                v.clone_into(&mut s.tray_window);
            });
        }
        switch_line(ui, frame, settings, ("Colored", None, None), settings.tray_colored, |s, v| s.tray_colored = v);
    });
}

/// An empty amount clears the budget.
fn parse_budget(input: &str) -> Result<Option<f64>, &'static str> {
    let input = input.trim().trim_start_matches('$');
    if input.is_empty() {
        return Ok(None);
    }
    let amount = input.parse().ok().filter(|amount: &f64| amount.is_finite() && *amount > 0.0);
    amount.map(Some).ok_or("Enter an amount such as 200")
}

fn budget_field() -> egui::Id {
    egui::Id::unique("budget")
}

fn budget(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let saved = model.state.budget;
    group(ui, &palette, "Budget", |ui| {
        let hint = views::budget_gap(model.settings);
        let hint =
            hint.as_deref().unwrap_or("Every machine and provider, the same as aitrack config set budget.monthly");
        let typed = view.budget.as_deref().and_then(|typed| parse_budget(typed).err());
        let error = typed.or(model.state.budget_error.as_deref());
        line(ui, &palette, "Monthly budget in USD", Some(hint), error, |ui| {
            let shown = || saved.map_or_else(String::new, |amount| amount.to_string());
            let mut buffer = view.budget.clone().unwrap_or_else(shown);
            let edit = egui::TextEdit::singleline(&mut buffer).id(budget_field());
            let response = ui.add(edit.hint_text("None").desired_width(150.0));
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Monthly budget in USD"));
            if response.changed() {
                view.budget = Some(buffer);
            }
            if response.has_focus() {
                return;
            }
            // Only what was typed is saved: the budget can load while the field has focus.
            if let Some(typed) = view.budget.take()
                && !ui.input(|i| i.key_pressed(egui::Key::Escape))
                && let Ok(entered) = parse_budget(&typed)
                && entered != saved
            {
                frame.act(Action::SetBudget(entered));
            }
        });
    });
}

fn alerts(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    group(ui, &palette, "Alerts", |ui| {
        let hint = Some("When a limit is almost used up or will run out");
        switch_line(ui, frame, settings, ("Notify", hint, None), settings.notifications, |s, v| s.notifications = v);
        if settings.notifications {
            let labels: Vec<String> = ALERT_THRESHOLDS.iter().map(|t| format!("{t}%")).collect();
            let options: Vec<(u32, &str)> =
                ALERT_THRESHOLDS.iter().copied().zip(labels.iter().map(String::as_str)).collect();
            choice_line(ui, frame, settings, "Almost used up at", settings.alert_threshold, &options, |s, v| {
                s.alert_threshold = v;
            });
            let hint = Some("When a weekly limit resets within a day with over half left");
            switch_line(ui, frame, settings, ("Unused limit", hint, None), settings.alert_unused, |s, v| {
                s.alert_unused = v;
            });
            let hint = Some("When 80% of the monthly budget is spent, and when all of it is");
            switch_line(ui, frame, settings, ("Budget", hint, None), settings.alert_budget, |s, v| {
                s.alert_budget = v;
            });
        }
    });
}

fn data_repo(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    group(ui, &palette, "Data repo", |ui| {
        let hint = format!("Pulls your aitrack data repo. Set one up with {INIT_HINT}");
        switch_line(
            ui,
            frame,
            settings,
            ("Include other machines", Some(&hint), None),
            settings.pull_synced_data,
            |s, v| s.pull_synced_data = v,
        );
        let hint =
            Some("Shares look, providers, limits and alerts through your data repo. Changes go out when you sync");
        switch_line(ui, frame, settings, ("Sync settings", hint, None), settings.sync, |s, v| s.sync = v);
    });
}

fn general(ui: &mut Ui, view: &mut View, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    let settings = model.settings;
    let login_error = model.setting_errors.launch_at_login.as_deref();
    let shortcut_error = model.setting_errors.global_shortcut.as_deref();
    group(ui, &palette, "General", |ui| {
        let hint = Some("Stays open when you click elsewhere");
        switch_line(ui, frame, settings, ("Keep open", hint, None), settings.keep_open, |s, v| s.keep_open = v);
        switch_line(ui, frame, settings, ("Start at login", None, login_error), settings.launch_at_login, |s, v| {
            s.launch_at_login = v;
        });
        let hint = Some("Runs Claude Code in the background when its login has expired");
        switch_line(ui, frame, settings, ("Renew Claude login", hint, None), settings.renew_claude_login, |s, v| {
            s.renew_claude_login = v;
        });
        let mut submitted = None;
        line(ui, &palette, "Shortcut", Some("For example CommandOrControl+Shift+O"), shortcut_error, |ui| {
            let buffer = view.shortcut.get_or_insert_with(|| settings.global_shortcut.clone());
            let response = ui.add(egui::TextEdit::singleline(buffer).hint_text("None").desired_width(150.0));
            if response.lost_focus() && *buffer != settings.global_shortcut {
                submitted = Some(buffer.trim().to_owned());
            }
            if !response.has_focus() {
                view.shortcut = None;
            }
        });
        if let Some(value) = submitted {
            frame.patch(settings, |s| s.global_shortcut = value);
        }
    });
}

fn about(ui: &mut Ui, model: &Model<'_>, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    group(ui, &palette, "About", |ui| {
        let mut open_notes = false;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), ROW_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_height(ROW_HEIGHT);
                ui.label(text(format!("opentrack {}", whats_new::VERSION), 13.0, palette.ink));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !whats_new::current().is_empty() {
                        open_notes = link(ui, &palette, "What's new", true).clicked();
                    }
                });
            },
        );
        if open_notes {
            frame.act(Action::OpenWindow(Page::Notes));
            frame.patch(model.settings, whats_new::dismiss);
        }

        let update = model.update;
        let failed = update.error.is_some() || matches!(update.check, UpdateCheck::Failed(_));
        let (status, below) = match (&update.available, &update.check) {
            (Some(version), _) => (String::new(), Some(update.offer(version))),
            (None, UpdateCheck::Checking) => ("Checking…".into(), None),
            (None, UpdateCheck::Failed(error)) => (String::new(), Some(format!("Could not check: {error}"))),
            (None, UpdateCheck::Current) => ("Up to date".into(), None),
            (None, UpdateCheck::Idle) => ("Every 6 hours".into(), None),
        };
        line(ui, &palette, "Updates", None, None, |ui| {
            if update.available.is_none() {
                let checking = update.check == UpdateCheck::Checking;
                if link(ui, &palette, "Check now", !checking).clicked() {
                    frame.act(Action::CheckUpdate);
                }
            } else if update.install_label().is_some_and(|label| link(ui, &palette, label, true).clicked()) {
                frame.act(Action::InstallUpdate);
            }
            ui.add_space(6.0);
            ui.label(text(status, 11.5, palette.ink2));
        });
        if let Some(below) = below {
            let color = if failed { palette.crit_text } else { palette.ink2 };
            ui.add(egui::Label::new(text(below, 11.0, color)).wrap());
            ui.add_space(6.0);
        }

        let mut quit = false;
        line(ui, &palette, "Logs", Some("A zip to attach to a bug report"), None, |ui| {
            if link(ui, &palette, "Export…", true).clicked() {
                frame.act(Action::ExportLogs);
            }
        });
        rule(ui, &palette);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), ROW_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_height(ROW_HEIGHT);
                let galley =
                    ui.painter().layout_no_wrap("Quit opentrack".into(), FontId::new(13.0, bold()), palette.crit_text);
                let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().galley(rect.min, galley, palette.crit_text);
                if response.hovered() {
                    ui.painter().hline(rect.x_range(), rect.bottom() + 1.0, Stroke::new(1.0, palette.crit_text));
                }
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Quit opentrack"));
                paint_focus(ui, &palette, &response, rect, 3);
                quit = response.clicked();
            },
        );
        if quit {
            frame.act(Action::Quit);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aitrack_core::time::Clock;
    use eframe::egui::{Context, Event, Key, Modifiers, RawInput};

    use super::super::{Shown, UpdateStatus, icons::ProviderMarks};
    use super::*;
    use crate::state::AppState;
    use crate::system::SettingErrors;

    /// What the budget field asks for over frames of input, when 200 loads after the first.
    fn edits(frames: Vec<Vec<Event>>) -> Vec<Action> {
        let ctx = Context::default();
        crate::ui::theme::install_fonts(&ctx);
        let marks = ProviderMarks::load(&ctx);
        let clock = Clock::system();
        let mut view = View::default();
        let mut actions = Vec::new();
        for (index, events) in frames.into_iter().enumerate() {
            let state = AppState { budget: (index > 0).then_some(200.0), ..AppState::default() };
            let shown = Shown {
                state: Arc::new(state),
                settings: Settings::default(),
                update: UpdateStatus::default(),
                setting_errors: SettingErrors::default(),
                settings_error: None,
                sync_note: None,
            };
            let mut output = ctx.run_ui(RawInput { events, ..RawInput::default() }, |ui| {
                if index == 0 {
                    ui.memory_mut(|memory| memory.request_focus(budget_field()));
                }
                let palette = Palette::for_dark(false);
                let mut frame = Frame { palette, marks: &marks, actions: Vec::new() };
                budget(ui, &mut view, &shown.model(&clock), &mut frame);
                actions.append(&mut frame.actions);
            });
            output.textures_delta.clear();
        }
        actions
    }

    #[test]
    fn saves_a_budget_only_when_one_was_typed_and_not_cancelled() {
        let key =
            |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let typed = || vec![Event::Text("5".into())];
        assert_eq!(edits(vec![vec![], vec![], vec![key(Key::Enter)], vec![]]), []);
        assert_eq!(edits(vec![vec![], typed(), vec![key(Key::Escape)], vec![]]), []);
        let saved = edits(vec![vec![], typed(), vec![key(Key::Enter)], vec![]]);
        assert!(matches!(saved[..], [Action::SetBudget(Some(amount))] if amount > 200.0), "{saved:?}");
    }

    #[test]
    fn reads_a_typed_budget() {
        assert_eq!([" $149.99 ", "200", ""].map(parse_budget), [Ok(Some(149.99)), Ok(Some(200.0)), Ok(None)]);
        assert!(["0", "-5", "inf", "NaN", "a lot"].iter().all(|input| parse_budget(input).is_err()));
    }
}
