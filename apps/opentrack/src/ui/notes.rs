//! What's new: the running version's release notes.

use eframe::egui::{self, Ui};

use super::settings_screen::group;
use super::widgets::rule;
use super::widgets::{link, text};
use super::{Action, Frame};
use crate::whats_new::current;

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    let palette = frame.palette;
    for notes in current() {
        group(ui, &palette, notes.title, |ui| {
            for (index, item) in notes.items.iter().enumerate() {
                if index > 0 {
                    rule(ui, &palette);
                }
                ui.add_space(8.0);
                ui.add(egui::Label::new(text(item, 13.0, palette.ink)).wrap());
                ui.add_space(8.0);
            }
        });
    }
    if link(ui, &palette, "Full release notes", true).clicked() {
        frame.act(Action::OpenReleaseNotes);
    }
}
