//! Upload and download queue. Each transfer runs as a tokio task; a semaphore
//! limits how many run at once. Progress lives in atomics so the UI can read
//! it every frame without locking for long.
//!
//! Transfers can be paused and resumed, retry by themselves after network
//! errors, and survive restarts: the queue is saved to disk, uploads continue
//! from the last part the server confirmed and downloads from the bytes
//! already on disk.

use crate::s3::{S3Ctx, Session};
use anyhow::{Result, anyhow};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Semaphore;

/// Files above this size are sent in parts.
const MULTIPART_THRESHOLD: u64 = 16 * 1024 * 1024;
const MIN_PART_SIZE: u64 = 8 * 1024 * 1024;
const MAX_PARTS: u64 = 10_000;
const CONCURRENT_TRANSFERS: usize = 4;
/// Automatic retries after a network error, waiting 2, 4, 8… seconds.
const MAX_RETRIES: u32 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Queued,
    Running,
    /// Waiting before trying again after an error (attempt number).
    Retrying(u32),
    Paused,
    Done,
    Failed(String),
    Cancelled,
}

impl Status {
    pub fn finished(&self) -> bool {
        matches!(self, Status::Done | Status::Failed(_) | Status::Cancelled)
    }

    /// Moving bytes or about to.
    pub fn active(&self) -> bool {
        matches!(self, Status::Queued | Status::Running | Status::Retrying(_))
    }
}

/// What is needed to pick a transfer up where it stopped.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Resume {
    /// Multipart upload in progress.
    pub upload_id: Option<String>,
    /// Size and modification time of the file being uploaded, to notice if it
    /// changed in between.
    pub source: Option<(u64, SystemTime)>,
    /// ETag of the object being downloaded, so the rest of it comes from the
    /// same version.
    pub etag: Option<String>,
}

/// A transfer as saved in `transfers.json`.
#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub account: String,
    pub direction: Direction,
    pub bucket: String,
    pub key: String,
    pub local: PathBuf,
    pub total: u64,
    pub paused: bool,
    #[serde(default)]
    pub set_mtime: Option<SystemTime>,
    #[serde(default)]
    pub resume: Resume,
}

pub struct Transfer {
    pub direction: Direction,
    pub bucket: String,
    pub key: String,
    pub local: PathBuf,
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub status: Mutex<Status>,
    pub cancel: AtomicBool,
    pause: AtomicBool,
    pub started: Mutex<Option<Instant>>,
    pub finished_at: Mutex<Option<Instant>>,
    /// Bytes already transferred when this run started (resumed transfers),
    /// so the speed shown is for this run only.
    base: AtomicU64,
    /// Set the downloaded file's modification time to this (used by sync).
    pub set_mtime: Option<SystemTime>,
    /// Open the downloaded file with the system's default app when done.
    pub open_after: bool,
    session: Arc<Session>,
    resume: Mutex<Resume>,
    /// A task is running (or waiting for its turn) for this transfer.
    alive: Mutex<bool>,
    attempts: AtomicU32,
}

impl Transfer {
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn set_status(&self, s: Status) {
        if s.finished() {
            *self.finished_at.lock().unwrap() = Some(Instant::now());
        }
        *self.status.lock().unwrap() = s;
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return if self.status() == Status::Done { 1.0 } else { 0.0 };
        }
        (self.done.load(Ordering::Relaxed) as f64 / total as f64).min(1.0) as f32
    }

    /// Bytes per second since this run started.
    pub fn speed(&self) -> f64 {
        let Some(start) = *self.started.lock().unwrap() else {
            return 0.0;
        };
        let end = self.finished_at.lock().unwrap().unwrap_or_else(Instant::now);
        let secs = end.duration_since(start).as_secs_f64();
        let moved = self
            .done
            .load(Ordering::Relaxed)
            .saturating_sub(self.base.load(Ordering::Relaxed));
        if secs < 0.05 { 0.0 } else { moved as f64 / secs }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Bytes that were already done when this run started.
    #[cfg(test)]
    pub fn resumed_from(&self) -> u64 {
        self.base.load(Ordering::Relaxed)
    }

    pub fn paused(&self) -> bool {
        self.pause.load(Ordering::Relaxed)
    }

    /// An upload of an account in read-only mode.
    pub fn blocked(&self) -> bool {
        self.direction == Direction::Upload && self.session.read_only()
    }

    /// The work should stop at the next chunk.
    fn stop_requested(&self) -> bool {
        self.cancelled() || self.paused()
    }

    fn saved(&self) -> Saved {
        Saved {
            account: self.session.account.id.clone(),
            direction: self.direction,
            bucket: self.bucket.clone(),
            key: self.key.clone(),
            local: self.local.clone(),
            total: self.total.load(Ordering::Relaxed),
            paused: self.status() == Status::Paused,
            set_mtime: self.set_mtime,
            resume: self.resume.lock().unwrap().clone(),
        }
    }
}

