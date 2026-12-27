//! Dialogs, one file each.

mod accounts;
mod confirm;
mod input;
mod share;
mod sync;

use crate::app::App;
use eframe::egui;

impl App {
    pub(super) fn sheets(&mut self, ctx: &egui::Context) {
        self.accounts_sheet_ui(ctx);
        self.input_sheet(ctx);
        self.confirm_sheet(ctx);
        self.share_sheet(ctx);
        self.sync_sheet(ctx);
        self.quicklook_ui(ctx);
    }
}
