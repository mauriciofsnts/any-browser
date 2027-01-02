//! Upload and download queue. Each transfer runs as a tokio task; a semaphore
//! limits how many run at once. Progress lives in atomics so the UI can read
//! it every frame without locking for long.
//!
//! Transfers can be paused and resumed, retry by themselves after network
//! errors, and survive restarts: the queue is saved to disk, uploads continue
//! from the last part the server confirmed and downloads from the bytes
//! already on disk.

mod download;
mod manager;
mod upload;

pub use manager::Manager;

use crate::core::s3::Session;
use anyhow::anyhow;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Direction {
    Upload,
    Download,
}

/// What the user can do with a transfer, and how the queue is filtered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Active,
    Paused,
    Failed,
    /// Done or cancelled.
    Finished,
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

    pub fn group(&self) -> Group {
        match self {
            Status::Queued | Status::Running | Status::Retrying(_) => Group::Active,
            Status::Paused => Group::Paused,
            Status::Failed(_) => Group::Failed,
            Status::Done | Status::Cancelled => Group::Finished,
        }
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

/// What to transfer, as given to `Manager::enqueue`.
pub struct NewTransfer {
    pub direction: Direction,
    pub bucket: String,
    pub key: String,
    pub local: PathBuf,
    /// Shown until the real size is known; 0 if unknown.
    pub size_hint: u64,
    /// See `Transfer::set_mtime`.
    pub set_mtime: Option<SystemTime>,
    /// See `Transfer::open_after`.
    pub open_after: bool,
}

impl NewTransfer {
    pub fn new(direction: Direction, bucket: String, key: String, local: PathBuf, size_hint: u64) -> Self {
        NewTransfer { direction, bucket, key, local, size_hint, set_mtime: None, open_after: false }
    }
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
        if secs < 0.05 { 0.0 } else { self.moved() as f64 / secs }
    }

    /// Bytes sent or received in this run.
    pub fn moved(&self) -> u64 {
        self.done.load(Ordering::Relaxed).saturating_sub(self.base.load(Ordering::Relaxed))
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

fn stopped() -> anyhow::Error {
    anyhow!(tr!("interrupted", "interrompido"))
}