/// Called after every transfer finishes (done, failed or cancelled).
pub type OnFinish = Arc<dyn Fn(&Transfer) + Send + Sync>;

pub struct Manager {
    pub list: Mutex<Vec<Arc<Transfer>>>,
    limit: Arc<Semaphore>,
    rt: tokio::runtime::Handle,
    on_finish: OnFinish,
    /// Where the queue is saved; `None` keeps it in memory only.
    store: Option<PathBuf>,
}

enum Outcome {
    Done,
    Paused,
    Cancelled,
    Failed(String),
}

impl Manager {
    pub fn new(rt: tokio::runtime::Handle, on_finish: OnFinish, store: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Manager {
            list: Mutex::new(Vec::new()),
            limit: Arc::new(Semaphore::new(CONCURRENT_TRANSFERS)),
            rt,
            on_finish,
            store,
        })
    }

    pub fn snapshot(&self) -> Vec<Arc<Transfer>> {
        self.list.lock().unwrap().clone()
    }

    pub fn clear_finished(&self) {
        self.list.lock().unwrap().retain(|t| !t.status().finished());
        self.save();
    }

    pub fn pause_all(&self) {
        for t in self.snapshot() {
            if t.status().active() {
                self.pause(&t);
            }
        }
    }

    /// Pauses what is running for an account. Returns how many were stopped.
    pub fn pause_account(&self, account: &str) -> usize {
        let mut n = 0;
        for t in self.snapshot() {
            if t.session.account.id == account && t.status().active() {
                self.pause(&t);
                n += 1;
            }
        }
        n
    }

    /// Cancels and drops every transfer of an account that is going away.
    pub fn remove_account(self: &Arc<Self>, account: &str) {
        for t in self.snapshot() {
            if t.session.account.id == account {
                if !t.status().finished() {
                    self.cancel(&t);
                }
                self.list.lock().unwrap().retain(|x| !Arc::ptr_eq(x, &t));
            }
        }
        self.save();
    }

    /// Applies an account's read-only switch to its transfers. Uploads in
    /// progress are paused, not lost.
    pub fn set_read_only(&self, account: &str, on: bool) {
        for t in self.snapshot() {
            if t.session.account.id != account {
                continue;
            }
            t.session.set_read_only(on);
            if on && t.direction == Direction::Upload && t.status().active() {
                self.pause(&t);
            }
        }
    }

    pub fn resume_all(self: &Arc<Self>) {
        for t in self.snapshot() {
            if t.status() == Status::Paused {
                self.resume(&t);
            }
        }
    }

    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.list
            .lock()
            .unwrap()
            .iter()
            .filter(|t| !t.status().finished())
            .count()
    }

    /// Writes the unfinished transfers to disk.
    pub fn save(&self) {
        let Some(path) = &self.store else { return };
        let saved: Vec<Saved> = self
            .list
            .lock()
            .unwrap()
            .iter()
            .filter(|t| !t.status().finished() && !t.open_after)
            .map(|t| t.saved())
            .collect();
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&saved).unwrap_or_default())?;
            std::fs::rename(&tmp, path)
        };
        let _ = write();
    }

    /// Loads the queue saved by an earlier run. Transfers that were running
    /// start again; paused ones wait. `session_for` gives the session of an
    /// account id (transfers of accounts that no longer exist are dropped).
    pub fn restore(self: &Arc<Self>, session_for: impl Fn(&str) -> Option<Arc<Session>>) -> usize {
        let Some(path) = &self.store else { return 0 };
        let Ok(text) = std::fs::read_to_string(path) else { return 0 };
        let saved: Vec<Saved> = serde_json::from_str(&text).unwrap_or_default();
        let mut n = 0;
        for s in saved {
            let Some(session) = session_for(&s.account) else { continue };
            self.add(session, s.direction, s.bucket, s.key, s.local, s.total, s.set_mtime, false, s.resume, s.paused);
            n += 1;
        }
        self.save();
        n
    }

    pub fn enqueue(
        self: &Arc<Self>,
        session: Arc<Session>,
        direction: Direction,
        bucket: String,
        key: String,
        local: PathBuf,
        size_hint: u64,
        set_mtime: Option<SystemTime>,
        open_after: bool,
    ) {
        self.add(session, direction, bucket, key, local, size_hint, set_mtime, open_after, Resume::default(), false);
        self.save();
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        self: &Arc<Self>,
        session: Arc<Session>,
        direction: Direction,
        bucket: String,
        key: String,
        local: PathBuf,
        size_hint: u64,
        set_mtime: Option<SystemTime>,
        open_after: bool,
        resume: Resume,
        paused: bool,
    ) -> Arc<Transfer> {
        let t = Arc::new(Transfer {
            direction,
            bucket,
            key,
            local,
            total: AtomicU64::new(size_hint),
            done: AtomicU64::new(0),
            status: Mutex::new(if paused { Status::Paused } else { Status::Queued }),
            cancel: AtomicBool::new(false),
            pause: AtomicBool::new(paused),
            started: Mutex::new(None),
            finished_at: Mutex::new(None),
            base: AtomicU64::new(0),
            set_mtime,
            open_after,
            session,
            resume: Mutex::new(resume),
            alive: Mutex::new(!paused),
            attempts: AtomicU32::new(0),
        });
        self.list.lock().unwrap().push(t.clone());
        if !paused {
            self.spawn(t.clone());
        }
        t
    }

    /// Stops a transfer, keeping what was already sent or received.
    pub fn pause(&self, t: &Arc<Transfer>) {
        t.pause.store(true, Ordering::Relaxed);
        let alive = t.alive.lock().unwrap();
        // A transfer still waiting for its turn shows as paused right away.
        if !*alive || t.status() == Status::Queued {
            t.set_status(Status::Paused);
        }
        drop(alive);
        self.save();
    }

    pub fn resume(self: &Arc<Self>, t: &Arc<Transfer>) {
        let mut alive = t.alive.lock().unwrap();
        t.pause.store(false, Ordering::Relaxed);
        t.attempts.store(0, Ordering::Relaxed);
        t.set_status(Status::Queued);
        if !*alive {
            *alive = true;
            self.spawn(t.clone());
        }
        drop(alive);
        self.save();
    }

    /// Starts a failed or cancelled transfer again, from the beginning.
    pub fn retry(self: &Arc<Self>, t: &Arc<Transfer>) {
        if !t.status().finished() || t.status() == Status::Done {
            return;
        }
        t.cancel.store(false, Ordering::Relaxed);
        *t.finished_at.lock().unwrap() = None;
        self.resume(t);
    }

    pub fn cancel(self: &Arc<Self>, t: &Arc<Transfer>) {
        t.cancel.store(true, Ordering::Relaxed);
        let alive = t.alive.lock().unwrap();
        if !*alive && !t.status().finished() {
            // Paused: nothing is running, so clean up here.
            t.set_status(Status::Cancelled);
            drop(alive);
            let t2 = t.clone();
            self.rt.spawn(async move { cleanup(&t2).await });
            (self.on_finish)(t);
        }
        self.save();
    }

    /// Takes a finished or paused transfer off the list.
    pub fn remove(self: &Arc<Self>, t: &Arc<Transfer>) {
        if t.status() == Status::Paused {
            self.cancel(t);
        }
        self.list.lock().unwrap().retain(|x| !Arc::ptr_eq(x, t));
        self.save();
    }

    fn spawn(self: &Arc<Self>, t: Arc<Transfer>) {
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                let outcome = {
                    let Ok(_permit) = me.limit.clone().acquire_owned().await else {
                        return;
                    };
                    me.work(&t).await
                };
                let again = {
                    let mut alive = t.alive.lock().unwrap();
                    if matches!(outcome, Outcome::Paused) && !t.paused() && !t.cancelled() {
                        // Resumed while stopping: go again.
                        true
                    } else {
                        *alive = false;
                        match outcome {
                            Outcome::Done => t.set_status(Status::Done),
                            Outcome::Paused => t.set_status(Status::Paused),
                            Outcome::Cancelled => t.set_status(Status::Cancelled),
                            Outcome::Failed(e) => t.set_status(Status::Failed(e)),
                        }
                        false
                    }
                };
                if again {
                    continue;
                }
                let status = t.status();
                if matches!(status, Status::Cancelled | Status::Failed(_)) {
                    cleanup(&t).await;
                }
                me.save();
                if status.finished() {
                    (me.on_finish)(&t);
                }
                return;
            }
        });
    }

    /// Runs the transfer until it ends, retrying after network errors.
    async fn work(&self, t: &Arc<Transfer>) -> Outcome {
        loop {
            if t.cancelled() {
                return Outcome::Cancelled;
            }
            if t.blocked() {
                // Wait, keeping the parts already sent, until writing is allowed.
                t.pause.store(true, Ordering::Relaxed);
            }
            if t.paused() {
                return Outcome::Paused;
            }
            t.set_status(Status::Running);
            *t.started.lock().unwrap() = Some(Instant::now());
            let result = match t.direction {
                Direction::Upload => upload(self, t).await,
                Direction::Download => download(self, t).await,
            };
            let e = match result {
                Ok(()) => return Outcome::Done,
                Err(_) if t.cancelled() => return Outcome::Cancelled,
                Err(_) if t.paused() => return Outcome::Paused,
                Err(e) => e,
            };
            let attempt = t.attempts.fetch_add(1, Ordering::Relaxed) + 1;
            if attempt > MAX_RETRIES || !transient(&e) {
                return Outcome::Failed(format!("{e:#}"));
            }
            t.set_status(Status::Retrying(attempt));
            let until = Instant::now() + Duration::from_secs(1 << attempt);
            while Instant::now() < until && !t.stop_requested() {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// Errors worth trying again: network trouble and server hiccups, not
/// missing files or refused permissions.
fn transient(e: &anyhow::Error) -> bool {
    let msg = format!("{e:#}").to_lowercase();
    const PERMANENT: [&str; 14] = [
        "accessdenied",
        "access denied",
        "nosuchkey",
        "nosuchbucket",
        "invalidaccesskeyid",
        "signaturedoesnotmatch",
        "forbidden",
        "notimplemented",
        "invalidrequest",
        "invalidargument",
        "entitytoolarge",
        "os error 2)",
        "os error 3)",
        "os error 5)",
    ];
    !PERMANENT.iter().any(|p| msg.contains(p)) && !msg.contains("no such file") && !msg.contains("permission denied")
}

/// Throws away a stopped transfer's leftovers: the unfinished multipart upload
/// or the partial download.
async fn cleanup(t: &Transfer) {
    let resume = std::mem::take(&mut *t.resume.lock().unwrap());
    match t.direction {
        Direction::Upload => {
            if let Some(id) = resume.upload_id {
                let client = t.session.client(&t.bucket).await;
                let _ = client
                    .abort_multipart_upload()
                    .bucket(&t.bucket)
                    .key(&t.key)
                    .upload_id(id)
                    .send()
                    .await;
            }
        }
        Direction::Download => {
            let _ = tokio::fs::remove_file(part_path(&t.local)).await;
        }
    }
}

fn part_path(local: &Path) -> PathBuf {
    local.with_extension(match local.extension() {
        Some(e) => format!("{}.part", e.to_string_lossy()),
        None => "part".into(),
    })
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

fn stopped() -> anyhow::Error {
    anyhow!("interrompido")
}

async fn upload(me: &Manager, t: &Transfer) -> Result<()> {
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
                .ok_or_else(|| anyhow!("o servidor não devolveu um upload_id"))?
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

async fn download(me: &Manager, t: &Transfer) -> Result<()> {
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
