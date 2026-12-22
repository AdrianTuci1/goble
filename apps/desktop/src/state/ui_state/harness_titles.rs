//! Background harness-title lookups.
//!
//! A CLI harness keeps its session store on disk, and SQLite-backed stores
//! (Antigravity, Hermes) are read through the `sqlite3` helper. That helper must
//! never run on the UI refresh path: a locked database would freeze paint and
//! input. The refresh hands the eligible chats to one worker thread, which
//! resolves their session claims and titles off the frame; the frame drains the
//! answers and applies them to the store on the next pass.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use goble_desktop_service::Chat;

/// One conversation's lookup input, snapshotted on the UI thread.
pub(super) struct HarnessTitleJobChat {
    pub chat: Chat,
    pub harness_id: String,
    pub directory: String,
    /// The lookup state signature the UI stored with the pending request.
    pub signature: String,
    /// The chat has no claimed harness session yet.
    pub needs_claim: bool,
    /// The chat's title should be read from its harness store.
    pub lookup_title: bool,
}

/// A batch of conversations to resolve on the worker thread.
pub(super) struct HarnessTitleJob {
    pub chats: Vec<HarnessTitleJobChat>,
}

/// One conversation's title lookup answer.
pub(super) struct HarnessTitleOutcome {
    pub chat_id: String,
    /// Signature computed against the session claimed by this job (if any), so
    /// a negative answer is remembered against the state it actually saw.
    pub signature: String,
    pub session: Option<String>,
    pub title: Option<String>,
}

/// What one worker pass produced for the UI thread to apply.
pub(super) struct HarnessTitleResult {
    pub completed: Vec<(String, String)>,
    pub claims: Vec<(String, String)>,
    pub titles: Vec<HarnessTitleOutcome>,
}

/// The lookup signature for a conversation: a rename, directory change or new
/// claimed session makes a cached negative answer stale and re-eligible.
pub(super) fn lookup_signature(
    chat: &Chat,
    harness_id: &str,
    directory: &str,
    session: Option<&str>,
) -> String {
    format!(
        "{harness_id}\0{directory}\0{}\0{}\0{}",
        session.unwrap_or(""),
        chat.title,
        chat.provider.as_deref().unwrap_or(""),
    )
}

/// The single worker thread and the per-chat pending/negative bookkeeping.
pub(super) struct HarnessTitleWorker {
    jobs: Option<Sender<HarnessTitleJob>>,
    done: Arc<Mutex<Vec<HarnessTitleResult>>>,
    pending: HashMap<String, String>,
    failed: HashMap<String, String>,
}

impl HarnessTitleWorker {
    pub(super) fn new() -> Self {
        Self {
            jobs: None,
            done: Arc::new(Mutex::new(Vec::new())),
            pending: HashMap::new(),
            failed: HashMap::new(),
        }
    }

    pub(super) fn is_pending(&self, chat_id: &str) -> bool {
        self.pending.contains_key(chat_id)
    }

    pub(super) fn has_work(&self) -> bool {
        if !self.pending.is_empty() {
            return true;
        }
        self.done
            .lock()
            .map(|slot| !slot.is_empty())
            .unwrap_or(false)
    }

    pub(super) fn mark_pending(&mut self, chat_id: String, signature: String) {
        self.pending.insert(chat_id, signature);
    }

    pub(super) fn clear_pending(&mut self, chat_id: &str, signature: &str) {
        if self.pending.get(chat_id).map(String::as_str) == Some(signature) {
            self.pending.remove(chat_id);
        }
    }

    pub(super) fn is_negative(&self, chat_id: &str, signature: &str) -> bool {
        self.failed.get(chat_id).map(String::as_str) == Some(signature)
    }

    pub(super) fn mark_negative(&mut self, chat_id: String, signature: String) {
        self.failed.insert(chat_id, signature);
    }

    pub(super) fn clear_negative(&mut self, chat_id: &str) {
        self.failed.remove(chat_id);
    }

    pub(super) fn retain(&mut self, ids: &HashSet<String>) {
        self.failed.retain(|id, _| ids.contains(id));
    }

