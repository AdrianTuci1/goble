//! Per-message element cache for the transcript.
//!
//! The app rebuilds its tree every frame, and a streaming reply used to make
//! every loaded message build a fresh bubble. The cache keeps a row's element
//! under its message id + a revision that covers the row data and the fold
//! maps: an unchanged row hands back the same child, while the one row whose
//! content or fold changed is rebuilt. Old rows are pruned at the end of every
//! rebuild, so a paged transcript never grows the cache without bound.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::elements::{Element, SelectableText};

struct CachedRow {
    signature: u64,
    element: Rc<RefCell<Box<dyn Element>>>,
}

/// A cache of transcript row elements, keyed by message id.
#[derive(Default)]
pub struct ChatRowCache {
    /// Rows keyed by the view scope that built them and the message key. A
    /// split pane showing the same conversation must not hand its rows to the
    /// other pane: the row records its text into the recording of the pane
    /// that built it.
    entries: HashMap<(u64, String), CachedRow>,
    /// The text recording a view scope paints into, kept here so a cached row
    /// and the frame stamping it share one recording across rebuilds. A fresh
    /// `ChatView` every frame would otherwise mint a recording that none of
    /// the reused rows write to.
    recordings: HashMap<u64, Rc<RefCell<SelectableText>>>,
    builds: u64,
    reuse: u64,
}

impl std::fmt::Debug for ChatRowCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatRowCache")
            .field("entries", &self.entries.len())
            .field("builds", &self.builds)
            .field("reuse", &self.reuse)
            .finish()
    }
}

impl ChatRowCache {
    /// The cached row for `key`, rebuilt only when its signature changed.
    pub fn element(
        &mut self,
        key: &str,
        signature: u64,
        build: impl FnOnce() -> Box<dyn Element>,
    ) -> Rc<RefCell<Box<dyn Element>>> {
        self.element_scoped(0, key, signature, build)
    }

    /// The scoped form of [`Self::element`]: `scope` names the view that owns
    /// the row (a pane id in the app), so two panes showing the same
    /// conversation keep their own rows and text recordings.
    pub fn element_scoped(
        &mut self,
        scope: u64,
        key: &str,
        signature: u64,
        build: impl FnOnce() -> Box<dyn Element>,
    ) -> Rc<RefCell<Box<dyn Element>>> {
        let cache_key = (scope, key.to_string());
        if let Some(cached) = self.entries.get(&cache_key) {
            if cached.signature == signature {
                self.reuse += 1;
                return Rc::clone(&cached.element);
            }
        }
        self.builds += 1;
        let element = Rc::new(RefCell::new(build()));
        self.entries.insert(
            cache_key,
            CachedRow {
                signature,
                element: Rc::clone(&element),
            },
        );
        element
    }

    /// The recording every row built for `scope` writes its painted text
    /// into. It outlives the per-frame [`crate::ChatView`], which is what makes
    /// a cached row still feed the frame that reuses it.
    pub fn recording(&mut self, scope: u64) -> Rc<RefCell<SelectableText>> {
        Rc::clone(
            self.recordings
                .entry(scope)
                .or_insert_with(|| Rc::new(RefCell::new(SelectableText::default()))),
        )
    }

    /// Drop entries whose row is no longer loaded (an older page replaced by a
    /// newer one, a message deleted).
    pub fn retain(&mut self, keys: &HashSet<String>) {
        self.retain_scoped(0, keys);
    }

    /// The scoped form of [`Self::retain`]: only the current view's rows are
    /// pruned, so a frame for one pane never evicts another pane's cache.
    pub fn retain_scoped(&mut self, scope: u64, keys: &HashSet<String>) {
        self.entries
            .retain(|(entry_scope, key), _| *entry_scope != scope || keys.contains(key));
    }

    /// How many rows this cache built. Test observability for the memoisation
    /// contract; not read by the app.
    pub fn build_count(&self) -> u64 {
        self.builds
    }

    /// How many lookups reused a cached row. Test observability.
    pub fn reuse_count(&self) -> u64 {
        self.reuse
    }

    /// How many rows are cached right now.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
