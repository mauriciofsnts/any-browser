//! One-way folder sync between a local folder and a bucket prefix. A plan is
//! computed first (and shown to the user), then run through the transfer queue.

use crate::core::s3::Session;
use crate::core::local_files::{safe_local_path, walk_local};
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncDirection {
    /// Make the bucket match the local folder.
    LocalToRemote,
    /// Make the local folder match the bucket.
    RemoteToLocal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionKind {
    Upload,
    Download,
    DeleteRemote,
    DeleteLocal,
}

#[derive(Clone, Debug)]
pub struct Action {
    pub kind: ActionKind,
    pub rel: String,
    pub key: String,
    pub local: PathBuf,
    pub size: u64,
    pub reason: &'static str,
    pub remote_mtime: Option<SystemTime>,
}

pub async fn plan(
    session: &Session,
    bucket: &str,
    prefix: &str,
    local_root: &Path,
    direction: SyncDirection,
    delete_extra: bool,
) -> Result<Vec<Action>> {
    let remote: HashMap<String, (u64, Option<SystemTime>)> = session
        .list_all(bucket, prefix)
        .await?
        .into_iter()
        .filter(|o| !o.key.ends_with('/') && !crate::core::trash::is_trash_key(&o.key))
        .map(|o| {
            let rel = o.key[prefix.len()..].to_string();
            let mtime = o.modified.map(SystemTime::from);
            (rel, (o.size, mtime))
        })
        .collect();
    let root = local_root.to_path_buf();
    let local: HashMap<String, (PathBuf, u64, SystemTime)> =
        tokio::task::spawn_blocking(move || walk_local(&root))
            .await?
            .into_iter()
            .map(|(path, rel, size, mtime)| (rel, (path, size, mtime)))
            .collect();

    // Allow for clock skew and filesystems with coarse timestamps.
    let slack = Duration::from_secs(2);
    let newer = |a: SystemTime, b: SystemTime| a > b + slack;

    let mut actions = Vec::new();
    match direction {
        SyncDirection::LocalToRemote => {
            for (rel, (path, size, mtime)) in &local {
                let reason = match remote.get(rel) {
                    None => Some(tr!("new", "novo")),
                    Some((rsize, _)) if rsize != size => Some(tr!("different size", "tamanho diferente")),
                    Some((_, Some(rmtime))) if newer(*mtime, *rmtime) => Some(tr!("newer", "mais recente")),
                    _ => None,
                };
                if let Some(reason) = reason {
                    actions.push(Action {
                        kind: ActionKind::Upload,
                        rel: rel.clone(),
                        key: format!("{prefix}{rel}"),
                        local: path.clone(),
                        size: *size,
                        reason,
                        remote_mtime: None,
                    });
                }
            }
            if delete_extra {
                for (rel, (size, _)) in &remote {
                    if !local.contains_key(rel) {
                        actions.push(Action {
                            kind: ActionKind::DeleteRemote,
                            rel: rel.clone(),
                            key: format!("{prefix}{rel}"),
                            local: PathBuf::new(),
                            size: *size,
                            reason: tr!("not on this computer", "não existe no computador"),
                            remote_mtime: None,
                        });
                    }
                }
            }
        }
        SyncDirection::RemoteToLocal => {
            for (rel, (size, rmtime)) in &remote {
                let Some(target) = safe_local_path(local_root, rel) else {
                    continue; // key that would escape the folder
                };
                let reason = match local.get(rel) {
                    None => Some(tr!("new", "novo")),
                    Some((_, lsize, _)) if lsize != size => Some(tr!("different size", "tamanho diferente")),
                    Some((_, _, lmtime)) if rmtime.is_some_and(|r| newer(r, *lmtime)) => {
                        Some(tr!("newer", "mais recente"))
                    }
                    _ => None,
                };
                if let Some(reason) = reason {
                    actions.push(Action {
                        kind: ActionKind::Download,
                        rel: rel.clone(),
                        key: format!("{prefix}{rel}"),
                        local: target,
                        size: *size,
                        reason,
                        remote_mtime: *rmtime,
                    });
                }
            }
            if delete_extra {
                for (rel, (path, size, _)) in &local {
                    if !remote.contains_key(rel) {
                        actions.push(Action {
                            kind: ActionKind::DeleteLocal,
                            rel: rel.clone(),
                            key: String::new(),
                            local: path.clone(),
                            size: *size,
                            reason: tr!("not in the bucket", "não existe no bucket"),
                            remote_mtime: None,
                        });
                    }
                }
            }
        }
    }
    actions.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(actions)
}
