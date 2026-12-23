//! The background writer for the on-disk telemetry queue.
//!
//! Recording an event must not touch the filesystem on the UI thread: the
//! queue's durable JSON file is written by one named worker thread, which
//! drains every job that arrived together into a single batch and prunes once
//! at the end instead of once per event. The durable format is unchanged — one
//! `QueueEntry` JSON file per item, written atomically — and `flush`/`shutdown`
//! wait until every earlier item is on disk so `main` can drain and exit
//! without losing its last events.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SendError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::queue::{CrashQueue, QueueEntry};
use crate::report::QueuedItem;

/// Counters for the queue writer. Every field is monotonic for the life of the
/// writer, which makes coalescing and flush tests deterministic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueWriterStats {
    /// Items accepted from callers (not yet necessarily written).
    pub queued: u64,
    /// Items whose JSON file was written successfully.
    pub written: u64,
    /// Writer batches that contained at least one item.
    pub batches: u64,
    /// Batches whose write returned an error.
    pub failed_batches: u64,
    /// Flush barriers answered.
    pub flushes: u64,
}

#[derive(Debug, Default)]
struct WriterCounters {
    queued: AtomicU64,
    written: AtomicU64,
    batches: AtomicU64,
    failed_batches: AtomicU64,
    flushes: AtomicU64,
}

enum QueueJob {
    Entry {
        entry: QueueEntry,
        ack: Option<Sender<()>>,
    },
    Flush(Sender<()>),
    Shutdown(Sender<()>),
}

#[derive(Debug)]
pub(crate) struct QueueWriter {
    jobs: Option<Sender<QueueJob>>,
    handle: Option<JoinHandle<()>>,
    counters: Arc<WriterCounters>,
}

impl QueueWriter {
    pub(crate) fn spawn(queue: Arc<CrashQueue>) -> Self {
        Self::spawn_inner(queue, None)
    }

    #[cfg(test)]
    pub(crate) fn spawn_gated(
        queue: Arc<CrashQueue>,
        gate: Arc<(Mutex<bool>, Condvar)>,
    ) -> Self {
        Self::spawn_inner(queue, Some(gate))
    }