    pub(super) fn enqueue(&mut self, job: HarnessTitleJob) -> bool {
        if self.jobs.is_none() {
            self.jobs = spawn_worker(Arc::clone(&self.done));
        }
        let Some(sender) = self.jobs.as_ref() else {
            return false;
        };
        if sender.send(job).is_err() {
            self.jobs = None;
            return false;
        }
        true
    }

    pub(super) fn drain(&mut self) -> Vec<HarnessTitleResult> {
        self.done
            .lock()
            .map(|mut slot| std::mem::take(&mut *slot))
            .unwrap_or_default()
    }
}

fn spawn_worker(done: Arc<Mutex<Vec<HarnessTitleResult>>>) -> Option<Sender<HarnessTitleJob>> {
    let (jobs, inbox) = mpsc::channel::<HarnessTitleJob>();
    std::thread::Builder::new()
        .name("goble-harness-titles".to_string())
        .spawn(move || {
            while let Ok(job) = inbox.recv() {
                let result = run_job(job);
                if let Ok(mut slot) = done.lock() {
                    slot.push(result);
                }
            }
        })
        .ok()
        .map(|_| jobs)
}

fn run_job(job: HarnessTitleJob) -> HarnessTitleResult {
    let mut sessions_cache: HashMap<(String, String), Vec<(String, SystemTime)>> = HashMap::new();
    let taken: HashSet<String> = job
        .chats
        .iter()
        .filter_map(|entry| entry.chat.agent_id.as_deref())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    let mut effective_sessions: HashMap<String, String> = job
        .chats
        .iter()
        .filter_map(|entry| {
            let session = entry
                .chat
                .agent_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_string)?;
            Some((entry.chat.id.clone(), session))
        })
        .collect();
    let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, entry) in job.chats.iter().enumerate() {
        if entry.needs_claim {
            groups
                .entry((entry.harness_id.clone(), entry.directory.clone()))
                .or_default()
                .push(index);
        }
    }
    let mut claims = Vec::new();
    for ((harness, directory), indices) in groups {
        let sessions = sessions_cache
            .entry((harness.clone(), directory.clone()))
            .or_insert_with(|| crate::terminal::sessions_newest_first(&harness, &directory))
            .clone();
        let available: Vec<(String, SystemTime)> = sessions
            .into_iter()
            .filter(|(id, _)| !taken.contains(id))
            .collect();
        if available.is_empty() {
            continue;
        }
        let chats: Vec<&Chat> = indices
            .iter()
            .map(|&index| &job.chats[index].chat)
            .collect();
        for (conversation, session) in super::refresh::sessions_for_chats(&chats, &available) {
            effective_sessions.insert(conversation.clone(), session.clone());
            claims.push((conversation, session));
        }
    }

    let mut completed = Vec::new();
    let mut titles = Vec::new();
    for entry in &job.chats {
        completed.push((entry.chat.id.clone(), entry.signature.clone()));
        if !entry.lookup_title {
            continue;
        }
        let session = effective_sessions.get(&entry.chat.id).cloned();
        let title = match session.as_deref() {
            Some(session) => crate::terminal::session_title_for(
                &entry.harness_id,
                &entry.directory,
                session,
            ),
            None => {
                let sessions = sessions_cache
                    .entry((entry.harness_id.clone(), entry.directory.clone()))
                    .or_insert_with(|| {
                        crate::terminal::sessions_newest_first(&entry.harness_id, &entry.directory)
                    });
                if sessions.is_empty() {
                    crate::terminal::session_title(&entry.harness_id, &entry.directory)
                } else {
                    None
                }
            }
        };
        let signature = lookup_signature(
            &entry.chat,
            &entry.harness_id,
            &entry.directory,
            session.as_deref(),
        );
        titles.push(HarnessTitleOutcome {
            chat_id: entry.chat.id.clone(),
            signature,
            session,
            title,
        });
    }
    HarnessTitleResult {
        completed,
        claims,
        titles,
    }
}
