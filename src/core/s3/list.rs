//! Listing and searching the keys of a bucket.

use super::{Entry, ObjectInfo, Pages, S3Ctx, Session, to_chrono};
use anyhow::Result;

impl Session {
    /// Lists one level of a folder, calling `page` for every page received
    /// with its entries and, when there is more, where to continue.
    pub async fn list_folder(
        &self,
        bucket: &str,
        prefix: &str,
        pages: Pages,
        mut page: impl FnMut(Vec<Entry>, Option<String>),
    ) -> Result<()> {
        let client = self.client(bucket).await;
        let mut token = pages.from.clone();
        let mut fetched = 0;
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .delimiter("/")
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            let mut entries = Vec::new();
            for p in resp.common_prefixes() {
                let key = p.prefix().unwrap_or_default().to_string();
                let name = key[prefix.len()..].trim_end_matches('/').to_string();
                entries.push(Entry {
                    name,
                    key,
                    is_dir: true,
                    size: 0,
                    modified: None,
                });
            }
            for o in resp.contents() {
                let key = o.key().unwrap_or_default().to_string();
                if key == prefix {
                    continue; // the folder marker itself
                }
                entries.push(Entry {
                    name: key[prefix.len()..].to_string(),
                    key,
                    is_dir: false,
                    size: o.size().unwrap_or(0).max(0) as u64,
                    modified: to_chrono(o.last_modified()),
                });
            }
            fetched += 1;
            // Files and folders come in separate lists, each in key order.
            let last_key = entries.iter().map(|e| e.key.as_str()).max().map(str::to_string);
            token = resp.next_continuation_token().filter(|_| resp.is_truncated().unwrap_or(false)).map(str::to_string);
            page(entries, token.clone());
            if token.is_none() || pages.enough(fetched, last_key.as_deref()) {
                return Ok(());
            }
        }
    }

    /// Whether a file, or anything in a folder (key ending in `/`), exists.
    /// One request, however big the folder.
    pub async fn exists(&self, bucket: &str, key: &str) -> Result<bool> {
        let client = self.client(bucket).await;
        let resp = client.list_objects_v2().bucket(bucket).prefix(key).max_keys(1).send().await.s3()?;
        // The key itself sorts before everything it is a prefix of.
        Ok(resp.contents().first().and_then(|o| o.key()).is_some_and(|k| key.ends_with('/') || k == key))
    }

    /// Every object under a prefix (recursive).
    pub async fn list_all(&self, bucket: &str, prefix: &str) -> Result<Vec<ObjectInfo>> {
        let client = self.client(bucket).await;
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            for o in resp.contents() {
                out.push(ObjectInfo {
                    key: o.key().unwrap_or_default().to_string(),
                    size: o.size().unwrap_or(0).max(0) as u64,
                    modified: to_chrono(o.last_modified()),
                });
            }
            match resp.next_continuation_token() {
                Some(t) if resp.is_truncated().unwrap_or(false) => token = Some(t.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    /// Searches every key under `prefix` for names containing `query`
    /// (case-insensitive). Folders match by name too, also those that exist
    /// only as part of longer keys. Results arrive page by page, with where
    /// to continue; the search stops after `pages` or `limit` results.
    /// `seen_dirs` has the folders already found, when continuing.
    pub async fn search(
        &self,
        bucket: &str,
        prefix: &str,
        query: &str,
        limit: usize,
        pages: Pages,
        mut seen_dirs: std::collections::HashSet<String>,
        mut page: impl FnMut(Vec<Entry>, Option<String>),
    ) -> Result<()> {
        let client = self.client(bucket).await;
        let query = query.to_lowercase();
        let mut found = 0usize;
        let mut fetched = 0;
        let mut token = pages.from.clone();
        loop {
            let resp = client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(token.take())
                .send()
                .await
                .s3()?;
            let mut entries = Vec::new();
            for o in resp.contents() {
                let key = o.key().unwrap_or_default();
                if crate::core::trash::is_trash_key(key) {
                    continue;
                }
                let rel = &key[prefix.len().min(key.len())..];
                // Folders along the way.
                let mut end = 0;
                while let Some(i) = rel[end..].find('/') {
                    let seg_start = end;
                    end += i + 1;
                    let seg = &rel[seg_start..end - 1];
                    let dir_key = format!("{prefix}{}", &rel[..end]);
                    if seg.to_lowercase().contains(&query) && seen_dirs.insert(dir_key.clone()) {
                        entries.push(Entry { name: seg.to_string(), key: dir_key, is_dir: true, size: 0, modified: None });
                    }
                }
                if key.ends_with('/') {
                    continue;
                }
                let name = &rel[end..];
                if name.to_lowercase().contains(&query) {
                    entries.push(Entry {
                        name: name.to_string(),
                        key: key.to_string(),
                        is_dir: false,
                        size: o.size().unwrap_or(0).max(0) as u64,
                        modified: to_chrono(o.last_modified()),
                    });
                }
            }
            found += entries.len();
            fetched += 1;
            token = resp.next_continuation_token().filter(|_| resp.is_truncated().unwrap_or(false)).map(str::to_string);
            page(entries, token.clone());
            if token.is_none() || found >= limit || fetched >= pages.max {
                return Ok(());
            }
        }
    }
}
