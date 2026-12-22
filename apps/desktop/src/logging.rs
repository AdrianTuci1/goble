//! The app's log sinks: stderr (through `env_logger`) and a file under
//! `~/.goble/logs`.
//!
//! A GUI run started from Finder has no terminal, so a `log::error!` that only
//! reaches stderr is lost. The file sink keeps the same records on disk, which
//! is what makes an "LLM request failed" diagnosable after the fact. The file
//! is size-capped: one previous run is kept as `goble.log.1`.
//!
//! The file sink is asynchronous: `log()` hands an owned record to a named
//! writer thread and returns, so formatting, redaction, file writes and
//! rotation never run on the UI thread. Records that arrive together are
//! formatted into one coalesced write batch; `flush()` (and `Drop`) drain
//! every earlier record before returning, so the normal exit path and tests
//! still see the complete file.
//!
//! Records are scrubbed with the telemetry redactor before they are written.
//! Redaction is a safety net, not a licence: callers still must not log
//! credentials (see `.agents/07-observability/logs.md`).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SendError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use goble_telemetry::Redactor;
use log::{Level, LevelFilter, Log, Metadata, Record};

/// The current run's log file, inside the logs directory.
pub const LOG_FILE: &str = "goble.log";
/// The previous run's file, kept across a rotation.
pub const ROTATED_LOG_FILE: &str = "goble.log.1";
/// How large `goble.log` may grow before it is rotated.
pub const DEFAULT_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Longest provider error body written to a single log line.
const MAX_MESSAGE_CHARS: usize = 8_000;

/// A JSON error body larger than any diagnostic needs is cut, not dropped.
fn truncate(message: &str) -> String {
    if message.chars().count() <= MAX_MESSAGE_CHARS {
        return message.to_string();
    }
    let mut cut: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    cut.push_str("…[truncated]");
    cut
}

struct FileState {
    file: File,
    len: u64,
}

/// Counters for the asynchronous file sink, deterministic for tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogSinkStats {
    /// Records accepted from callers (not yet necessarily written).
    pub queued: u64,
    /// Records whose line reached the file.
    pub written: u64,
    /// Writer batches that contained at least one record.
    pub batches: u64,
    /// Write attempts that failed (the sink never propagates them).
    pub failures: u64,
}

#[derive(Default)]
struct LogCounters {
    queued: AtomicU64,
    written: AtomicU64,
    batches: AtomicU64,
    failures: AtomicU64,
}

/// One owned log record, with everything the writer thread needs; `Record`
/// borrows its strings and cannot outlive the `log()` call.
struct LogRecord {
    level: Level,
    target: String,
    file: Option<String>,
    line: Option<u32>,
    message: String,
}

enum LogJob {
    Record(LogRecord),
    Flush(Sender<()>),
    Shutdown(Sender<()>),
}

fn write_pending(
    path: &Path,
    state: &mut FileState,
    pending: &mut String,
    pending_count: &mut u64,
    counters: &LogCounters,
) {
    if pending.is_empty() {
        return;
    }
    let len = pending.len() as u64;
    match state.file.write_all(pending.as_bytes()) {
        Ok(()) => {
            state.len += len;
            counters
                .written
                .fetch_add(*pending_count, Ordering::Relaxed);
        }
        Err(err) => {
            eprintln!("goble: could not write {}: {err}", path.display());
            counters.failures.fetch_add(1, Ordering::Relaxed);
        }
    }
    pending.clear();
    *pending_count = 0;
}

