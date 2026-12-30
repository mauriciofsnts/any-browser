//! Moving around buckets and folders: listing, searching, sorting, selecting.

use super::state::{HeldList, SearchScope, SortColumn, ViewMode};
use super::{App, Msg};
use crate::core::s3::{Entry, Pages, Search};
use crate::core::trash;
use crate::ui::file_kind;
use eframe::egui;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// A deep search stops after this many results or pages, until asked to go on.
const SEARCH_LIMIT: usize = 2000;
pub(super) const SEARCH_PAGES: usize = 50;
/// Keys in a page of a listing (the most S3 sends per request).
pub(super) const PAGE_SIZE: usize = 1000;
/// Load the next page when this few rows are left below the visible ones.
const LOAD_AHEAD: usize = 200;
/// Lists longer than this are not fetched again after every change.
const AUTO_REFRESH_MAX: usize = 10 * PAGE_SIZE;
/// Quick listings finish before a spinner would be more than a blink.
const SPINNER_DELAY: Duration = Duration::from_millis(250);

impl App {
    fn location(&self) -> Option<(String, String)> {
        self.bucket.clone().map(|b| (b, self.prefix.clone()))
    }

    pub(super) fn go_to(&mut self, bucket: String, prefix: String, record: bool) {
        if record {
            if let Some(loc) = self.location() {
                if loc != (bucket.clone(), prefix.clone()) {
                    self.back.push(loc);
                    self.forward.clear();
                }
            }
        }
        self.open_location(bucket, prefix, false);
    }

    /// With `resume`, a folder still remembered opens as it was left, with
    /// its selection and scroll position.
    fn open_location(&mut self, bucket: String, prefix: String, resume: bool) {
        self.hold_list();
        if self.bucket.as_deref() != Some(bucket.as_str()) {
            self.bucket = Some(bucket.clone());
            self.versioning = None;
            if let Some(session) = self.session.clone() {
                let b = bucket.clone();
                self.spawn(async move {
                    Msg::Versioning {
                        result: session.versioning(&b).await,
                        bucket: b,
                    }
                });
            }
        }
        self.prefix = prefix;
        self.filter.clear();
        self.search_due = None;
        self.rename = None;
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        match self.take_visited() {
            Some(list) => self.show_visited(list, resume),
            None => {
                // What was on screen is already held; there is nothing here yet.
                self.awaiting_list = true;
                self.start_listing(false);
            }
        }
    }

    /// What is remembered of the open folder, if it has the item to reveal.
    fn take_visited(&mut self) -> Option<HeldList> {
        let (bucket, prefix) = self.location()?;
        // The folder on screen may be the one to go back to.
        if self.outgoing.as_ref().is_some_and(|o| o.bucket.as_ref() == Some(&bucket) && o.prefix == prefix) {
            self.visited.remember(self.outgoing.take()?);
        }
        let list = self.visited.take(&bucket, &prefix)?;
        match &self.reveal_key {
            Some(key) if !list.entries.iter().any(|e| &e.key == key) => None,
            _ => Some(list),
        }
    }

    /// Shows a remembered folder at once and brings it up to date, if that
    /// takes a single request. A longer list offers to refresh instead.
    fn show_visited(&mut self, list: HeldList, resume: bool) {
        self.stop_listing();
        self.drop_outgoing();
        self.replace_on_page = false;
        self.awaiting_list = false;
        self.more_failed = false;
        self.list_error = None;
        self.searched.clear();
        self.entries = list.entries;
        self.view = list.view;
        self.next_page = list.next_page;
        self.stale = list.stale;
        self.view_dirty = true;
        self.scroll_start_at(0.0);
        if resume {
            self.selected = list.selected;
            self.cursor = list.cursor;
            self.rebuild_view();
            self.anchor = self.cursor;
            let (mode, offset) = list.scroll;
            if mode == self.view_mode && mode != ViewMode::Gallery {
                self.scroll_start_at(offset);
                self.scroll_to = None;
            } else {
                self.scroll_to = self.cursor;
            }
        }
        if self.entries.len() <= PAGE_SIZE {
            self.start_listing(true);
        } else {
            self.reveal_key = None;
            self.stale = true;
        }
    }

    pub(super) fn open_bucket(&mut self, name: String) {
        self.go_to(name, String::new(), true);
    }

    pub(super) fn navigate(&mut self, prefix: String) {
        if let Some(b) = self.bucket.clone() {
            self.go_to(b, prefix, true);
        }
    }

    fn parent_prefix(&self) -> Option<String> {
        if self.prefix.is_empty() {
            return None;
        }
        let trimmed = self.prefix.trim_end_matches('/');
        Some(match trimmed.rfind('/') {
            Some(i) => trimmed[..=i].to_string(),
            None => String::new(),
        })
    }

