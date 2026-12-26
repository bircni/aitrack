//! The tray icon and its menu. Linux's tray runs on its own GTK loop; elsewhere it lives on the UI thread.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use aitrack_core::output::Level;

use crate::app::{Bus, Msg};
use crate::background::TrayImage;
use crate::logs::LogOutput;
use crate::position::Rect;
use crate::tray_icon::{TrayAppearance, render_tray_icon};
use crate::ui::Action;
use crate::ui::window::Page;

fn listen(bus: &Bus) {
    let menu_bus = bus.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        crate::platform::before_tray_menu();
        match event.id.0.as_str() {
            "open" => menu_bus.send(Msg::Show),
            "dashboard" => menu_bus.send(Msg::Act(Action::OpenWindow(Page::Overview))),
            "settings" => menu_bus.send(Msg::Act(Action::OpenWindow(Page::Settings))),
            "refresh" => menu_bus.send(Msg::Refresh),
            "quit" => menu_bus.send(Msg::Act(Action::Quit)),
            _ => {}
        }
    })));
    let click_bus = bus.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = event
        {
            #[expect(clippy::cast_possible_truncation, reason = "screen coordinates in pixels, far inside i32")]
            let tray = Rect {
                x: rect.position.x.round() as i32,
                y: rect.position.y.round() as i32,
                width: i32::try_from(rect.size.width).unwrap_or(0),
                height: i32::try_from(rect.size.height).unwrap_or(0),
            };
            click_bus.send(Msg::Toggle(Some(tray)));
        }
    }));
}

fn build(log: &LogOutput) -> Option<TrayIcon> {
    let menu = Menu::new();
    let items = [
        MenuItem::with_id("open", "Open", true, None),
        MenuItem::with_id("dashboard", "Dashboard", true, None),
        MenuItem::with_id("refresh", "Refresh", true, None),
        MenuItem::with_id("settings", "Settings…", true, None),
    ];
    for item in &items {
        let _ = menu.append(item);
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit opentrack", true, None));
    let appearance = TrayAppearance { style: "icon".into(), colored: false, bars: Vec::new() };
    let rgba = render_tray_icon(32, 0.0, crate::pace::Tone::Neutral, &appearance);
    let icon = Icon::from_rgba(rgba, 32, 32).ok()?;
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("opentrack")
        .with_autosave_name("opentrack");
    // Template images, recoloured to the menu bar, exist only on macOS.
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    builder.build().inspect_err(|error| log.later(Level::Error, format!("tray failed: {error}"))).ok()
}

fn apply(tray: &TrayIcon, image: TrayImage) {
    if let Ok(icon) = Icon::from_rgba(image.rgba, image.size, image.size) {
        #[cfg(target_os = "macos")]
        let _ = if image.template { tray.set_icon_templated(Some(icon)) } else { tray.set_icon(Some(icon)) };
        #[cfg(not(target_os = "macos"))]
        let _ = (image.template, tray.set_icon(Some(icon)));
    }
    let _ = tray.set_tooltip(Some(image.tooltip));
}

#[cfg(not(target_os = "linux"))]
pub struct Tray(Option<TrayIcon>);

#[cfg(not(target_os = "linux"))]
impl Tray {
    /// On the main thread, after the event loop started.
    pub fn new(bus: &Bus, log: &LogOutput) -> Self {
        listen(bus);
        Self(build(log))
    }

    pub fn set(&self, image: TrayImage) {
        if let Some(tray) = &self.0 {
            apply(tray, image);
        }
    }
}

#[cfg(target_os = "linux")]
thread_local! {
    static TRAY: std::cell::RefCell<Option<TrayIcon>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_os = "linux")]
pub struct Tray;

#[cfg(target_os = "linux")]
impl Tray {
    /// `AppIndicator` needs GTK's loop, which egui's window does not run.
    pub fn new(bus: &Bus, log: &LogOutput) -> Self {
        listen(bus);
        let log = log.clone();
        std::thread::spawn(move || {
            if let Err(error) = gtk::init() {
                log.event(Level::Error, &format!("tray failed: {error}"));
                return;
            }
            TRAY.with(|tray| *tray.borrow_mut() = build(&log));
            crate::platform::linux::read_work_area();
            gtk::main();
        });
        Self
    }

    #[expect(clippy::unused_self, reason = "the same API as the other platforms' tray, which holds its icon")]
    pub fn set(&self, image: TrayImage) {
        gtk::glib::MainContext::default().invoke(move || {
            TRAY.with(|tray| {
                if let Some(tray) = tray.borrow().as_ref() {
                    apply(tray, image);
                }
            });
        });
    }
}
