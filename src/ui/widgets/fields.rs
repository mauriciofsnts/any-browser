//! Text fields, switches and segmented controls.

use crate::ui::theme::{ic, icon, icon_fill, lerp_color, palette, semibold};
use eframe::egui::{self, Color32, CornerRadius, FontId, Key, Margin, Modifiers, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// Rounded search field with a magnifier and a clear button.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(7), p.search);
    ui.painter().text(
        pos2(rect.left() + 13.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon::MAGNIFYING_GLASS,
        ic(14.0),
        p.secondary,
    );
    let clear_w = if text.is_empty() { 0.0 } else { 22.0 };
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 26.0, rect.top()),
        pos2(rect.right() - 6.0 - clear_w, rect.bottom()),
    );
    // A child Ui inside the rect already allocated: `ui.put` would move the
    // parent's cursor again and, in a right-to-left toolbar, let the next
    // button overlap the field.
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(edit_rect)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    let resp = child.add(
        egui::TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(p.tertiary))
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .margin(Margin::symmetric(0, 4)),
    );
    if !text.is_empty() {
        let r = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(18.0, 18.0));
        let c = ui.interact(r, resp.id.with("clear"), Sense::click());
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            egui_phosphor::fill::X_CIRCLE,
            icon_fill(14.0),
            if c.hovered() { p.secondary } else { p.tertiary },
        );
        if c.clicked() {
            text.clear();
            let mut r = resp.clone();
            r.mark_changed();
            return r;
        }
    }
    resp
}

/// A text field drawn like an AppKit text field.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    text_field_ext(ui, text, hint, width, false)
}

pub fn text_field_ext(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    password: bool,
) -> Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(p.tertiary))
            .password(password)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5)),
    )
}

/// iOS/macOS style switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(34.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off = if p.dark {
        Color32::from_rgb(72, 72, 76)
    } else {
        Color32::from_rgb(222, 222, 226)
    };
    let bg = lerp_color(off, p.accent, t);
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    let knob = pos2(x, rect.center().y);
    ui.painter().circle_filled(knob + vec2(0.0, 0.6), 8.6, Color32::from_black_alpha(40));
    ui.painter().circle_filled(knob, 8.0, Color32::WHITE);
    resp
}

/// A segmented control. Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette(ui.ctx());
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.ctx().fonts_mut(|f| f.layout_no_wrap(l.to_string(), font.clone(), p.text))
                .size()
                .x
                + 22.0
        })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, control) = ui.allocate_exact_size(vec2(total, 26.0), Sense::hover());
    let track = if p.dark {
        Color32::from_rgb(52, 52, 55)
    } else {
        Color32::from_rgb(228, 228, 232)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), track);
    let mut changed = false;
    let mut x = rect.left() + 2.0;
    for (i, ((v, label), w)) in options.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(w, rect.height() - 4.0));
        // Not from the label: one with a count may change in the middle of a click.
        let id = control.id.with(i);
        let resp = ui.interact(r, id, Sense::click());
        let selected = *value == *v;
        if selected {
            ui.painter().rect(
                r,
                CornerRadius::same(5),
                if p.dark { Color32::from_rgb(99, 99, 102) } else { Color32::WHITE },
                Stroke::NONE,
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), p.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            if selected { semibold(12.5) } else { font.clone() },
            p.text,
        );
        if resp.clicked() && !selected {
            *value = *v;
            changed = true;
        }
        x += w;
    }
    changed
}

/// A segmented control of icons, like the view switcher in Finder's toolbar.
pub fn icon_segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) -> bool {
    let p = palette(ui.ctx());
    let seg = vec2(30.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(vec2(seg.x * options.len() as f32 + 4.0, seg.y + 4.0), Sense::hover());
    let track = if p.dark { Color32::from_rgb(52, 52, 55) } else { Color32::from_rgb(228, 228, 232) };
    ui.painter().rect_filled(rect, CornerRadius::same(7), track);
    let mut changed = false;
    for (i, (v, glyph, tip)) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0 + i as f32 * seg.x, rect.top() + 2.0), seg);
        let resp = ui.interact(r, ui.scope_id().with(("iseg", i)), Sense::click()).on_hover_text(*tip);
        let selected = *value == *v;
        if selected {
            ui.painter().rect_filled(r, CornerRadius::same(5), if p.dark { Color32::from_rgb(99, 99, 102) } else { Color32::WHITE });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), p.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *glyph,
            ic(15.0),
            if selected { p.text } else { p.secondary },
        );
        if resp.clicked() && !selected {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// A field for editing a name in place. While `focus` is set it takes the focus
/// with the name selected, up to the extension unless it `is_dir`. Returns
/// `Some(true)` to commit and `Some(false)` to cancel.
pub fn name_field(ui: &mut Ui, text: &mut String, is_dir: bool, focus: &mut bool, width: f32) -> Option<bool> {
    let resp = ui.add(egui::TextEdit::singleline(text).desired_width(width).margin(Margin::symmetric(4, 1)));
    if std::mem::take(focus) {
        let stem = text.rfind('.').filter(|&i| i > 0 && !is_dir).unwrap_or(text.len());
        focus_and_select(ui, &resp, text[..stem].chars().count());
    }
    // The keys are consumed so they do not also act on the list: Enter would
    // open the editor again and Escape would clear the selection.
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        Some(false)
    } else if resp.lost_focus() {
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        Some(true)
    } else {
        None
    }
}

/// Focuses a text field with its first `chars` characters selected.
pub(super) fn focus_and_select(ui: &Ui, field: &Response, chars: usize) {
    field.request_focus();
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(chars),
        )));
        state.store(ui.ctx(), field.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::test_ui::{context, frame, press};
    use eframe::egui::Event;

    /// Opens a name for editing, types over the selection and presses a key,
    /// which must not reach the shortcuts of the list.
    fn rename(name: &str, is_dir: bool, key: Key) -> (Option<bool>, String) {
        let ctx = context();
        let (mut text, mut focus) = (name.to_string(), true);
        let mut answer = None;
        for events in [vec![], vec![Event::Text("ação".into())], vec![press(key)]] {
            let left;
            (answer, left) = frame(&ctx, events, |ui| {
                let answer = name_field(ui, &mut text, is_dir, &mut focus, 200.0);
                (answer, ui.input(|i| i.key_pressed(key)))
            });
            assert!(!left);
        }
        (answer, text)
    }

    #[test]
    fn name_field_keeps_the_extension() {
        assert_eq!(rename("foto.jpg", false, Key::Enter), (Some(true), "ação.jpg".into()));
        assert_eq!(rename(".env", false, Key::Enter), (Some(true), "ação".into()));
        assert_eq!(rename("v1.2", true, Key::Enter), (Some(true), "ação".into()));
        assert_eq!(rename("foto.jpg", false, Key::Escape).0, Some(false));
    }
}
