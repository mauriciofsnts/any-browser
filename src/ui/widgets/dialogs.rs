//! Ready-made dialogs: a question and its answer.

use super::{destructive_button, secondary_button, sheet, sheet_footer};
use crate::ui::theme::{bold, icon_fill, palette};
use eframe::egui::{self, Key, RichText};

/// Asks before something that cannot be undone. Returns `Some(true)` to go
/// ahead, `Some(false)` to give up and `None` while there is no answer.
pub fn confirm(ctx: &egui::Context, title: &str, text: &str, button: &str) -> Option<bool> {
    let p = palette(ctx);
    let mut yes = false;
    let mut no = false;
    sheet(ctx, "confirm", 380.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(egui_phosphor::fill::WARNING).font(icon_fill(40.0)).color(p.warning));
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(title).font(bold(14.0)).color(p.text)).wrap());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(text).color(p.secondary)).wrap());
            });
        });
        ui.add_space(16.0);
        sheet_footer(ui, |ui| {
            yes = destructive_button(ui, button).clicked();
            no = secondary_button(ui, "Cancelar").clicked();
        });
    });
    if yes || ctx.input(|i| i.key_pressed(Key::Enter)) {
        Some(true)
    } else if no || ctx.input(|i| i.key_pressed(Key::Escape)) {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::test_ui::{context, frame, press};

    #[test]
    fn confirm_answers_to_the_keyboard() {
        let ctx = context();
        let ask = |events| frame(&ctx, events, |ui| confirm(ui.ctx(), "Apagar?", "Não dá para desfazer.", "Apagar"));
        assert_eq!(ask(vec![]), None);
        assert_eq!(ask(vec![press(Key::Enter)]), Some(true));
        assert_eq!(ask(vec![press(Key::Escape)]), Some(false));
        assert_eq!(ask(vec![]), None);
    }
}
