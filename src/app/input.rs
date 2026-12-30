//! Keyboard shortcuts, drag and drop.

use super::App;
use super::state::{DragItems, UndoOp, ViewMode};
use crate::core::trash;
use crate::ui::theme::{self, icon};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, Key, Margin, Rect, RichText, Stroke, Ui, vec2,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

impl App {
    pub(super) fn keyboard(&mut self, ctx: &egui::Context) {
        let cmd_comma = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Comma));
        if cmd_comma {
            self.open_accounts_sheet();
        }
        if !self.any_sheet_open() {
            use egui::Modifiers as M;
            let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
            if pressed(M::COMMAND, Key::T) && self.session.is_some() {
                self.new_tab(None);
            }
            if pressed(M::COMMAND, Key::W) {
                self.close_tab(self.active_tab);
            }
            let n = self.tabs.len();
            if n > 1 {
                if pressed(M::CTRL | M::SHIFT, Key::Tab) || pressed(M::COMMAND | M::SHIFT, Key::OpenBracket) {
                    self.switch_tab((self.active_tab + n - 1) % n);
                } else if pressed(M::CTRL, Key::Tab) || pressed(M::COMMAND | M::SHIFT, Key::CloseBracket) {
                    self.switch_tab((self.active_tab + 1) % n);
                }
            }
        }
        if self.any_sheet_open() {
            return;
        }
        if self.quicklook.is_some() {
            self.quicklook_keys(ctx);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            self.focus_search = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::I)) {
            self.show_inspector = !self.show_inspector;
            self.save_ui_state();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::ALT, Key::S)) {
            self.show_sidebar = !self.show_sidebar;
            self.save_ui_state();
        }
        if ctx.memory(|m| m.focused().is_some()) || self.rename.is_some() {
            return;
        }
        use egui::Modifiers as M;
        let mut events = Vec::new();
        ctx.input(|i| events = i.events.clone());
        let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if pressed(M::COMMAND | M::SHIFT, Key::N) {
            self.new_folder();
        }
        if pressed(M::COMMAND | M::SHIFT, Key::U) {
            self.pick_and_upload_files();
        }
        if pressed(M::COMMAND | M::SHIFT, Key::C) {
            if let Some(e) = self.selected_entries().first() {
                self.ctx.copy_text(e.key.clone());
                self.toast_info(tr!("Path copied", "Caminho copiado"));
            }
        }
        if pressed(M::COMMAND, Key::OpenBracket) {
            self.go_back();
        }
        if pressed(M::COMMAND, Key::CloseBracket) {
            self.go_forward();
        }
        if pressed(M::COMMAND, Key::ArrowUp) {
            self.go_up();
        }
        if pressed(M::COMMAND, Key::ArrowDown) || pressed(M::COMMAND, Key::O) {
            if let Some(e) = self.selected_entries().first().cloned() {
                self.open_entry(e);
            }
        }
        if pressed(M::COMMAND, Key::R) || pressed(M::NONE, Key::F5) {
            self.refresh_keep_selection();
        }
        if pressed(M::COMMAND, Key::A) {
            self.selected = self.view.iter().map(|&i| self.entries[i].key.clone()).collect();
            if self.next_page.is_some() {
                self.toast_info(tr!("Only the items already loaded were selected. Use \"Load all\" to include the rest.", "Só os itens já carregados foram selecionados. Use \"Carregar tudo\" para incluir o resto."));
            }
        }
        // The more specific shortcuts first: extra modifiers still match the plain ones.
        if pressed(M::COMMAND | M::ALT, Key::Backspace) || pressed(M::SHIFT, Key::Delete) {
            self.ask_delete_selected();
        }
        if pressed(M::COMMAND, Key::Backspace) || pressed(M::NONE, Key::Delete) {
            self.trash_selected();
        }
        if pressed(M::COMMAND, Key::Z) {
            self.undo_last();
        }
        for (k, mode) in [(Key::Num1, ViewMode::List), (Key::Num2, ViewMode::Icons), (Key::Num3, ViewMode::Gallery)] {
            if pressed(M::COMMAND, k) {
                self.set_view_mode(mode);
            }
        }
        if (pressed(M::NONE, Key::Enter) || pressed(M::NONE, Key::F2)) && !self.selected.is_empty() && !self.deny_write() {
            self.start_rename();
        }
        if pressed(M::NONE, Key::Backspace) {
            self.go_up();
        }
        if pressed(M::NONE, Key::Escape) {
            self.selected.clear();
            self.cursor = None;
        }
        if pressed(M::NONE, Key::Space) {
            if let Some(e) = self.selected_entries().first().cloned() {
                if e.is_dir {
                    self.navigate(e.key);
                } else {
                    self.open_quicklook(&e);
                }
            }
        }
        // Arrow keys move the selection; Shift extends it.
        let n = self.view.len();
        if n > 0 {
            let mut target = None;
            let mut extend = false;
            // In the icon view, up and down move a whole row.
            let (vert, horiz) = match self.view_mode {
                ViewMode::List => (1isize, 0isize),
                ViewMode::Icons => (self.grid_cols.max(1) as isize, 1),
                ViewMode::Gallery => (1, 1),
            };
            let mut moves = vec![
                (M::SHIFT, Key::ArrowDown, vert),
                (M::SHIFT, Key::ArrowUp, -vert),
                (M::NONE, Key::ArrowDown, vert),
                (M::NONE, Key::ArrowUp, -vert),
                (M::NONE, Key::PageDown, 15 * vert),
                (M::NONE, Key::PageUp, -15 * vert),
            ];
            if horiz > 0 {
                moves.extend([
                    (M::SHIFT, Key::ArrowRight, horiz),
                    (M::SHIFT, Key::ArrowLeft, -horiz),
                    (M::NONE, Key::ArrowRight, horiz),
                    (M::NONE, Key::ArrowLeft, -horiz),
                ]);
            }
            for (m, k, delta) in moves {
                if pressed(m, k) {
                    let cur = self.cursor.map(|c| c as isize).unwrap_or(if delta > 0 { -1 } else { n as isize });
                    target = Some((cur + delta).clamp(0, n as isize - 1) as usize);
                    extend = m == M::SHIFT;
                }
            }
            if pressed(M::NONE, Key::Home) {
                target = Some(0);
            }
            if pressed(M::NONE, Key::End) {
                target = Some(n - 1);
            }
            if let Some(t) = target {
                if extend {
                    let anchor = self.anchor.unwrap_or(t);
                    let (a, b) = if anchor <= t { (anchor, t) } else { (t, anchor) };
                    self.selected = (a..=b).map(|i| self.entries[self.view[i]].key.clone()).collect();
                    self.cursor = Some(t);
                    self.scroll_to = Some(t);
                } else {
                    self.select_only(t);
                }
            }
        }
        for ev in events {
            match ev {
                Event::Copy => self.copy_selected(false),
                Event::Cut => self.copy_selected(true),
                Event::Paste(_) if self.clip.is_some() => self.paste(),
                Event::Text(t) => {
                    // Type to select, as in Finder.
                    let mods = ctx.input(|i| i.modifiers);
                    if mods.command || mods.ctrl || t.trim().is_empty() {
                        continue;
                    }
                    let now = Instant::now();
                    if now.duration_since(self.typeahead.1) > Duration::from_millis(900) {
                        self.typeahead.0.clear();
                    }
                    self.typeahead.0.push_str(&t.to_lowercase());
                    self.typeahead.1 = now;
                    let q = self.typeahead.0.clone();
                    if let Some(vi) = self
                        .view
                        .iter()
                        .position(|&i| self.entries[i].name.to_lowercase().starts_with(&q))
                    {
                        self.select_only(vi);
                    }
                }
                _ => {}
            }
        }
    }

    fn quicklook_keys(&mut self, ctx: &egui::Context) {
        use egui::Modifiers as M;
        let pressed = |m: M, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(M::NONE, Key::Space) || pressed(M::NONE, Key::Escape) {
            self.quicklook = None;
            return;
        }
        let mut delta = 0isize;
        if pressed(M::NONE, Key::ArrowDown) || pressed(M::NONE, Key::ArrowRight) {
            delta = 1;
        }
        if pressed(M::NONE, Key::ArrowUp) || pressed(M::NONE, Key::ArrowLeft) {
            delta = -1;
        }
        if delta != 0 {
            let cur = self.cursor.unwrap_or(0) as isize;
            // Skip folders while flipping through previews.
            let mut i = cur + delta;
            while i >= 0 && (i as usize) < self.view.len() {
                let e = self.entries[self.view[i as usize]].clone();
                if !e.is_dir {
                    self.select_only(i as usize);
                    self.open_quicklook(&e);
                    break;
                }
                i += delta;
            }
        }
    }

    fn any_sheet_open(&self) -> bool {
        self.accounts_sheet.is_some()
            || self.confirm.is_some()
            || self.input.is_some()
            || self.share.is_some()
            || self.sync.is_some()
    }

    pub(super) fn dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.upload_paths(dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let p = theme::palette(ctx);
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            painter.rect_filled(screen, 0.0, p.accent.gamma_multiply(0.10));
            painter.rect_stroke(screen.shrink(6.0), CornerRadius::same(12), Stroke::new(3.0, p.accent), egui::StrokeKind::Inside);
            let text = match &self.bucket {
                _ if self.read_only() => tr!("This account is read-only", "Esta conta está em somente leitura").to_string(),
                Some(b) => trf!("Upload to {}", "Enviar para {}", if self.prefix.is_empty() { b.clone() } else { self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string() }),
                None => tr!("Open a bucket to upload files", "Abra um bucket para enviar arquivos").to_string(),
            };
            let pill = Rect::from_center_size(screen.center(), vec2(320.0, 60.0));
            painter.rect_filled(pill, CornerRadius::same(14), p.sheet);
            painter.text(pill.center(), Align2::CENTER_CENTER, text, theme::semibold(15.0), p.text);
        }
    }

    /// Items dropped on a folder: moved within a bucket, copied to another one
    /// (holding Alt/Option copies within a bucket too), like Finder.
    pub(super) fn drop_items(&mut self, items: &DragItems, dst_bucket: String, dst_prefix: String) {
        if self.deny_write() {
            return;
        }
        let Some(session) = self.session.clone() else { return };
        if dst_prefix == trash::PREFIX {
            if items.bucket == dst_bucket {
                self.trash_keys(items.keys.clone());
            }
            return;
        }
        let copy = items.bucket != dst_bucket || self.ctx.input(|i| i.modifiers.alt);
        let pairs: Vec<(String, String)> = items
            .keys
            .iter()
            .filter_map(|k| {
                let name = k.trim_end_matches('/').rsplit('/').next()?;
                let to = format!("{dst_prefix}{name}{}", if k.ends_with('/') { "/" } else { "" });
                let same_bucket = items.bucket == dst_bucket;
                // Already there, or a folder into itself.
                if same_bucket && (to == *k || (k.ends_with('/') && dst_prefix.starts_with(k.as_str()))) {
                    return None;
                }
                Some((k.clone(), to))
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        if !copy && self.bucket.as_deref() == Some(items.bucket.as_str()) {
            let gone: HashSet<&String> = pairs.iter().map(|p| &p.0).collect();
            self.entries.retain(|e| !gone.contains(&e.key));
            self.selected.clear();
            self.view_dirty = true;
        }
        let place = if dst_prefix.is_empty() {
            dst_bucket.clone()
        } else {
            dst_prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string()
        };
        let n = pairs.len();
        let what = if n == 1 { "1 item".to_string() } else { trf!("{n} items", "{n} itens") };
        let msg = if copy { trf!("{what} copied to \"{place}\"", "{what} copiado(s) para \"{place}\"") } else { trf!("{what} moved to \"{place}\"", "{what} movido(s) para \"{place}\"") };
        let undo = if copy {
            UndoOp::Copy { bucket: dst_bucket.clone(), keys: pairs.iter().map(|p| p.1.clone()).collect() }
        } else {
            UndoOp::Move { src_bucket: items.bucket.clone(), dst_bucket: dst_bucket.clone(), items: pairs.clone() }
        };
        let src_bucket = items.bucket.clone();
        self.job_undo(true, undo, async move {
            for (from, to) in &pairs {
                session.copy_tree(&src_bucket, from, &dst_bucket, to, !copy).await?;
            }
            Ok(msg)
        });
    }

    /// The floating label that follows the pointer while dragging items.
    pub(super) fn drag_overlay(&mut self, ctx: &egui::Context) {
        let Some(items) = egui::DragAndDrop::payload::<DragItems>(ctx) else { return };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            egui::DragAndDrop::clear_payload(ctx);
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else { return };
        let p = theme::palette(ctx);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let label = match items.keys.as_slice() {
            [one] => one.trim_end_matches('/').rsplit('/').next().unwrap_or(one).to_string(),
            many => trf!("{} items", "{} itens", many.len()),
        };
        let copy = ctx.input(|i| i.modifiers.alt);
        egui::Area::new(egui::Id::unique("drag_label"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos + vec2(14.0, 10.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(p.selection)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 4))
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if copy {
                                ui.label(RichText::new(icon::PLUS_CIRCLE).font(theme::ic(14.0)).color(Color32::WHITE));
                            }
                            ui.label(RichText::new(label).color(Color32::WHITE));
                        });
                    });
            });
        ctx.request_repaint();
    }

    /// Highlights a drop target and says whether the items were dropped on it.
    pub(super) fn drop_target(&self, ui: &Ui, resp: &egui::Response, rect: Rect) -> Option<Arc<DragItems>> {
        let p = theme::palette(ui.ctx());
        if resp.dnd_hover_payload::<DragItems>().is_some() {
            ui.painter().rect(rect, CornerRadius::same(6), p.accent.gamma_multiply(0.18), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        resp.dnd_release_payload::<DragItems>()
    }
}