/// Format, redact and write a coalesced batch of records. Rotation happens
/// between lines exactly as the synchronous sink did: one previous file is
/// kept, and a rename failure leaves the current file growing rather than
/// losing a record.
fn write_batch(
    path: &Path,
    state: &Mutex<FileState>,
    redactor: &Mutex<Redactor>,
    max_bytes: u64,
    records: Vec<LogRecord>,
    counters: &LogCounters,
) {
    let redactor = match redactor.lock() {
        Ok(redactor) => redactor,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut state = match state.lock() {
        Ok(state) => state,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut pending = String::new();
    let mut pending_count = 0u64;
    for record in records {
        let message = redactor.scrub(&record.message);
        let message = truncate(&message);
        let location = match (&record.file, record.line) {
            (Some(file), Some(line)) => format!(" {file}:{line}"),
            (Some(file), None) => format!(" {file}"),
            _ => String::new(),
        };
        let line = format!(
            "{} {:<5} {}{location}: {message}\n",
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            record.level,
            record.target,
        );
        let len_before = state.len + pending.len() as u64;
        if len_before > 0 && len_before + line.len() as u64 > max_bytes {
            write_pending(path, &mut state, &mut pending, &mut pending_count, counters);
            rotate_open(path, &mut state);
        }
        pending.push_str(&line);
        pending_count += 1;
    }
    if pending_count > 0 {
        counters.batches.fetch_add(1, Ordering::Relaxed);
        write_pending(path, &mut state, &mut pending, &mut pending_count, counters);
    }
}

/// Appends redacted records to one file, rotating it when it reaches
/// `max_bytes`. A logging failure never propagates: it cannot stop the app.
pub struct FileLogger {
    path: PathBuf,
    state: Arc<Mutex<FileState>>,
    redactor: Arc<Mutex<Redactor>>,
    level: LevelFilter,
    max_bytes: u64,
    jobs: Option<Sender<LogJob>>,
    thread: Option<JoinHandle<()>>,
    counters: Arc<LogCounters>,
}

impl FileLogger {
    /// Open (and rotate when needed) the log file in `dir`.
    pub fn under(dir: impl AsRef<Path>, max_bytes: u64) -> std::io::Result<Self> {
        Self::under_inner(dir.as_ref(), max_bytes, None)
    }

    #[cfg(test)]
    fn under_gated(
        dir: impl AsRef<Path>,
        max_bytes: u64,
        gate: Arc<(Mutex<bool>, Condvar)>,
    ) -> std::io::Result<Self> {
        Self::under_inner(dir.as_ref(), max_bytes, Some(gate))
    }

    fn under_inner(
        dir: &Path,
        max_bytes: u64,
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    ) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(LOG_FILE);
        rotate_if_full(&path, max_bytes);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let len = file.metadata()?.len();
        let state = Arc::new(Mutex::new(FileState { file, len }));
        let redactor = Arc::new(Mutex::new(Redactor::new()));
        let counters = Arc::new(LogCounters::default());

        let (jobs, incoming) = mpsc::channel::<LogJob>();
        let thread_path = path.clone();
        let thread_state = Arc::clone(&state);
        let thread_redactor = Arc::clone(&redactor);
        let thread_counters = Arc::clone(&counters);
        let thread = std::thread::Builder::new()
            .name("goble-log".to_string())
            .spawn(move || loop {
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
                let mut records = Vec::new();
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
                        LogJob::Record(record) => records.push(record),
                        LogJob::Flush(ack) => {
                            flush_acks.push(ack);
                            break;
                        }
                        LogJob::Shutdown(ack) => {
                            shutdown_ack = Some(ack);
                            break;
                        }
                    }
                }
                if !records.is_empty() {
                    write_batch(
                        &thread_path,
                        &thread_state,
                        &thread_redactor,
                        max_bytes,
                        records,
                        &thread_counters,
                    );
                }
                for ack in flush_acks {
                    let _ = ack.send(());
                }
                if let Some(ack) = shutdown_ack {
                    let _ = ack.send(());
                    break;
                }
                if disconnected {
                    break;
                }
            })
            .ok();

        let jobs = thread.as_ref().map(|_| jobs);
        Ok(Self {
            path,
            state,
            redactor,
            level: LevelFilter::Info,
            max_bytes,
            jobs,
            thread,
            counters,
        })
    }

    /// The file this logger appends to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn level(&self) -> LevelFilter {
        self.level
    }

    pub fn set_level(&mut self, level: LevelFilter) {
        self.level = level;
    }

    /// Counters for the asynchronous writer.
    pub fn stats(&self) -> LogSinkStats {
        LogSinkStats {
            queued: self.counters.queued.load(Ordering::Relaxed),
            written: self.counters.written.load(Ordering::Relaxed),
            batches: self.counters.batches.load(Ordering::Relaxed),
            failures: self.counters.failures.load(Ordering::Relaxed),
        }
    }

    fn write_record(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let owned = LogRecord {
            level: record.level(),
            target: record.target().to_string(),
            file: record.file().map(str::to_string),
            line: record.line(),
            message: record.args().to_string(),
        };
        if let Some(jobs) = &self.jobs {
            match jobs.send(LogJob::Record(owned)) {
                Ok(()) => {
                    self.counters.queued.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                Err(SendError(LogJob::Record(record))) => {
                    // The writer died: fall back to a synchronous write so the
                    // record is not lost and logging never propagates.
                    write_batch(
                        &self.path,
                        &self.state,
                        &self.redactor,
                        self.max_bytes,
                        vec![record],
                        &self.counters,
                    );
                    return;
                }
                Err(SendError(_)) => return,
            }
        }
        write_batch(
            &self.path,
            &self.state,
            &self.redactor,
            self.max_bytes,
            vec![owned],
            &self.counters,
        );
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        self.write_record(record);
    }

    /// Wait until every record accepted before this call has been written and
    /// flush the underlying file. Called on exit and by tests.
    fn flush(&self) {
        if let Some(jobs) = &self.jobs {
            let (ack, receiver) = mpsc::channel();
            if jobs.send(LogJob::Flush(ack)).is_ok() {
                if matches!(receiver.recv_timeout(Duration::from_secs(5)), Ok(())) {
                    if let Ok(mut state) = self.state.lock() {
                        let _ = state.file.flush();
                    }
                    return;
                }
            }
        }
        if let Ok(mut state) = self.state.lock() {
            let _ = state.file.flush();
        }
    }
}

