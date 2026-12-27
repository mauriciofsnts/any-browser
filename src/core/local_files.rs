//! Folders on this computer: walking them and mapping keys onto them.

use std::path::{Path, PathBuf};

/// Every file under a local folder, with its path relative to that folder
/// (using `/` as separator).
pub fn walk_local(root: &Path) -> Vec<(PathBuf, String, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                if let Ok(rel) = path.strip_prefix(root) {
                    let rel = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                    out.push((path, rel, meta.len(), mtime));
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Joins a key's relative part onto a local folder safely: refuses `..`,
/// absolute parts and drive letters so a hostile key cannot escape the folder.
pub fn safe_local_path(root: &Path, rel_key: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    let mut any = false;
    for seg in rel_key.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains('\\') || seg.contains(':') {
            return None;
        }
        p.push(seg);
        any = true;
    }
    any.then_some(p)
}
