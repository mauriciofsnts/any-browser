//! Screenshot mode, for development.

use super::App;
use super::state::{SearchScope, ViewMode};
use crate::core::transfer::{Direction, NewTransfer};
use crate::core::trash;
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Screenshot/demo mode for development, enabled only by environment
/// variables. It uses an in-memory account and never writes settings.
///
/// ANYBROWSER_DEMO=endpoint,access_key,secret  ANYBROWSER_DEMO_BUCKET=…
/// ANYBROWSER_DEMO_PREFIX=…  ANYBROWSER_DEMO_SELECT=name  ANYBROWSER_DEMO_SHOW=info|quicklook|accounts|confirm|share|transfers|menu
/// ANYBROWSER_LANG=en|pt  ANYBROWSER_THEME=dark|light  ANYBROWSER_SCREENSHOT=out.png
pub(super) struct Demo {
    pub(super) view: Option<String>,
    pub(super) search: Option<String>,
    pub(super) bucket: Option<String>,
    pub(super) prefix: String,
    pub(super) select: Option<String>,
    pub(super) show: String,
    pub(super) screenshot: Option<PathBuf>,
    pub(super) step: u8,
    pub(super) at: Instant,
}

impl App {
    pub(super) fn demo_tick(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.demo.take() else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        let settled = !self.listing && !self.buckets_loading && self.busy == 0;
        match d.step {
            0 if settled && !self.buckets.is_empty() => {
                if let Some(b) = d.bucket.clone() {
                    self.go_to(b, d.prefix.clone(), false);
                }
                d.step = 1;
            }
            0 if d.at.elapsed() > Duration::from_secs(4) => d.step = 1,
            1 if settled => {
                if let Some(name) = &d.select {
                    for n in name.split('|') {
                        if let Some(e) = self.entries.iter().find(|e| e.name == n) {
                            self.selected.insert(e.key.clone());
                        }
                    }
                    self.view_dirty = true;
                    self.rebuild_view();
                    self.cursor = self.view.iter().position(|&i| self.selected.contains(&self.entries[i].key));
                    self.anchor = self.cursor;
                }
                match d.view.as_deref() {
                    Some("icons") => self.view_mode = ViewMode::Icons,
                    Some("gallery") => self.view_mode = ViewMode::Gallery,
                    _ => {}
                }
                if let Some(q) = d.search.clone() {
                    self.search_scope = SearchScope::Bucket;
                    self.filter = q;
                    self.start_listing(false);
                }
                if d.show.contains("tabs") {
                    let b = self.bucket.clone();
                    self.new_tab(Some(("relatorios".into(), String::new())));
                    if let Some(b) = b {
                        self.new_tab(Some((b, trash::PREFIX.into())));
                    }
                    self.switch_tab(0);
                }
                if d.show.contains("undo") {
                    self.toast_undo(tr!("2 items moved to the Trash", "2 itens movidos para a Lixeira"));
                }
                if d.show.contains("trash") {
                    // Put the selection in the trash, then open it.
                    self.trash_selected();
                    d.step = 10;
                    self.demo = Some(d);
                    return;
                }
                let sel = self.selected_entries();
                if d.show.contains("quicklook") {
                    if let Some(e) = sel.first() {
                        self.open_quicklook(e);
                    }
                }
                if d.show.contains("accounts") {
                    self.open_accounts_sheet();
                }
                if d.show.contains("disconnected") {
                    self.disconnect();
                }
                if d.show.contains("confirm") {
                    self.ask_delete_selected();
                }
                if d.show.contains("share") {
                    if let Some(e) = sel.first() {
                        self.open_share(e);
                    }
                }
                if d.show.contains("sync") {
                    self.open_sync_sheet();
                }
                if d.show.contains("toast") {
                    self.toast_ok(tr!("3 items copied", "3 itens copiados"));
                }
                if d.show.contains("transfers") || d.show.contains("queue") {
                    // Some long-running downloads to show progress.
                    if let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) {
                        let count = if d.show.contains("queue") { 40 } else { 4 };
                        for e in self.entries.iter().filter(|e| !e.is_dir).take(count) {
                            self.transfers.enqueue(
                                session.clone(),
                                NewTransfer::new(Direction::Download, bucket.clone(), e.key.clone(), std::env::temp_dir().join("any-browser-demo").join(&e.name), e.size),
                            );
                        }
                    }
                }
                d.step = 2;
                d.at = Instant::now();
            }
            2 if d.at.elapsed() > Duration::from_millis(if d.show.contains("transfers") { 150 } else { 1400 }) => {
                if d.show.contains("transfers") {
                    egui::Popup::open_id(ctx, egui::Id::unique("transfers_popup"));
                }
                d.step = 3;
                d.at = Instant::now();
            }
            3 if d.at.elapsed() > Duration::from_millis(500) => {
                if let Some(path) = d.screenshot.clone() {
                    let c = ctx.clone();
                    ctx.request_screenshot(move |img| {
                        let (w, h) = (img.width() as u32, img.height() as u32);
                        if let Some(buf) = image::RgbaImage::from_raw(w, h, img.as_raw().to_vec()) {
                            let _ = buf.save(&path);
                        }
                        c.send_viewport_cmd(egui::ViewportCommand::Close);
                    });
                }
                d.step = 4;
                d.at = Instant::now();
            }
            10 if settled => {
                if let Some(b) = self.bucket.clone() {
                    self.go_to(b, trash::PREFIX.into(), true);
                }
                d.step = 2;
                d.at = Instant::now();
            }
            // Safety net so a demo run never lingers.
            4 if d.screenshot.is_some() && d.at.elapsed() > Duration::from_secs(4) => std::process::exit(0),
            _ => {}
        }
        self.demo = Some(d);
    }
}