impl Drop for FileLogger {
    fn drop(&mut self) {
        if let Some(jobs) = self.jobs.take() {
            let (ack, receiver) = mpsc::channel();
            if jobs.send(LogJob::Shutdown(ack)).is_ok()
                && matches!(receiver.recv_timeout(Duration::from_secs(1)), Ok(()))
            {
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            } else {
                // Bounded: detach a writer that was already busy/blocked.
                self.thread.take();
            }
        }
        if let Ok(mut state) = self.state.lock() {
            let _ = state.file.flush();
        }
    }
}

/// Keep one previous file. A rename that fails leaves the current file to grow
/// past the cap instead of losing records or failing the run.
fn rotate_if_full(path: &Path, max_bytes: u64) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    if metadata.len() == 0 || metadata.len() < max_bytes {
        return;
    }
    let rotated = path.with_file_name(ROTATED_LOG_FILE);
    let _ = std::fs::rename(path, rotated);
}

fn rotate_open(path: &Path, state: &mut FileState) {
    let _ = state.file.flush();
    let rotated = path.with_file_name(ROTATED_LOG_FILE);
    if std::fs::rename(path, &rotated).is_err() {
        return;
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(path) {
        state.file = file;
        state.len = 0;
    }
}

/// `env_logger` for the terminal, plus the file that survives a GUI run.
pub struct TeeLogger {
    stderr: Box<dyn Log>,
    stderr_level: LevelFilter,
    file: Option<FileLogger>,
}

impl TeeLogger {
    /// The most verbose level any sink accepts; this is what the process-wide
    /// max level must be set to, or a record never reaches the sink.
    pub fn max_level(&self) -> LevelFilter {
        let file_level = self
            .file
            .as_ref()
            .map(FileLogger::level)
            .unwrap_or(LevelFilter::Off);
        self.stderr_level.max(file_level)
    }

    /// Where the file sink writes, for diagnostics and tests.
    pub fn file_path(&self) -> Option<&Path> {
        self.file.as_ref().map(FileLogger::path)
    }
}

impl Log for TeeLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.stderr.enabled(metadata)
            || self
                .file
                .as_ref()
                .is_some_and(|file| file.enabled(metadata))
    }

    fn log(&self, record: &Record<'_>) {
        self.stderr.log(record);
        if let Some(file) = &self.file {
            file.log(record);
        }
    }

    fn flush(&self) {
        self.stderr.flush();
        if let Some(file) = &self.file {
            file.flush();
        }
    }
}

/// The app's logger: `env_logger` on stderr, and a file when `~/.goble` can be
/// resolved. The file keeps at least `Info` even when `RUST_LOG` leaves stderr
/// at its default of `Error`, so warnings reach disk during a GUI run.
pub fn app_logger() -> TeeLogger {
    let stderr = env_logger::Builder::from_default_env().build();
    let stderr_level = stderr.filter();
    let file = goble_core::app_home::home_dir()
        .ok()
        .map(|home| home.join("logs"))
        .and_then(|dir| FileLogger::under(dir, DEFAULT_MAX_BYTES).ok())
        .map(|mut file| {
            file.set_level(LevelFilter::Info.max(stderr_level));
            file
        });
    TeeLogger {
        stderr: Box::new(stderr),
        stderr_level,
        file,
    }
}

