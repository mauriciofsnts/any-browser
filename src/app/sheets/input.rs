//! Asking for a name.

use crate::app::App;
use crate::app::state::{InputAction, UndoOp};
use crate::core::s3::Entry;
use crate::ui::widgets;
use eframe::egui;

impl App {
    pub(super) fn input_sheet(&mut self, ctx: &egui::Context) {
        let Some(inp) = &mut self.input else { return };
        match widgets::prompt(ctx, &inp.title, &inp.message, &mut inp.value, &inp.button, &mut inp.focus) {
            Some(true) => {
                if let Some(inp) = self.input.take() {
                    self.run_input(inp.action, inp.value);
                }
            }
            Some(false) => self.input = None,
            None => {}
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
                    Ok(trf!("Bucket \"{name}\" created", "Bucket \"{name}\" criado"))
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