    fn spawn_inner(
        queue: Arc<CrashQueue>,
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    ) -> Self {
        let (jobs, incoming) = mpsc::channel::<QueueJob>();
        let counters = Arc::new(WriterCounters::default());
        let thread_counters = Arc::clone(&counters);
        let handle = std::thread::Builder::new()
            .name("goble-telemetry-queue".to_owned())
            .spawn(move || {
                loop {
                    if let Some(gate) = &gate {
                        let (lock, wake) = &**gate;
                        let mut ready = lock
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        while !*ready {
                            ready = wake
                                .wait(ready)
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                        }
                    }
                    let first = match incoming.recv() {
                        Ok(job) => job,
                        Err(_) => break,
                    };
                    let mut entries = Vec::new();
                    let mut acks = Vec::new();
                    let mut flush_acks = Vec::new();
                    let mut shutdown_ack = None;
                    let mut disconnected = false;
                    let mut next = Some(first);
                    while let Some(job) = next.take().or_else(|| match incoming.try_recv() {
                        Ok(job) => Some(job),
                        Err(TryRecvError::Empty) => None,
                        Err(TryRecvError::Disconnected) => {
                            disconnected = true;
                            None
                        }
                    }) {
                        match job {
                            QueueJob::Entry { entry, ack } => {
                                entries.push(entry);
                                if let Some(ack) = ack {
                                    acks.push(ack);
                                }
                            }
                            QueueJob::Flush(ack) => {
                                flush_acks.push(ack);
                                break;
                            }
                            QueueJob::Shutdown(ack) => {
                                shutdown_ack = Some(ack);
                                break;
                            }
                        }
                    }

                    if !entries.is_empty() {
                        match queue.enqueue_entries(entries) {
                            Ok(count) => {
                                thread_counters
                                    .written
                                    .fetch_add(count as u64, Ordering::Relaxed);
                                thread_counters.batches.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(err) => {
                                thread_counters
                                    .failed_batches
                                    .fetch_add(1, Ordering::Relaxed);
                                log::warn!("telemetry: could not queue events: {err}");
                            }
                        }
                    }
                    for ack in acks {
                        let _ = ack.send(());
                    }
                    for ack in flush_acks {
                        thread_counters.flushes.fetch_add(1, Ordering::Relaxed);
                        let _ = ack.send(());
                    }
                    if let Some(ack) = shutdown_ack {
                        let _ = ack.send(());
                        break;
                    }
                    if disconnected {
                        break;
                    }
                }
            });

        let handle = match handle {
            Ok(handle) => Some(handle),
            Err(err) => {
                log::warn!("telemetry: could not start the queue writer thread: {err}");
                None
            }
        };
        Self {
            jobs: handle.as_ref().map(|_| jobs),
            handle,
            counters,
        }
    }

    pub(crate) fn stats(&self) -> QueueWriterStats {
        QueueWriterStats {
            queued: self.counters.queued.load(Ordering::Relaxed),
            written: self.counters.written.load(Ordering::Relaxed),
            batches: self.counters.batches.load(Ordering::Relaxed),
            failed_batches: self.counters.failed_batches.load(Ordering::Relaxed),
            flushes: self.counters.flushes.load(Ordering::Relaxed),
        }
    }

    /// Queue one item without blocking. `Err(item)` means the worker is gone
    /// and the caller should fall back to writing on its own thread.
    pub(crate) fn enqueue(&self, item: QueuedItem) -> Result<(), QueuedItem> {
        let entry = QueueEntry::new(item);
        self.send_entry(entry, None).map_err(|entry| entry.item)
    }

    /// Queue one item and wait for it to reach the writer's batch, used for a
    /// crash report so it is durable before the process can exit.
    pub(crate) fn enqueue_durable(&self, item: QueuedItem) -> Result<(), QueuedItem> {
        let backup = item.clone();
        let entry = QueueEntry::new(item);
        let (ack, receiver) = mpsc::channel();
        if let Err(entry) = self.send_entry(entry, Some(ack)) {
            return Err(entry.item);
        }
        match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {
                // The item is in the writer's hands; do not write it twice.
                Ok(())
            }
            Err(RecvTimeoutError::Disconnected) => Err(backup),
        }
    }

    fn send_entry(
        &self,
        entry: QueueEntry,
        ack: Option<Sender<()>>,
    ) -> Result<(), QueueEntry> {
        let Some(jobs) = &self.jobs else {
            return Err(entry);
        };
        let job = QueueJob::Entry { entry, ack };
        match jobs.send(job) {
            Ok(()) => {
                self.counters.queued.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(SendError(QueueJob::Entry { entry, .. })) => Err(entry),
            Err(SendError(_)) => unreachable!("only entry jobs are sent here"),
        }
    }

    /// Wait until every item accepted before this call is on disk.
    pub(crate) fn flush(&self, timeout: Duration) -> bool {
        let Some(jobs) = &self.jobs else {
            return false;
        };
        let (ack, receiver) = mpsc::channel();
        if jobs.send(QueueJob::Flush(ack)).is_err() {
            return false;
        }
        receiver.recv_timeout(timeout).is_ok()
    }

    /// Write everything already queued, then stop and join the writer within
    /// `timeout`. A writer stuck past the budget is detached so quitting is
    /// never blocked longer than asked.
    pub(crate) fn shutdown(mut self, timeout: Duration) -> bool {
        let Some(jobs) = self.jobs.take() else {
            return false;
        };
        let (ack, receiver) = mpsc::channel();
        if jobs.send(QueueJob::Shutdown(ack)).is_err() {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
            return false;
        }
        match receiver.recv_timeout(timeout) {
            Ok(()) => {
                if let Some(handle) = self.handle.take() {
                    let _ = handle.join();
                }
                true
            }
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
                // Dropping the handle detaches the thread; it still sees the
                // queued shutdown and finishes the batch on its own.
                self.handle.take();
                false
            }
        }
    }
}

