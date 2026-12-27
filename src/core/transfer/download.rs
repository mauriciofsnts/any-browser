//! Downloads: written to a partial file, which a resume continues from.

use super::{Manager, Resume, Transfer, stopped};
use crate::core::s3::S3Ctx;
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tokio::io::AsyncWriteExt;

pub(super) fn part_path(local: &Path) -> PathBuf {
    local.with_extension(match local.extension() {
        Some(e) => format!("{}.part", e.to_string_lossy()),
        None => "part".into(),
    })
}

pub(super) async fn download(me: &Manager, t: &Transfer) -> Result<()> {
    let client = t.session.client(&t.bucket).await;
    if let Some(dir) = t.local.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    // Write to a temporary name so a failed download never leaves half a file
    // under the real name; the partial file is where a resume starts from.
    let tmp = part_path(&t.local);
    let etag = t.resume.lock().unwrap().etag.clone();
    let mut have = match (&etag, tokio::fs::metadata(&tmp).await) {
        (Some(_), Ok(m)) => m.len(),
        _ => 0,
    };

    let mut resp = loop {
        let mut req = client.get_object().bucket(&t.bucket).key(&t.key);
        if have > 0 {
            req = req.range(format!("bytes={have}-")).set_if_match(etag.clone());
        }
        match req.send().await.s3() {
            Ok(r) => break r,
            Err(e) if have > 0 => {
                let msg = format!("{e:#}");
                if ["PreconditionFailed", "InvalidRange", "412", "416"].iter().any(|c| msg.contains(c)) {
                    // The object changed (or the file is complete): start over.
                    have = 0;
                    continue;
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    };
    // A server that ignores Range sends the whole object.
    if have > 0 && resp.content_range().is_none() {
        have = 0;
    }
    let len = resp.content_length().unwrap_or(0).max(0) as u64;
    t.total.store(have + len, Ordering::Relaxed);
    t.done.store(have, Ordering::Relaxed);
    t.base.store(have, Ordering::Relaxed);
    if have == 0 {
        t.resume.lock().unwrap().etag = resp.e_tag().map(str::to_string);
        me.save();
    }

    let mut file = if have > 0 {
        tokio::fs::OpenOptions::new().append(true).open(&tmp).await?
    } else {
        tokio::fs::File::create(&tmp).await?
    };
    while let Some(chunk) = resp.body.next().await {
        if t.stop_requested() {
            file.flush().await?;
            return Err(stopped());
        }
        let chunk = chunk.map_err(|e| anyhow!("{e}"))?;
        file.write_all(&chunk).await?;
        t.done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, &t.local).await?;
    *t.resume.lock().unwrap() = Resume::default();
    if let Some(mtime) = t.set_mtime {
        if let Ok(f) = std::fs::File::options().write(true).open(&t.local) {
            let _ = f.set_modified(mtime);
        }
    }
    Ok(())
}
