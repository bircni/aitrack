//! The dashboard window beside the popup: opening, closing and where it was last.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use aitrack_core::Locked;
use eframe::egui::{self, Pos2, Vec2, ViewportBuilder, ViewportCommand, ViewportId};
use serde::{Deserialize, Serialize};

use crate::app::{Bus, Msg};
use crate::platform;
use crate::ui::icons::ProviderMarks;
use crate::ui::window::{Page, Pane};
use crate::ui::{Action, Shown};

const SIZE: Vec2 = Vec2::new(1000.0, 720.0);
const MIN_SIZE: Vec2 = Vec2::new(760.0, 520.0);

/// In points, as window.json keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Placement {
    fn read(path: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    fn of(ctx: &egui::Context) -> Option<Self> {
        ctx.input(|i| {
            let viewport = i.viewport();
            let (outer, inner) = (viewport.outer_rect?, viewport.inner_rect?);
            let normal = viewport.minimized != Some(true) && viewport.fullscreen != Some(true);
            normal.then_some(Self { x: outer.left(), y: outer.top(), width: inner.width(), height: inner.height() })
        })
    }

    /// Whether its title bar is on a screen that is still there.
    #[expect(clippy::cast_possible_truncation, reason = "screen coordinates in pixels, far inside i32")]
    fn is_reachable(&self, scale: f32) -> bool {
        let at = (((self.x + self.width / 2.0) * scale) as i32, ((self.y + 12.0) * scale) as i32);
        platform::work_area(Some(at)).is_none_or(|(work, _)| {
            (work.x..work.x + work.width).contains(&at.0) && (work.y..work.y + work.height).contains(&at.1)
        })
    }
}

struct Inner {
    pane: Pane,
    placement: Option<Placement>,
}

pub struct Window {
    /// Set while the window exists. Kept as it was opened, since egui applies every later difference.
    builder: Option<ViewportBuilder>,
    inner: Arc<Mutex<Inner>>,
    path: PathBuf,
    bus: Bus,
}

impl Window {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("dashboard")
    }

    pub fn new(data_dir: &Path, bus: Bus, shown: Shown, marks: Arc<ProviderMarks>) -> Self {
        let path = data_dir.join("window.json");
        let inner = Inner { pane: Pane::new(shown, marks), placement: Placement::read(&path) };
        Self { builder: None, inner: Arc::new(Mutex::new(inner)), path, bus }
    }

    pub fn open(&mut self, ctx: &egui::Context, page: Page) {
        let mut inner = self.inner.locked();
        inner.pane.go(page);
        let placement = inner.placement;
        drop(inner);
        if self.builder.is_none() {
            let mut builder = ViewportBuilder::default()
                .with_title("opentrack")
                .with_transparent(false) // Or eframe takes the popup's, and the title bar is see-through.
                .with_min_inner_size(MIN_SIZE)
                .with_inner_size(placement.map_or(SIZE, |p| Vec2::new(p.width, p.height).max(MIN_SIZE)));
            if let Some(icon) = platform::icon() {
                builder = builder.with_icon(icon);
            }
            let scale = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
            if let Some(at) = placement.filter(|p| p.is_reachable(scale)) {
                builder = builder.with_position(Pos2::new(at.x, at.y));
            }
            self.builder = Some(builder);
            platform::show_in_dock(true);
        }
        ctx.send_viewport_cmd_to(Self::id(), ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(Self::id(), ViewportCommand::Focus);
        Self::refresh_registration(ctx);
    }

    pub fn close(&mut self, ctx: &egui::Context) {
        if self.builder.take().is_some() {
            self.remember();
            self.inner.locked().pane.forget();
            platform::show_in_dock(false);
            Self::refresh_registration(ctx);
        }
    }

    /// Only a UI pass adds or drops the window, and a hidden popup gets none unless asked.
    fn refresh_registration(ctx: &egui::Context) {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
    }

    pub fn remember(&self) {
        let placement = self.inner.locked().placement;
        if placement.is_some() && placement != Placement::read(&self.path) {
            // Next time it opens at its usual size instead.
            let _ = aitrack_core::fs::write_file_atomic(&self.path, aitrack_core::json::to_string(&placement), None);
        }
    }

    /// Copies in what changed, since the window draws on its own.
    pub fn update(&self, ctx: &egui::Context, shown: &Shown) {
        if self.inner.locked().pane.update(shown) && self.builder.is_some() {
            ctx.request_repaint_of(Self::id());
        }
    }

    /// Each UI pass of the popup, shown or not: a window that is not registered in one is gone.
    pub fn register(&self, ctx: &egui::Context) {
        let Some(builder) = &self.builder else { return };
        let (inner, bus) = (Arc::clone(&self.inner), self.bus.clone());
        ctx.show_viewport_deferred(Self::id(), builder.clone(), move |ui, _| {
            let ctx = ui.ctx().clone();
            let mut inner = inner.locked();
            inner.placement = Placement::of(&ctx).or(inner.placement);
            let actions = inner.pane.draw(ui);
            drop(inner);
            for action in actions {
                bus.send(Msg::Act(action));
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                bus.send(Msg::Act(Action::CloseWindow));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_a_placement_and_ignores_a_broken_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        assert_eq!(Placement::read(&path), None);
        let placement = Placement { x: -10.0, y: 40.0, width: 900.0, height: 600.0 };
        std::fs::write(&path, aitrack_core::json::to_string(&placement)).unwrap();
        assert_eq!(Placement::read(&path), Some(placement));
        std::fs::write(&path, r#"{"x":1}"#).unwrap();
        assert_eq!(Placement::read(&path), None);
    }
}