    pub(super) fn go_up(&mut self) {
        if let Some(p) = self.parent_prefix() {
            let child = self.prefix.clone();
            self.reveal_key = Some(child.clone());
            self.navigate(p);
            // Like Finder: the folder you came from stays selected.
            self.selected.insert(child);
        }
    }

    pub(super) fn go_back(&mut self) {
        if let Some((b, p)) = self.back.pop() {
            if let Some(cur) = self.location() {
                self.forward.push(cur);
            }
            self.open_location(b, p, true);
        }
    }

    pub(super) fn go_forward(&mut self) {
        if let Some((b, p)) = self.forward.pop() {
            if let Some(cur) = self.location() {
                self.back.push(cur);
            }
            self.open_location(b, p, true);
        }
    }

    pub(super) fn refresh_keep_selection(&mut self) {
        self.start_listing(true);
    }

    /// Refreshes after a change. A long list would take many requests each
    /// time, so there the user is offered to refresh instead.
    pub(super) fn auto_refresh(&mut self) {
        if self.entries.len() > AUTO_REFRESH_MAX {
            self.stale = true;
        } else {
            self.start_listing(true);
        }
    }

    /// Stops the listing in progress and drops what is still on its way.
    pub(super) fn stop_listing(&mut self) {
        self.list_generation += 1;
        self.listing = false;
        if let Some(t) = self.list_task.take() {
            t.abort();
        }
    }

    /// Keeps the current list on screen until the next one arrives, so that
    /// opening a folder does not flash an empty list.
    fn hold_list(&mut self) {
        let nothing_shown = self.entries.is_empty() && self.awaiting_list;
        if self.outgoing.is_some() || self.session.is_none() || self.bucket.is_none() || nothing_shown {
            return;
        }
        self.rebuild_view();
        let scroll = match self.view_mode {
            // A position among filtered items means nothing in the whole folder.
            _ if !self.filter.is_empty() => 0.0,
            ViewMode::List => self.list_scroll,
            ViewMode::Icons => self.grid_scroll.0,
            ViewMode::Gallery => 0.0,
        };
        self.outgoing = Some(HeldList {
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            filter: self.filter.clone(),
            searched: self.searched.clone(),
            entries: std::mem::take(&mut self.entries),
            view: std::mem::take(&mut self.view),
            next_page: self.next_page.take(),
            stale: self.stale,
            selected: self.selected.clone(),
            cursor: self.cursor,
            scroll_to: None,
            list_error: self.list_error.take(),
            scroll: (self.view_mode, scroll),
            since: Instant::now(),
        });
    }

    pub(super) fn drop_outgoing(&mut self) {
        if let Some(left) = self.outgoing.take() {
            self.visited.remember(left);
            self.scroll_start_at(0.0);
        }
    }

    fn scroll_start_at(&mut self, offset: f32) {
        self.scroll_start = Some(offset);
        self.list_scroll = offset;
        self.grid_scroll.0 = offset;
    }

    /// Whether a listing is taking long enough to say so.
    pub(super) fn listing_is_slow(&self) -> bool {
        if !self.listing {
            return false;
        }
        let due = SPINNER_DELAY.saturating_sub(self.listing_since.elapsed());
        if !due.is_zero() {
            self.ctx.request_repaint_after(due);
        }
        due.is_zero()
    }

    pub(super) fn cursor_key(&self) -> Option<String> {
        let &i = self.view.get(self.cursor?)?;
        self.entries.get(i).map(|e| e.key.clone())
    }

