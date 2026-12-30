//! Ready-made dialogs: a question and its answer.

use super::fields::focus_and_select;
use super::{destructive_button, primary_button, secondary_button, sheet, sheet_footer, text_field};
use crate::ui::theme::{bold, icon_fill, palette};
use eframe::egui::{self, Key, Modifiers, RichText};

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
            no = secondary_button(ui, tr!("Cancel", "Cancelar")).clicked();
        });
    });
    // The keys are consumed so they do not also act on the list behind.
    if yes || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        Some(true)
    } else if no || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        Some(false)
    } else {
        None
    }
}

/// Asks for a line of text, edited in `value`. While `focus` is set the field
/// takes the focus with everything selected. Returns `Some(true)` to go ahead
/// (never with a blank value), `Some(false)` to give up.
pub fn prompt(
    ctx: &egui::Context,
    title: &str,
    message: &str,
    value: &mut String,
    button: &str,
    focus: &mut bool,
) -> Option<bool> {
    let p = palette(ctx);
    let mut done = false;
    let mut cancel = false;
    sheet(ctx, "input", 360.0, |ui| {
        ui.label(RichText::new(title).font(bold(15.0)).color(p.text));
        ui.add_space(4.0);
        ui.label(RichText::new(message).color(p.secondary));
        ui.add_space(10.0);
        let r = text_field(ui, value, "", ui.available_width());
        if std::mem::take(focus) {
            focus_and_select(ui, &r, value.chars().count());
        }
        done = r.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        ui.add_space(14.0);
        sheet_footer(ui, |ui| {
            done |= primary_button(ui, button, !value.trim().is_empty()).clicked();
            cancel = secondary_button(ui, tr!("Cancel", "Cancelar")).clicked();
        });
    });
    if done && !value.trim().is_empty() {
        Some(true)
    } else if cancel || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Event;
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
    #[test]
    fn prompt_replaces_the_value_and_refuses_blank() {
        let ctx = context();
        let (mut value, mut focus) = ("nova pasta".to_string(), true);
        let mut ask = |events| {
            let answer = frame(&ctx, events, |ui| prompt(ui.ctx(), "Nova pasta", "Nome:", &mut value, "Criar", &mut focus));
            (answer, value.clone())
        };
        assert_eq!(ask(vec![]).0, None);
        assert_eq!(ask(vec![Event::Text(" ".into())]), (None, " ".into()));
        assert_eq!(ask(vec![press(Key::Enter)]).0, None);
        assert_eq!(ask(vec![press(Key::Escape)]).0, Some(false));

        let (mut value, mut focus) = ("nova pasta".to_string(), true);
        let mut ask = |events| {
            let answer = frame(&ctx, events, |ui| prompt(ui.ctx(), "Nova pasta", "Nome:", &mut value, "Criar", &mut focus));
            (answer, value.clone())
        };
        ask(vec![]);
        ask(vec![Event::Text("fotos".into())]);
        assert_eq!(ask(vec![press(Key::Enter)]), (Some(true), "fotos".into()));
    }

    /// The key that closes a dialog must not reach the shortcuts behind it.
    #[test]
    fn dialogs_keep_their_keys() {
        for key in [Key::Enter, Key::Escape] {
            let ctx = context();
            let (mut value, mut focus) = ("fotos".to_string(), true);
            let mut run = |events| {
                frame(&ctx, events, |ui| {
                    let answer = prompt(ui.ctx(), "Nova pasta", "Nome:", &mut value, "Criar", &mut focus);
                    (answer, ui.input(|i| i.key_pressed(key)))
                })
            };
            run(vec![]);
            assert_eq!(run(vec![press(key)]), (Some(key == Key::Enter), false));

            let left = frame(&context(), vec![press(key)], |ui| {
                confirm(ui.ctx(), "Apagar?", "", "Apagar");
                ui.input(|i| i.key_pressed(key))
            });
            assert!(!left);
        }
    }
}
