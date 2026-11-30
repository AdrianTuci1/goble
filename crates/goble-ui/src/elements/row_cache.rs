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

use crate::elements::Element;

struct CachedRow {
    signature: u64,
    element: Rc<RefCell<Box<dyn Element>>>,
}

/// A cache of transcript row elements, keyed by message id.
#[derive(Default)]
pub struct ChatRowCache {
    entries: HashMap<String, CachedRow>,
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
        if let Some(cached) = self.entries.get(key) {
            if cached.signature == signature {
                self.reuse += 1;
                return Rc::clone(&cached.element);
            }
        }
        self.builds += 1;
        let element = Rc::new(RefCell::new(build()));
        self.entries.insert(
            key.to_string(),
            CachedRow {
                signature,
                element: Rc::clone(&element),
            },
        );
        element
    }

    /// Drop entries whose row is no longer loaded (an older page replaced by a
    /// newer one, a message deleted).
    pub fn retain(&mut self, keys: &HashSet<String>) {
        self.entries.retain(|key, _| keys.contains(key));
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
