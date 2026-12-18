use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::sync::oneshot;

use crate::harness::{CommandRunner, WebSearchConfig};
use crate::llm::LlmProvider;
use crate::mcp_manager::McpManager;
use crate::protocol::DesktopMessage;
use crate::store::Store;
use crate::subagent::{SubAgentRecord, SubagentLimits};
use crate::worker::WorkerId;

use super::cancel::ChildCancel;
use super::registry::SubAgentRegistry;
use super::run::run_child_task;

/// Everything a child run needs beyond its own spec: the harness handles the
/// parent's turn is executing with, carried through rather than rebuilt, plus
/// this child's stop bit. Owned, because the child runs on a task of its own.
#[derive(Clone)]
pub(crate) struct ChildDeps {
    pub host: SubAgentHost,
    pub provider: String,
    pub model: String,
    pub web_search: WebSearchConfig,
    pub cancel: ChildCancel,
}

/// The harness side of a child run: the same handles the parent's turn uses,
/// the registry the child's record lives in, the parent's cancel bit and the
/// foreground budget. Cheap to clone; built per turn by the `Harness`, which is
/// where those handles live.
#[derive(Clone)]
pub(crate) struct SubAgentHost {
    pub(crate) store: Store,
    pub(crate) runner: Arc<dyn CommandRunner>,
    pub(crate) llm: Arc<dyn LlmProvider>,
    pub(crate) deploy_sender:
        Option<Arc<dyn Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync>>,
    pub(crate) mcp_manager: McpManager,
    pub(crate) docs_dir: PathBuf,
    /// Nearent-first roots for skills a child may load, the same catalog the
    /// parent uses (`~/.goble/skills`, then `~/.goble/bundled/skills`).
    pub(crate) skills_dirs: Vec<PathBuf>,
    /// Root the children's own working directories are made under, outside any
    /// project (`~/.goble/worktrees` for the app).
    pub(crate) worktrees_dir: PathBuf,
    pub(crate) registry: SubAgentRegistry,
    pub(crate) parent_cancel: Arc<AtomicBool>,
    pub(crate) foreground_wait: Duration,
    /// The recursion-depth bound the spawn tool and child tool set enforce.
    pub(crate) max_depth: u32,
    /// The maximum number of live children the registry accepts.
    pub(crate) max_parallel: u32,
    /// Shared computer-use runtime (if `[cua] enabled = true`); sub-agents use
    /// the same helper but cannot request system input.
    pub(crate) cua: Option<Arc<crate::harness::CuaToolRuntime>>,
}

impl SubAgentHost {
    /// The wall-clock budget a foreground spawn awaits its child for.
    pub(crate) fn foreground_wait(&self) -> Duration {
        self.foreground_wait
    }

    /// Whether another child may be registered right now. The spawn tool checks
    /// this before creating a child chat; [`Self::spawn_child`] re-checks under
    /// the registry lock, so the limit wins even if two spawns race.
    pub(crate) fn has_parallel_capacity(&self) -> bool {
        self.registry.running_count() < self.max_parallel.max(1)
    }

    /// Register the child, put its loop on a task and hand back the terminal
    /// record. The receiver is what a foreground awaiter waits on; a background
    /// spawn drops it and the child keeps running to its terminal status. The
    /// spawn is refused when the registry is already at the parallelism limit.
    pub(crate) fn spawn_child(
        &self,
        mut record: SubAgentRecord,
        provider: &str,
        model: &str,
        web_search: &WebSearchConfig,
    ) -> Result<oneshot::Receiver<SubAgentRecord>> {
        record.begin_running();
        let cancel = ChildCancel::new(Arc::clone(&self.parent_cancel));
        if !self
            .registry
            .try_register(record.clone(), cancel.clone(), self.max_parallel)
        {
            anyhow::bail!(
                "sub-agent parallelism limit reached: {} already running (limit {})",
                self.registry.running_count(),
                self.max_parallel
            );
        }
        let deps = ChildDeps {
            host: self.clone(),
            provider: provider.to_string(),
            model: model.to_string(),
            web_search: web_search.clone(),
            cancel,
        };
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(run_child_task(record, deps, sender));
        Ok(receiver)
    }
}