impl Drop for QueueWriter {
    fn drop(&mut self) {
        let Some(jobs) = self.jobs.take() else {
            return;
        };
        let (ack, receiver) = mpsc::channel();
        if jobs.send(QueueJob::Shutdown(ack)).is_ok()
            && receiver.recv_timeout(Duration::from_secs(1)).is_ok()
        {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        } else {
            self.handle.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Channel, Role};
    use crate::report::{ClientContext, CrashReport, CrashKind, EventEnvelope, TelemetryEvent};
    use std::sync::Arc;

    fn context() -> ClientContext {
        ClientContext {
            app_version: "0.1.0".into(),
            channel: Channel::Dev,
            os: "macos".into(),
            os_version: None,
            arch: "aarch64".into(),
            install_id: "install".into(),
            link_id: None,
            role: Role::Desktop,
            session_id: "session".into(),
        }
    }

    fn event(index: u64) -> QueuedItem {
        QueuedItem::event(EventEnvelope::new(
            context(),
            TelemetryEvent::FeatureUsed {
                feature: crate::Feature::TurnCompleted,
                outcome: crate::Outcome::Success,
                duration_ms: Some(index),
            },
        ))
    }

    fn gate() -> Arc<(Mutex<bool>, Condvar)> {
        Arc::new((Mutex::new(false), Condvar::new()))
    }

    fn release(gate: &Arc<(Mutex<bool>, Condvar)>) {
        let (lock, wake) = &**gate;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }

    #[test]
    fn a_burst_is_coalesced_into_one_batch_and_keeps_one_file_per_item() {
        let dir = tempfile::tempdir().unwrap();
        let queue = Arc::new(CrashQueue::new(
            dir.path(),
            100,
            Duration::from_secs(60 * 60),
        ));
        let gate = gate();
        let writer = QueueWriter::spawn_gated(Arc::clone(&queue), Arc::clone(&gate));

        // While the writer is paused, every record returns without touching
        // the queue directory and the counters show nothing written yet.
        for index in 0..25 {
            assert!(writer.enqueue(event(index)).is_ok());
        }
        assert_eq!(writer.stats().queued, 25);
        assert_eq!(writer.stats().written, 0);
        assert!(queue.is_empty(), "the calling thread wrote nothing");

        // Release the writer; one drain batch writes all 25 files and prunes
        // once.
        release(&gate);
        assert!(writer.flush(Duration::from_secs(5)));
        let stats = writer.stats();
        assert_eq!(stats.written, 25);
        assert_eq!(stats.batches, 1, "a paused burst is one coalesced batch");
        assert_eq!(stats.failed_batches, 0);

        let entries = queue.entries();
        assert_eq!(entries.len(), 25);
        assert!(entries
            .iter()
            .all(|(_, entry)| entry.attempts == 0 && !entry.item.is_crash()));
        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .collect();
        assert_eq!(files.len(), 25, "the durable format stays one JSON file per item");

        assert!(writer.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn durable_enqueue_is_on_disk_before_it_returns() {
        let dir = tempfile::tempdir().unwrap();
        let queue = Arc::new(CrashQueue::new(
            dir.path(),
            10,
            Duration::from_secs(60 * 60),
        ));
        let writer = QueueWriter::spawn(Arc::clone(&queue));
        let report = CrashReport::new(&context(), CrashKind::Panic, "boom");
        assert!(writer.enqueue_durable(QueuedItem::crash(report)).is_ok());
        assert_eq!(queue.len(), 1, "a durable crash is already on disk");
        assert_eq!(writer.stats().written, 1);
        writer.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn dropping_the_writer_flushes_queued_items() {
        let dir = tempfile::tempdir().unwrap();
        let queue = Arc::new(CrashQueue::new(
            dir.path(),
            10,
            Duration::from_secs(60 * 60),
        ));
        let writer = QueueWriter::spawn(Arc::clone(&queue));
        assert!(writer.enqueue(event(1)).is_ok());
        assert!(writer.enqueue(event(2)).is_ok());
        drop(writer);
        assert_eq!(queue.len(), 2);
    }
}
