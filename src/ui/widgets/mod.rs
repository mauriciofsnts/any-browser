//! Controls shared by every screen. They take what they draw as arguments and
//! return what the user did.

mod buttons;
mod decor;
mod dialogs;
mod empty_state;
mod fields;
mod info_grid;
mod menu;
mod progress;
mod sheet;
mod sidebar;
mod toasts;

pub use buttons::*;
pub use decor::*;
pub use dialogs::*;
pub use empty_state::*;
pub use fields::*;
pub use info_grid::*;
pub use menu::*;
pub use progress::*;
pub use sheet::*;
pub use sidebar::*;
pub use toasts::*;

/// Runs single frames without a window, for the tests of the controls.
#[cfg(test)]
mod test_ui {
    use crate::ui::theme;
    use eframe::egui::{self, Event, Key, Modifiers, Rect, Ui, pos2, vec2};

    pub fn context() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx
    }

    pub fn press(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    pub fn frame<R>(ctx: &egui::Context, events: Vec<Event>, mut add: impl FnMut(&mut Ui) -> R) -> R {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
            events,
            ..Default::default()
        };
        let mut result = None;
        ctx.run_ui(input, |ui| result = Some(add(ui))).drop_without_applying_deltas();
        result.unwrap()
    }
}
