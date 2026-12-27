//! Asking for a name.

use crate::app::App;
use crate::app::state::{InputAction, UndoOp};
use crate::core::s3::Entry;
use crate::ui::theme;
use crate::ui::widgets;
use eframe::egui::{self, Key, RichText};

impl App {
    pub(super) fn input_sheet(&mut self, ctx: &egui::Context) {
        let Some(inp) = &mut self.input else { return };
        let p = theme::palette(ctx);
        let mut done = false;
        let mut cancel = false;
        widgets::sheet(ctx, "input", 360.0, |ui| {
            ui.label(RichText::new(&inp.title).font(theme::bold(15.0)).color(p.text));
            ui.add_space(4.0);
            ui.label(RichText::new(&inp.message).color(p.secondary));
            ui.add_space(10.0);
            let r = widgets::text_field(ui, &mut inp.value, "", ui.available_width());
            if inp.focus {
                r.request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(inp.value.chars().count()),
                    )));
                    state.store(ui.ctx(), r.id);
                }
                inp.focus = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                done = true;
            }
            ui.add_space(14.0);
            widgets::sheet_footer(ui, |ui| {
                if widgets::primary_button(ui, &inp.button, !inp.value.trim().is_empty()).clicked() {
                    done = true;
                }
                if widgets::secondary_button(ui, "Cancelar").clicked() {
                    cancel = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if done && !inp.value.trim().is_empty() {
            if let Some(inp) = self.input.take() {
                self.run_input(inp.action, inp.value);
            }
        } else if cancel {
            self.input = None;
        }
    }

    fn run_input(&mut self, action: InputAction, value: String) {
        let value = value.trim().to_string();
        if value.is_empty() {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        match action {
            InputAction::NewBucket => {
                let name = value.clone();
                self.job(false, true, async move {
                    session.create_bucket(&name).await?;
                    Ok(format!("Bucket \"{name}\" criado"))
                });
            }
            InputAction::NewFolder => {
                let Some(bucket) = self.bucket.clone() else {
                    return;
                };
                let key = format!("{}{}/", self.prefix, value.trim_matches('/'));
                // Show and select it immediately, like Finder.
                if !self.entries.iter().any(|e| e.key == key) {
                    self.entries.push(Entry {
                        name: value.trim_matches('/').to_string(),
                        key: key.clone(),
                        is_dir: true,
                        size: 0,
                        modified: None,
                    });
                    self.view_dirty = true;
                }
                self.selected.clear();
                self.selected.insert(key.clone());
                self.cursor = None;
                let undo = UndoOp::NewFolder { bucket: bucket.clone(), key: key.clone() };
                self.job_undo(true, undo, async move {
                    session.create_folder(&bucket, &key).await?;
                    Ok(String::new())
                });
            }
        }
    }
}
