//! A per-bucket trash, so deleting can be undone.
//!
//! Each deleted item gets its own folder under a hidden prefix. The folder
//! name holds the deletion time and the item's original key, so the trash
//! needs no index file and survives crashes:
//!
//! `.anybrowser-trash/<millis>-<n>~<original key, %-encoded>/<name>[/…]`

use crate::core::s3::Entry;
use chrono::{DateTime, TimeZone, Utc};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

pub const PREFIX: &str = ".anybrowser-trash/";

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.');

pub fn is_trash_key(key: &str) -> bool {
    key.starts_with(PREFIX)
}

fn base_name(key: &str) -> &str {
    key.trim_end_matches('/').rsplit('/').next().unwrap_or(key)
}

/// Where `original` goes in the trash. `seq` keeps items deleted in the same
/// millisecond apart.
pub fn trash_key(original: &str, millis: i64, seq: usize) -> String {
    let enc = utf8_percent_encode(original, SEGMENT);
    let name = base_name(original);
    let slash = if original.ends_with('/') { "/" } else { "" };
    format!("{PREFIX}{millis}-{seq}~{enc}/{name}{slash}")
}

/// The folder in the trash that holds one deleted item (what gets removed
/// when the item is deleted for good).
pub fn item_folder(trash_key: &str) -> Option<String> {
    let rest = trash_key.strip_prefix(PREFIX)?;
    let seg = rest.split('/').next()?;
    Some(format!("{PREFIX}{seg}/"))
}

/// Reads the original key and deletion time back from a trash key or from
/// the item's folder in the trash.
pub fn parse(trash_key: &str) -> Option<(String, Option<DateTime<Utc>>)> {
    let rest = trash_key.strip_prefix(PREFIX)?;
    let seg = rest.split('/').next()?;
    let (stamp, enc) = seg.split_once('~')?;
    let original = percent_decode_str(enc).decode_utf8().ok()?.into_owned();
    if original.is_empty() {
        return None;
    }
    let millis: i64 = stamp.split('-').next()?.parse().ok()?;
    Some((original, Utc.timestamp_millis_opt(millis).single()))
}

/// Turns one folder of the trash listing into the entry the user sees: the
/// deleted item with its own name.
pub fn entry_for(folder: &Entry) -> Option<Entry> {
    let (original, when) = parse(&folder.key)?;
    let name = base_name(&original).to_string();
    let is_dir = original.ends_with('/');
    let key = format!("{}{}{}", folder.key, name, if is_dir { "/" } else { "" });
    Some(Entry { name, key, is_dir, size: 0, modified: when })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for original in ["a.txt", "fotos/2026/IMG 1.jpg", "pasta/sub/", "ç~%/x?.md"] {
            let k = trash_key(original, 1_766_000_000_000, 3);
            assert!(is_trash_key(&k));
            let (o, when) = parse(&k).unwrap();
            assert_eq!(o, original);
            assert!(when.is_some());
            // The item keeps its name inside its trash folder.
            assert!(k.trim_end_matches('/').ends_with(base_name(original)));
            let folder = item_folder(&k).unwrap();
            assert_eq!(parse(&folder).unwrap().0, original);
            let e = entry_for(&Entry { name: String::new(), key: folder.clone(), is_dir: true, size: 0, modified: None }).unwrap();
            assert_eq!(e.key, k);
            assert_eq!(e.is_dir, original.ends_with('/'));
        }
        assert!(parse("other/x").is_none());
        assert!(parse(&format!("{PREFIX}junk/")).is_none());
    }
}
