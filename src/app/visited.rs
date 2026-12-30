//! Folders left behind, kept so that coming back to one shows it at once.

use super::browse::PAGE_SIZE;
use super::state::HeldList;

const MAX_FOLDERS: usize = 50;
/// Entries of all the folders together, to bound the memory used.
const MAX_ENTRIES: usize = 50_000;

/// Least recently left first.
#[derive(Default)]
pub(super) struct Visited(Vec<HeldList>);

impl Visited {
    /// Keeps a list, unless it is not what its folder has (search results or
    /// a listing that failed).
    pub(super) fn remember(&mut self, list: HeldList) {
        if !list.searched.is_empty() || list.list_error.is_some() {
            return;
        }
        self.0.retain(|l| l.bucket != list.bucket || l.prefix != list.prefix);
        self.0.push(list);
        while self.0.len() > MAX_FOLDERS || self.0.iter().map(|l| l.entries.len()).sum::<usize>() > MAX_ENTRIES {
            self.0.remove(0);
        }
    }

    pub(super) fn take(&mut self, bucket: &str, prefix: &str) -> Option<HeldList> {
        let i = self.0.iter().position(|l| l.bucket.as_deref() == Some(bucket) && l.prefix == prefix)?;
        Some(self.0.remove(i))
    }

    /// Something changed in the account. Short lists are fetched again when
    /// shown, but long ones are not, so they can no longer be trusted.
    pub(super) fn forget_long(&mut self) {
        self.0.retain(|l| l.entries.len() <= PAGE_SIZE);
    }

    pub(super) fn forget_bucket(&mut self, bucket: &str) {
        self.0.retain(|l| l.bucket.as_deref() != Some(bucket));
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::ViewMode;
    use crate::core::s3::Entry;
    use std::collections::HashSet;
    use std::time::Instant;

    fn list(prefix: &str, n: usize) -> HeldList {
        let entry = Entry { name: String::new(), key: String::new(), is_dir: false, size: 0, modified: None };
        HeldList {
            bucket: Some("b".into()),
            prefix: prefix.into(),
            filter: String::new(),
            searched: String::new(),
            entries: vec![entry; n],
            view: Vec::new(),
            next_page: None,
            stale: false,
            selected: HashSet::new(),
            cursor: None,
            scroll_to: None,
            list_error: None,
            scroll: (ViewMode::List, 0.0),
            since: Instant::now(),
        }
    }

    #[test]
    fn keeps_the_last_list_of_each_folder() {
        let mut v = Visited::default();
        v.remember(list("a/", 1));
        v.remember(list("a/", 2));
        assert!(v.take("other", "a/").is_none());
        assert_eq!(v.take("b", "a/").unwrap().entries.len(), 2);
        assert!(v.take("b", "a/").is_none());
    }

    #[test]
    fn skips_searches_and_failures() {
        let mut v = Visited::default();
        v.remember(HeldList { searched: "x".into(), ..list("a/", 1) });
        v.remember(HeldList { list_error: Some("x".into()), ..list("a/", 0) });
        assert!(v.take("b", "a/").is_none());
    }

    #[test]
    fn stays_within_its_limits() {
        let mut v = Visited::default();
        for i in 0..=MAX_FOLDERS {
            v.remember(list(&format!("{i}/"), 1));
        }
        assert!(v.take("b", "0/").is_none());
        assert!(v.take("b", "1/").is_some());
        v.remember(list("big/", MAX_ENTRIES));
        assert!(v.take("b", "2/").is_none());
        assert!(v.take("b", "big/").is_some());
    }

    #[test]
    fn a_change_forgets_only_long_lists() {
        let mut v = Visited::default();
        v.remember(list("short/", PAGE_SIZE));
        v.remember(list("long/", PAGE_SIZE + 1));
        v.forget_long();
        assert!(v.take("b", "long/").is_none());
        assert!(v.take("b", "short/").is_some());
    }
}
