//! The queue: starting, pausing, retrying and saving transfers.

use super::download::{download, part_path};
use super::upload::upload;
use super::{Direction, Group, NewTransfer, Resume, Saved, Status, Transfer};
use crate::core::s3::Session;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

const CONCURRENT_TRANSFERS: usize = 4;
/// Automatic retries after a network error, waiting 2, 4, 8… seconds.
const MAX_RETRIES: u32 = 5;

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

    /// Takes what ended off the list; `only` limits it to one group.
    pub fn clear_finished(&self, only: Option<Group>) {
        self.list.lock().unwrap().retain(|t| {
            let status = t.status();
            !status.finished() || only.is_some_and(|g| g != status.group())
        });
        self.save();
    }

    pub fn pause_all(&self) {
        for t in self.snapshot() {
            if t.status().active() {
                self.stop(&t);
            }
        }
        self.save();
    }

    /// Pauses what is running for an account. Returns how many were stopped.
    pub fn pause_account(&self, account: &str) -> usize {
        let mut n = 0;
        for t in self.snapshot() {
            if t.session.account.id == account && t.status().active() {
                self.stop(&t);
                n += 1;
            }
        }
        self.save();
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
                self.stop(&t);
            }
        }
        self.save();
    }

    pub fn resume_all(self: &Arc<Self>) {
        for t in self.snapshot() {
            if t.status() == Status::Paused {
                self.start(&t);
            }
        }
        self.save();
    }

    /// Starts again everything that failed.
    pub fn retry_failed(self: &Arc<Self>) {
        for t in self.snapshot() {
            if t.status().group() == Group::Failed {
                self.restart(&t);
            }
        }
        self.save();
    }

    /// Cancels what is unfinished; `only` limits it to one group. Returns how many.
    pub fn cancel_all(&self, only: Option<Group>) -> usize {
        let mut n = 0;
        for t in self.snapshot() {
            let status = t.status();
            if !status.finished() && only.is_none_or(|g| g == status.group()) {
                self.abort(&t);
                n += 1;
            }
        }
        self.save();
        n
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
            .filter(|t| !t.status().finished() && !t.cancelled() && !t.open_after)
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
            let new = NewTransfer { set_mtime: s.set_mtime, ..NewTransfer::new(s.direction, s.bucket, s.key, s.local, s.total) };
            self.add(session, new, s.resume, s.paused);
            n += 1;
        }
        self.save();
        n
    }

    pub fn enqueue(self: &Arc<Self>, session: Arc<Session>, new: NewTransfer) {
        self.add(session, new, Resume::default(), false);
        self.save();
    }

    /// Writes the queue once: doing it for each file takes too long with thousands of them.
    pub fn enqueue_all(self: &Arc<Self>, session: &Arc<Session>, new: Vec<NewTransfer>) {
        if new.is_empty() {
            return;
        }
        for n in new {
            self.add(session.clone(), n, Resume::default(), false);
        }
        self.save();
    }

    fn add(self: &Arc<Self>, session: Arc<Session>, new: NewTransfer, resume: Resume, paused: bool) -> Arc<Transfer> {
        let NewTransfer { direction, bucket, key, local, size_hint, set_mtime, open_after } = new;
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
        self.stop(t);
        self.save();
    }

    /// `pause` without writing the queue.
    fn stop(&self, t: &Arc<Transfer>) {
        t.pause.store(true, Ordering::Relaxed);
        let alive = t.alive.lock().unwrap();
        // A transfer still waiting for its turn shows as paused right away.
        if !*alive || t.status() == Status::Queued {
            t.set_status(Status::Paused);
        }
    }

    pub fn resume(self: &Arc<Self>, t: &Arc<Transfer>) {
        self.start(t);
        self.save();
    }

    /// `resume` without writing the queue.
    fn start(self: &Arc<Self>, t: &Arc<Transfer>) {
        let mut alive = t.alive.lock().unwrap();
        t.pause.store(false, Ordering::Relaxed);
        t.attempts.store(0, Ordering::Relaxed);
        t.set_status(Status::Queued);
        if !*alive {
            *alive = true;
            self.spawn(t.clone());
        }
    }

    /// Starts a failed or cancelled transfer again, from the beginning.
    pub fn retry(self: &Arc<Self>, t: &Arc<Transfer>) {
        if !t.status().finished() || t.status() == Status::Done {
            return;
        }
        self.restart(t);
        self.save();
    }

    /// `retry` without writing the queue.
    fn restart(self: &Arc<Self>, t: &Arc<Transfer>) {
        t.cancel.store(false, Ordering::Relaxed);
        *t.finished_at.lock().unwrap() = None;
        self.start(t);
    }

    pub fn cancel(self: &Arc<Self>, t: &Arc<Transfer>) {
        self.abort(t);
        self.save();
    }

    /// `cancel` without writing the queue.
    fn abort(&self, t: &Arc<Transfer>) {
        t.cancel.store(true, Ordering::Relaxed);
        let alive = t.alive.lock().unwrap();
        if matches!(t.status(), Status::Queued | Status::Paused) {
            // Nothing is running, even if a task waits for its turn: clean up here.
            t.set_status(Status::Cancelled);
            drop(alive);
            let t2 = t.clone();
            self.rt.spawn(async move { cleanup(&t2).await });
            (self.on_finish)(t);
        }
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
                    if matches!(outcome, Outcome::Paused | Outcome::Cancelled) && !t.paused() && !t.cancelled() {
                        // Resumed while stopping: go again.
                        true
                    } else if t.status() == Status::Cancelled {
                        // Cancelled while waiting for its turn: `abort` did the rest.
                        *alive = false;
                        return;
                    } else {
                        *alive = false;
                        match outcome {
                            Outcome::Done => t.set_status(Status::Done),
                            // Cancelled just as it was pausing.
                            Outcome::Paused if t.cancelled() => t.set_status(Status::Cancelled),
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
