//! Tabs and the tab bar.

use super::App;
use super::state::{SearchScope, TabState};
use crate::core::trash;
use crate::ui::theme::{self, icon};
use crate::ui::widgets::sc;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Ui, pos2, vec2,
};
use std::collections::HashSet;

impl App {
    fn take_tab(&mut self) -> TabState {
        TabState {
            bucket: self.bucket.take(),
            versioning: self.versioning.take(),
            prefix: std::mem::take(&mut self.prefix),
            entries: std::mem::take(&mut self.entries),
            next_page: self.next_page.take(),
            stale: std::mem::take(&mut self.stale),
            filter: std::mem::take(&mut self.filter),
            sort: self.sort,
            selected: std::mem::take(&mut self.selected),
            cursor: self.cursor.take(),
            back: std::mem::take(&mut self.back),
            forward: std::mem::take(&mut self.forward),
            view_mode: self.view_mode,
            search_scope: self.search_scope,
        }
    }

    /// Brings a tab to the front: shows what it had and refreshes it.
    fn put_tab(&mut self, t: TabState) {
        // Results still arriving for the tab that left are dropped.
        self.stop_listing();
        self.more_failed = false;
        self.replace_on_page = false;
        if let Some(left) = self.outgoing.take() {
            self.visited.remember(left);
        }
        self.awaiting_list = false;
        self.list_error = None;
        self.search_due = None;
        self.searched.clear();
        self.next_page = t.next_page;
        self.stale = t.stale;
        self.bucket = t.bucket;
        self.versioning = t.versioning;
        self.prefix = t.prefix;
        self.entries = t.entries;
        self.filter = t.filter;
        self.sort = t.sort;
        self.selected = t.selected;
        self.cursor = t.cursor;
        self.anchor = t.cursor;
        self.back = t.back;
        self.forward = t.forward;
        self.view_mode = t.view_mode;
        self.search_scope = t.search_scope;
        self.view.clear();
        self.view_dirty = true;
        self.rename = None;
        self.scroll_to = self.cursor;
        self.inspector.reset_for(None);
        if self.deep_search() {
            self.start_listing(true);
        } else if self.bucket.is_some() {
            self.auto_refresh();
            // A tab left before its folder loaded has nothing to show either.
            self.awaiting_list |= self.listing && self.entries.is_empty();
        }
    }

    pub(super) fn switch_tab(&mut self, i: usize) {
        if i == self.active_tab || i >= self.tabs.len() {
            return;
        }
        let cur = self.take_tab();
        self.tabs[self.active_tab] = Some(cur);
        self.active_tab = i;
        if let Some(t) = self.tabs[i].take() {
            self.put_tab(t);
        }
    }

    /// ⌘T: a new tab, at `location` or where the current tab is.
    pub(super) fn new_tab(&mut self, location: Option<(String, String)>) {
        let cur = self.take_tab();
        let location = location.or_else(|| cur.bucket.clone().map(|b| (b, cur.prefix.clone())));
        let (sort, mode) = (cur.sort, cur.view_mode);
        self.tabs[self.active_tab] = Some(cur);
        self.active_tab += 1;
        self.tabs.insert(self.active_tab, None);
        self.put_tab(TabState {
            bucket: None,
            versioning: None,
            prefix: String::new(),
            entries: Vec::new(),
            next_page: None,
            stale: false,
            filter: String::new(),
            sort,
            selected: HashSet::new(),
            cursor: None,
            back: Vec::new(),
            forward: Vec::new(),
            view_mode: mode,
            search_scope: SearchScope::Folder,
        });
        if let Some((b, p)) = location {
            self.go_to(b, p, false);
        }
    }

    pub(super) fn close_tab(&mut self, i: usize) {
        if self.tabs.len() <= 1 || i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if i == self.active_tab {
            self.active_tab = i.min(self.tabs.len() - 1);
            if let Some(t) = self.tabs[self.active_tab].take() {
                self.put_tab(t);
            }
        } else if i < self.active_tab {
            self.active_tab -= 1;
        }
    }