    /// Runs `f` with the list that is on screen in place of the open one: they
    /// differ while a folder loads. Only for drawing, never for acting on items.
    pub(super) fn with_shown_list<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(mut held) = self.outgoing.take() else { return f(self) };
        self.swap_list(&mut held);
        let result = f(self);
        self.swap_list(&mut held);
        self.outgoing = Some(held);
        result
    }

    fn swap_list(&mut self, o: &mut HeldList) {
        use std::mem::swap;
        swap(&mut self.bucket, &mut o.bucket);
        swap(&mut self.prefix, &mut o.prefix);
        swap(&mut self.filter, &mut o.filter);
        swap(&mut self.searched, &mut o.searched);
        swap(&mut self.entries, &mut o.entries);
        swap(&mut self.view, &mut o.view);
        swap(&mut self.next_page, &mut o.next_page);
        swap(&mut self.stale, &mut o.stale);
        swap(&mut self.selected, &mut o.selected);
        swap(&mut self.cursor, &mut o.cursor);
        swap(&mut self.scroll_to, &mut o.scroll_to);
        swap(&mut self.list_error, &mut o.list_error);
    }

    pub(super) fn in_trash(&self) -> bool {
        self.prefix == trash::PREFIX
    }

    /// The search box looks beyond the open folder.
    pub(super) fn deep_search(&self) -> bool {
        !self.filter.is_empty() && self.search_scope != SearchScope::Folder && !self.in_trash()
    }

    /// Lists the open folder, or runs the search when one is active: the
    /// first page, or as much as was loaded. With `keep`, the current list
    /// stays until the new one arrives.
    pub(super) fn start_listing(&mut self, keep: bool) {
        if self.session.is_none() || self.bucket.is_none() {
            return;
        }
        self.stop_listing();
        let selected = self.selected.iter().next().filter(|_| keep && self.selected.len() == 1).cloned();
        let mut pages = Pages { until: self.reveal_key.take().or(selected), ..Pages::first(1) };
        if self.deep_search() {
            self.searched = self.filter.clone();
            pages = Pages::first(SEARCH_PAGES);
        } else {
            if keep && self.searched.is_empty() {
                pages.max = self.entries.len().div_ceil(PAGE_SIZE).max(1);
            }
            self.searched.clear();
        }
        self.replace_on_page = keep;
        if !keep {
            self.hold_list();
            self.list_error = None;
            self.entries.clear();
            self.view.clear();
            self.next_page = None;
        }
        self.awaiting_list = !keep || self.deep_search();
        self.stale = false;
        self.search_due = None;
        self.fetch(pages);
    }

    /// Continues a listing or search from where it stopped.
    pub(super) fn load_more(&mut self, max: usize) {
        if self.listing || self.next_page.is_none() {
            return;
        }
        self.fetch(Pages { from: self.next_page.clone(), max, until: None });
    }

    /// Loads the next page as the end of the list comes near. Only in name
    /// order, the server's own: in any other, new items would land anywhere.
    pub(super) fn scrolled_to(&mut self, last_visible: usize) {
        if last_visible + LOAD_AHEAD >= self.view.len() && self.loads_by_scrolling() {
            self.load_more(1);
        }
    }

    pub(super) fn loads_by_scrolling(&self) -> bool {
        self.sort == (SortColumn::Name, true) && self.filter.is_empty() && !self.more_failed
    }

    fn fetch(&mut self, pages: Pages) {
        let (Some(session), Some(bucket)) = (self.session.clone(), self.bucket.clone()) else {
            return;
        };
        let generation = self.list_generation;
        self.view_dirty = true;
        self.listing = true;
        self.listing_since = Instant::now();
        self.more_failed = false;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let send = move |entries: Vec<Entry>, next: Option<String>| {
            let _ = tx.send(Msg::ListPage { generation, entries, next });
            ctx.request_repaint();
        };
        let task = if !self.searched.is_empty() {
            let base = match self.search_scope {
                SearchScope::Bucket => String::new(),
                _ => self.prefix.clone(),
            };
            let seen_dirs = match pages.from {
                Some(_) => self.entries.iter().filter(|e| e.is_dir).map(|e| e.key.clone()).collect(),
                None => HashSet::new(),
            };
            let search = Search { seen_dirs, ..Search::new(&self.searched, SEARCH_LIMIT) };
            self.spawn(async move {
                let result = session.search(&bucket, &base, search, pages, send).await;
                Msg::ListDone { generation, result }
            })
        } else {
            let prefix = self.prefix.clone();
            // A refresh swaps the list in one go, so it does not shrink and
            // jump. Otherwise send ever bigger batches: each one is sorted.
            let hold = self.replace_on_page;
            let mut sent = if hold { 0 } else { self.entries.len() };
            self.spawn(async move {
                let mut batch = Vec::new();
                let mut next = pages.from.clone();
                let result = session
                    .list_folder(&bucket, &prefix, pages, |entries, token| {
                        batch.extend(entries);
                        next = token;
                        if !hold && batch.len() >= sent.clamp(1, 50 * PAGE_SIZE) {
                            sent += batch.len();
                            send(std::mem::take(&mut batch), next.clone());
                        }
                    })
                    .await;
                if !hold || result.is_ok() {
                    send(batch, next);
                }
                Msg::ListDone { generation, result }
            })
        };
        self.list_task = Some(task);
    }

    /// Called when the search text changes.
    pub(super) fn on_filter_changed(&mut self) {
        self.view_dirty = true;
        if self.filter.is_empty() {
            self.search_due = None;
            if !self.searched.is_empty() {
                // Back from search results to the folder.
                self.start_listing(false);
            }
        } else if self.deep_search() {
            self.search_due = Some(Instant::now() + Duration::from_millis(350));
        }
    }

    pub(super) fn set_search_scope(&mut self, scope: SearchScope) {
        if self.search_scope == scope {
            return;
        }
        self.search_scope = scope;
        if self.filter.is_empty() {
            return;
        }
        if scope == SearchScope::Folder {
            if !self.searched.is_empty() {
                self.start_listing(false);
            }
        } else {
            self.start_listing(true);
        }
    }

    /// Search result → its folder, with the item selected.
    pub(super) fn reveal(&mut self, e: &Entry) {
        let Some(bucket) = self.bucket.clone() else { return };
        self.reveal_key = Some(e.key.clone());
        self.go_to(bucket, parent_of(&e.key), true);
        self.selected.insert(e.key.clone());
    }

    pub(super) fn rebuild_view(&mut self) {
        if !self.view_dirty {
            return;
        }
        self.view_dirty = false;
        let cursor_key = self.cursor_key();
        let filter = self.filter.to_lowercase();
        let mut view: Vec<usize> = (0..self.entries.len())
            .filter(|&i| filter.is_empty() || self.entries[i].name.to_lowercase().contains(&filter))
            .collect();
        let (col, asc) = self.sort;
        let entries = &self.entries;
        view.sort_by(|&a, &b| {
            let (a, b) = (&entries[a], &entries[b]);
            let ord = match col {
                SortColumn::Name => b.is_dir.cmp(&a.is_dir).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Size => a.size.cmp(&b.size).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Modified => a.modified.cmp(&b.modified).then_with(|| natord(&a.name, &b.name)),
                SortColumn::Kind => file_kind::kind_label(&a.name, a.is_dir)
                    .cmp(&file_kind::kind_label(&b.name, b.is_dir))
                    .then_with(|| natord(&a.name, &b.name)),
            };
            if asc { ord } else { ord.reverse() }
        });
        self.view = view;
        // Drop selected keys that are gone; keep the cursor on the same item.
        let present: HashSet<&String> = self.view.iter().map(|&i| &self.entries[i].key).collect();
        if !self.listing {
            self.selected.retain(|k| present.contains(k));
        }
        self.cursor = cursor_key.and_then(|k| self.view.iter().position(|&i| self.entries[i].key == k));
        if self.cursor.is_none() && self.selected.len() == 1 {
            let k = self.selected.iter().next().cloned().unwrap_or_default();
            self.cursor = self.view.iter().position(|&i| self.entries[i].key == k);
            self.scroll_to = self.cursor;
        }
    }

    pub(super) fn selected_entries(&self) -> Vec<Entry> {
        self.view
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|e| self.selected.contains(&e.key))
            .cloned()
            .collect()
    }

    pub(super) fn select_only(&mut self, vi: usize) {
        if let Some(&i) = self.view.get(vi) {
            self.selected.clear();
            self.selected.insert(self.entries[i].key.clone());
            self.cursor = Some(vi);
            self.anchor = Some(vi);
            self.scroll_to = Some(vi);
        }
    }

    pub(super) fn click_row(&mut self, vi: usize, mods: egui::Modifiers) {
        let key = self.entries[self.view[vi]].key.clone();
        if mods.shift {
            let from = self.anchor.unwrap_or(vi);
            let (a, b) = if from <= vi { (from, vi) } else { (vi, from) };
            if !mods.command {
                self.selected.clear();
            }
            for i in a..=b {
                self.selected.insert(self.entries[self.view[i]].key.clone());
            }
            self.cursor = Some(vi);
        } else if mods.command {
            if !self.selected.remove(&key) {
                self.selected.insert(key);
            }
            self.cursor = Some(vi);
            self.anchor = Some(vi);
        } else {
            self.selected.clear();
            self.selected.insert(key);
            self.cursor = Some(vi);
            self.anchor = Some(vi);
        }
    }

    pub(super) fn set_view_mode(&mut self, mode: ViewMode) {
        if self.view_mode != mode {
            self.view_mode = mode;
            self.rename = None;
            self.scroll_to = self.cursor;
            self.save_ui_state();
        }
    }

    pub(super) fn location_label(&self) -> String {
        match &self.bucket {
            Some(b) if self.prefix.is_empty() => format!("\"{b}\""),
            Some(_) => format!("\"{}\"", self.prefix.trim_end_matches('/').rsplit('/').next().unwrap_or_default()),
            None => String::new(),
        }
    }
}

/// The folder an item is in ("" for the bucket's top level).
pub(super) fn parent_of(key: &str) -> String {
    let t = key.trim_end_matches('/');
    match t.rfind('/') {
        Some(i) => t[..=i].to_string(),
        None => String::new(),
    }
}

/// Natural sort: "file2" before "file10".
fn natord(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (na, nb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "file2", "File1"];
        v.sort_by(|a, b| natord(a, b));
        assert_eq!(v, vec!["File1", "file2", "file10"]);
    }
}
