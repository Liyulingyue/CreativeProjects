//! The size of the directories in a listing.
//!
//! The size of a directory is the sum of everything under it, so
//! finding it means walking the tree.  On a disk with tens of thousands
//! of files that takes seconds -- long enough that a page should not
//! wait for it.
//!
//! So the listing comes back without the sizes, and the page asks for
//! them afterwards.  Two things keep the walk from being a problem:
//!
//!   - only one walk runs at a time.  Two of them would read the same
//!     disk twice and make both of them slower; the second one waits,
//!     and finds the numbers already in the cache when its turn comes.
//!   - the walk stops when nobody wants it any more.  The browser
//!     goes away -- the user closed the page or opened another
//!     directory -- the request is dropped, the flag is set, and the
//!     walk notices at its next checkpoint.

use crate::state::AppState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Sets the flag when the response is dropped.
///
/// Dropping the response is what happens when the browser goes away:
/// the request is aborted, the handler's future is dropped, and this
/// guard with it.  The walk then stops at its next checkpoint instead
/// of reading a disk nobody is waiting for.
pub struct CancelOnDrop(Arc<AtomicBool>);

impl CancelOnDrop {
    pub fn new(cancel: &Arc<AtomicBool>) -> Self {
        Self(cancel.clone())
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The size of every directory in a listing.
///
/// The result is the virtual path of each directory and its size.
pub fn listing_sizes(
    state: &AppState,
    dir: &Path,
    cancel: Arc<AtomicBool>,
) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !crate::util::is_hidden(p))
        .collect();
    dirs.sort();
    for d in dirs {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // Wait for the other walk, if there is one -- but do not wait
        // for it if nobody is waiting for us any more.
        let guard = loop {
            if cancel.load(Ordering::Relaxed) {
                return out;
            }
            match state.size_lock.try_lock() {
                Some(g) => break g,
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let size = state.dir_size_cancelable(&d, &cancel);
        drop(guard);
        match size {
            Some(n) => out.push((crate::util::virtual_path(&state.cfg.storage_root, &d), n)),
            // The walk was cancelled halfway through: the number would
            // be a lie, so it is not given out.
            None => break,
        }
    }
    out
}