    /// Where tab `i` is (bucket, folder) and its title.
    fn tab_info(&self, i: usize) -> (Option<String>, String, String) {
        let (bucket, prefix, filter) = match &self.tabs[i] {
            None => (self.bucket.clone(), self.prefix.clone(), self.filter.clone()),
            Some(t) => (t.bucket.clone(), t.prefix.clone(), t.filter.clone()),
        };
        let title = if !filter.is_empty() {
            trf!("Searching \"{filter}\"", "Buscando \"{filter}\"")
        } else {
            match &bucket {
                None => "Any Browser".to_string(),
                Some(b) if prefix.is_empty() => b.clone(),
                Some(_) if prefix == trash::PREFIX => tr!("Trash", "Lixeira").to_string(),
                Some(_) => prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string(),
            }
        };
        (bucket, prefix, title)
    }

    /// Finder-style tabs, shown when there is more than one.
    pub(super) fn tab_bar(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let full = ui.max_rect();
        let plus_w = 32.0;
        let n = self.tabs.len();
        let w = (full.width() - plus_w) / n as f32;
        let track = if p.dark { Color32::from_rgb(30, 30, 32) } else { Color32::from_rgb(222, 222, 226) };
        ui.painter().rect_filled(full, CornerRadius::ZERO, track);
        let mut switch = None;
        let mut close = None;
        let mut dropped = None;
        for i in 0..n {
            let r = Rect::from_min_size(pos2(full.left() + i as f32 * w, full.top()), vec2(w, full.height()));
            let resp = ui.interact(r, ui.scope_id().with(("tab", i)), Sense::click());
            let active = i == self.active_tab;
            let fill = if active {
                p.toolbar
            } else if resp.hovered() {
                theme::blend(track, p.hover)
            } else {
                track
            };
            ui.painter().rect_filled(r, CornerRadius::ZERO, fill);
            if i + 1 < n {
                ui.painter().vline(r.right(), r.y_range().shrink(6.0), Stroke::new(1.0, p.separator));
            }
            let (bucket, prefix, title) = self.tab_info(i);
            let galley = {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    title.clone(),
                    if active { theme::semibold(12.0) } else { FontId::proportional(12.0) },
                    if active { p.text } else { p.secondary },
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 60.0);
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
            ui.painter().galley(r.center() - galley.size() / 2.0, galley, p.text);
            // Close button on the left, shown on hover like Finder.
            if resp.hovered() || active {
                let cr = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(18.0, 18.0));
                let cresp = ui.interact(cr, ui.scope_id().with(("tab_close", i)), Sense::click());
                if cresp.hovered() {
                    ui.painter().rect_filled(cr, CornerRadius::same(4), p.hover);
                }
                if resp.hovered() || cresp.hovered() {
                    ui.painter().text(cr.center(), Align2::CENTER_CENTER, icon::X, theme::ic(11.0), p.secondary);
                }
                if cresp.on_hover_text(trf!("Close tab  {}", "Fechar aba  {}", sc(true, false, "W"))).clicked() {
                    close = Some(i);
                }
            }
            if resp.clicked() {
                switch = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            // Items dropped on a tab go to that tab's folder.
            if let Some(b) = bucket {
                if prefix != trash::PREFIX {
                    if let Some(items) = self.drop_target(ui, &resp, r.shrink(2.0)) {
                        dropped = Some((items, b, prefix));
                    }
                }
            }
        }
        let pr = Rect::from_min_max(pos2(full.right() - plus_w, full.top()), full.max);
        let presp = ui.interact(pr, ui.scope_id().with("tab_plus"), Sense::click());
        if presp.hovered() {
            ui.painter().rect_filled(pr.shrink(4.0), CornerRadius::same(5), p.hover);
        }
        ui.painter().text(pr.center(), Align2::CENTER_CENTER, icon::PLUS, theme::ic(14.0), p.secondary);
        if presp.on_hover_text(trf!("New tab  {}", "Nova aba  {}", sc(true, false, "T"))).clicked() {
            self.new_tab(None);
        }
        ui.painter().hline(full.x_range(), full.bottom() - 0.5, Stroke::new(1.0, p.separator));
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = switch {
            self.switch_tab(i);
        }
        if let Some((items, b, prefix)) = dropped {
            self.drop_items(&items, b, prefix);
        }
    }
}