/// Install [`app_logger`] as the process logger. Used when telemetry cannot
/// start; a logger already installed is left alone.
pub fn install_default() {
    let logger = app_logger();
    let level = logger.max_level();
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::{Level, Record};

    fn write_record(logger: &FileLogger, level: Level, message: &str) {
        logger.log(
            &Record::builder()
                .args(format_args!("{message}"))
                .level(level)
                .target("goble::test")
                .file(Some("test.rs"))
                .line(Some(42))
                .build(),
        );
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
    fn a_record_reaches_the_file_with_its_level_and_location() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = FileLogger::under(dir.path(), DEFAULT_MAX_BYTES).expect("logger");
        write_record(&logger, Level::Error, "LLM request failed: 400 Bad Request");
        logger.flush();

        let text = std::fs::read_to_string(logger.path()).expect("log file");
        assert!(text.contains("ERROR"), "{text}");
        assert!(text.contains("goble::test"), "{text}");
        assert!(
            text.contains("LLM request failed: 400 Bad Request"),
            "{text}"
        );
        assert!(text.contains("test.rs:42"), "{text}");
    }

    #[test]
    fn a_burst_is_coalesced_off_the_calling_thread() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gate = gate();
        let logger =
            FileLogger::under_gated(dir.path(), DEFAULT_MAX_BYTES, Arc::clone(&gate))
                .expect("logger");
        for index in 0..40 {
            write_record(&logger, Level::Info, &format!("queued line {index}"));
        }
        let stats = logger.stats();
        assert_eq!(stats.queued, 40);
        assert_eq!(stats.written, 0, "the calling thread wrote nothing");
        assert_eq!(
            std::fs::metadata(logger.path()).expect("log exists").len(),
            0,
            "the file is still empty while the writer is paused"
        );

        release(&gate);
        logger.flush();
        let stats = logger.stats();
        assert_eq!(stats.written, 40);
        assert_eq!(stats.batches, 1, "a paused burst coalesces into one batch");
        assert_eq!(stats.failures, 0);
        let text = std::fs::read_to_string(logger.path()).expect("log file");
        assert_eq!(text.lines().count(), 40);
        assert!(text.contains("queued line 0") && text.contains("queued line 39"));
    }

    #[test]
    fn dropping_the_logger_flushes_every_queued_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let logger = FileLogger::under(dir.path(), DEFAULT_MAX_BYTES).expect("logger");
            for index in 0..5 {
                write_record(&logger, Level::Warn, &format!("dropping line {index}"));
            }
        }
        let text = std::fs::read_to_string(dir.path().join(LOG_FILE)).expect("log file");
        assert_eq!(text.lines().count(), 5, "{text}");
    }

    #[test]
    fn a_credential_in_a_message_is_scrubbed_before_it_is_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = FileLogger::under(dir.path(), DEFAULT_MAX_BYTES).expect("logger");
        write_record(
            &logger,
            Level::Error,
            "Authorization: Bearer abcdef1234567890 rejected",
        );
        logger.flush();

        let text = std::fs::read_to_string(logger.path()).expect("log file");
        assert!(!text.contains("abcdef1234567890"), "{text}");
        assert!(text.contains("[redacted]"), "{text}");
    }

    #[test]
    fn a_full_file_is_rotated_and_the_previous_line_is_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = FileLogger::under(dir.path(), 80).expect("logger");
        write_record(&logger, Level::Error, "first line that fills the file");
        write_record(&logger, Level::Error, "second line forces a rotation");
        logger.flush();

        let current = std::fs::read_to_string(dir.path().join(LOG_FILE)).expect("current log");
        let rotated =
            std::fs::read_to_string(dir.path().join(ROTATED_LOG_FILE)).expect("rotated log");
        assert!(current.contains("second line"), "{current}");
        assert!(rotated.contains("first line"), "{rotated}");
    }

    /// The settings/git event paths must not print debug lines per event. A
    /// regression here is a synchronous stderr write per frame/event (and a
    /// profile line on every settings refresh or open).
    #[test]
    fn the_event_paths_do_not_print_debug_lines() {
        let debug_print = ["eprint", "ln!"].concat();
        let profile_tag = ["[settings", "-profile]"].concat();
        let frame_debug = ["goble::", "frame"].concat();
        let turn_debug = ["chat:turn_finished", " for "].concat();
        let sources: [(&str, &str); 6] = [
            ("settings state", include_str!("state/ui_state/settings.rs")),
            ("spaces", include_str!("state/ui_state/spaces.rs")),
            ("shell actions", include_str!("actions/make/shell.rs")),
            ("root events", include_str!("root_view/events.rs")),
            ("root element", include_str!("root_view/element.rs")),
            ("git jobs", include_str!("state/ui_state/git_jobs.rs")),
        ];
        for (name, source) in sources {
            assert!(
                !source.contains(debug_print.as_str()),
                "{name} still has a per-event eprintln!"
            );
            assert!(
                !source.contains(profile_tag.as_str()),
                "{name} still logs the settings profile"
            );
            assert!(
                !source.contains(frame_debug.as_str()),
                "{name} still logs frame layout timing"
            );
            assert!(
                !source.contains(turn_debug.as_str()),
                "{name} still logs every turn-finished event"
            );
        }
    }

    #[test]
    fn an_over_verbose_message_is_cut_instead_of_written_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = FileLogger::under(dir.path(), DEFAULT_MAX_BYTES).expect("logger");
        let body = "provider said no ".repeat(MAX_MESSAGE_CHARS / 8);
        write_record(&logger, Level::Error, &body);
        logger.flush();

        let text = std::fs::read_to_string(logger.path()).expect("log file");
        assert!(text.contains("[truncated]"), "{}", text.len());
        assert!(!text.contains(&body), "the full body must not be written");
    }
}
