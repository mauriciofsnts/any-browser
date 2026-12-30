//! Uploads: small files in one request, big ones in parts that a resume can
//! skip.

use super::{Manager, Resume, Transfer, stopped};
use crate::core::s3::S3Ctx;
use anyhow::{Result, anyhow};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use std::path::Path;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

/// Files above this size are sent in parts.
const MULTIPART_THRESHOLD: u64 = 16 * 1024 * 1024;
const MIN_PART_SIZE: u64 = 8 * 1024 * 1024;
const MAX_PARTS: u64 = 10_000;

pub(super) async fn upload(me: &Manager, t: &Transfer) -> Result<()> {
    let meta = tokio::fs::metadata(&t.local).await?;
    let size = meta.len();
    let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
    t.total.store(size, Ordering::Relaxed);
    let client = t.session.client(&t.bucket).await;
    let content_type = guess_content_type(&t.local);
    let mut file = tokio::fs::File::open(&t.local).await?;

    if size < MULTIPART_THRESHOLD {
        t.done.store(0, Ordering::Relaxed);
        t.base.store(0, Ordering::Relaxed);
        let data = read_chunk(&mut file, size as usize).await?;
        if t.stop_requested() {
            return Err(stopped());
        }
        client
            .put_object()
            .bucket(&t.bucket)
            .key(&t.key)
            .content_type(content_type)
            .body(ByteStream::from(data))
            .send()
            .await
            .s3()?;
        t.done.store(size, Ordering::Relaxed);
        return Ok(());
    }

    let part_size = MIN_PART_SIZE.max(size.div_ceil(MAX_PARTS));
    let previous = t.resume.lock().unwrap().clone();

    // Pick up an earlier multipart upload of the same, unchanged file.
    let mut parts: Vec<CompletedPart> = Vec::new();
    let mut upload_id = None;
    if let Some(id) = previous.upload_id.clone() {
        let same_file = previous.source == Some((size, mtime));
        match (same_file, list_parts(&client, t, &id).await) {
            (true, Ok(found)) => {
                // Keep the parts 1, 2, 3… that are complete, up to the first gap.
                for (i, (number, etag, len)) in found.into_iter().enumerate() {
                    if number != i as i32 + 1 || len != part_size {
                        break;
                    }
                    parts.push(CompletedPart::builder().e_tag(etag).part_number(number).build());
                }
                upload_id = Some(id);
            }
            _ => {
                let _ = client
                    .abort_multipart_upload()
                    .bucket(&t.bucket)
                    .key(&t.key)
                    .upload_id(&id)
                    .send()
                    .await;
            }
        }
    }
    let upload_id = match upload_id {
        Some(id) => id,
        None => {
            let created = client
                .create_multipart_upload()
                .bucket(&t.bucket)
                .key(&t.key)
                .content_type(content_type)
                .send()
                .await
                .s3()?;
            let id = created
                .upload_id()
                .ok_or_else(|| anyhow!(tr!("the server did not return an upload_id", "o servidor não devolveu um upload_id")))?
                .to_string();
            *t.resume.lock().unwrap() = Resume {
                upload_id: Some(id.clone()),
                source: Some((size, mtime)),
                etag: None,
            };
            me.save();
            id
        }
    };

    let skip = parts.len() as u64 * part_size;
    t.done.store(skip, Ordering::Relaxed);
    t.base.store(skip, Ordering::Relaxed);
    file.seek(std::io::SeekFrom::Start(skip)).await?;
    let mut number = parts.len() as i32 + 1;
    loop {
        if t.stop_requested() {
            return Err(stopped());
        }
        let chunk = read_chunk(&mut file, part_size as usize).await?;
        if chunk.is_empty() {
            break;
        }
        let len = chunk.len() as u64;
        let resp = client
            .upload_part()
            .bucket(&t.bucket)
            .key(&t.key)
            .upload_id(&upload_id)
            .part_number(number)
            .body(ByteStream::from(chunk))
            .send()
            .await
            .s3()?;
        parts.push(
            CompletedPart::builder()
                .set_e_tag(resp.e_tag().map(str::to_string))
                .part_number(number)
                .build(),
        );
        t.done.fetch_add(len, Ordering::Relaxed);
        number += 1;
    }
    client
        .complete_multipart_upload()
        .bucket(&t.bucket)
        .key(&t.key)
        .upload_id(&upload_id)
        .multipart_upload(CompletedMultipartUpload::builder().set_parts(Some(parts)).build())
        .send()
        .await
        .s3()?;
    *t.resume.lock().unwrap() = Resume::default();
    Ok(())
}

/// The parts the server already has for a multipart upload: (number, etag, size).
async fn list_parts(client: &aws_sdk_s3::Client, t: &Transfer, upload_id: &str) -> Result<Vec<(i32, String, u64)>> {
    let mut out = Vec::new();
    let mut marker: Option<String> = None;
    loop {
        let resp = client
            .list_parts()
            .bucket(&t.bucket)
            .key(&t.key)
            .upload_id(upload_id)
            .set_part_number_marker(marker.take())
            .send()
            .await
            .s3()?;
        for p in resp.parts() {
            out.push((
                p.part_number().unwrap_or(0),
                p.e_tag().unwrap_or_default().to_string(),
                p.size().unwrap_or(0).max(0) as u64,
            ));
        }
        match resp.next_part_number_marker() {
            Some(m) if resp.is_truncated().unwrap_or(false) => marker = Some(m.to_string()),
            _ => break,
        }
    }
    out.sort_by_key(|p| p.0);
    Ok(out)
}

async fn read_chunk(file: &mut tokio::fs::File, len: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    let mut filled = 0;
    while filled < len {
        let n = file.read(&mut buf[filled..]).await?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

fn guess_content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}
