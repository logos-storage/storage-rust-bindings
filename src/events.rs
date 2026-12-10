//! Node events
//!
//! libstorage sends the events to the whole node, not to a call.
//! [`NodeEvents`] gives each download event to the `download_stream` call
//! of its CID.

use crate::error::{Result, StorageError};
use crate::ffi::{bridge_add_download_chunk_listener, bridge_add_download_done_listener};
use libc::{c_char, c_void, size_t};
use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Receives each chunk of a download
pub(crate) type ChunkCallback = Box<dyn Fn(&[u8]) + Send>;

/// Receives the events of a `download_stream` call
pub(crate) struct DownloadListener {
    pub(crate) on_chunk: ChunkCallback,
    /// Receives the error message, or None on success
    pub(crate) on_done: Box<dyn Fn(Option<String>) + Send>,
}

/// The download listeners by CID, each with its id
type Downloads = HashMap<String, (u64, DownloadListener)>;

/// Receives the events of a node
pub(crate) struct NodeEvents {
    // The lock is held during the listener calls too. So once remove_download
    // returns, the listener doesn't run any more.
    // Each listener has an id, so a call removes only its own listener.
    downloads: Mutex<Downloads>,
    next_id: AtomicU64,
}

impl NodeEvents {
    pub(crate) fn new() -> Self {
        Self {
            downloads: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// Registers the event listeners on the node context.
    ///
    /// # Safety
    ///
    /// `ctx` must be a valid node context. `self` must stay alive until the
    /// context is destroyed: the node calls it on every event.
    pub(crate) unsafe fn listen(&self, ctx: *mut c_void) -> Result<()> {
        let user_data = self as *const NodeEvents as *mut c_void;

        if bridge_add_download_chunk_listener(ctx, user_data) == 0 {
            return Err(StorageError::node_error(
                "new",
                "Failed to listen to the download chunk events",
            ));
        }

        if bridge_add_download_done_listener(ctx, user_data) == 0 {
            return Err(StorageError::node_error(
                "new",
                "Failed to listen to the download done events",
            ));
        }

        Ok(())
    }

    /// Adds the listener of a CID, in place of the previous one, and returns its id
    pub(crate) fn add_download(&self, cid: &str, listener: DownloadListener) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.lock_downloads()
            .insert(cid.to_string(), (id, listener));
        id
    }

    /// Removes the listener of a CID, only if it is still the one with this id
    pub(crate) fn remove_download(&self, cid: &str, id: u64) {
        let mut downloads = self.lock_downloads();
        if downloads
            .get(cid)
            .is_some_and(|(current, _)| *current == id)
        {
            downloads.remove(cid);
        }
    }

    // The callbacks run on the event thread of libstorage: a panic there aborts
    // the process, so a poisoned lock is used as it is.
    fn lock_downloads(&self) -> MutexGuard<'_, Downloads> {
        self.downloads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Receives the on_download_chunk event: download_stream read a chunk
///
/// # Safety
///
/// `cid` must be a null-terminated C string, `data` must point to `len` bytes,
/// and `user_data` must be the NodeEvents given to [`NodeEvents::listen`].
#[no_mangle]
pub unsafe extern "C" fn c_on_download_chunk(
    cid: *const c_char,
    data: *const u8,
    len: size_t,
    user_data: *mut c_void,
) {
    if cid.is_null() || user_data.is_null() {
        return;
    }

    let events = unsafe { &*(user_data as *const NodeEvents) };
    let cid = unsafe { CStr::from_ptr(cid) }.to_string_lossy();

    let downloads = events.lock_downloads();
    if let Some((_, listener)) = downloads.get(cid.as_ref()) {
        let chunk = if data.is_null() {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        (listener.on_chunk)(chunk);
    }
}

/// Receives the on_download_done event: download_stream sent its last chunk.
/// An empty error means success.
///
/// # Safety
///
/// `cid` and `error` must be null-terminated C strings, and `user_data` must be
/// the NodeEvents given to [`NodeEvents::listen`].
#[no_mangle]
pub unsafe extern "C" fn c_on_download_done(
    cid: *const c_char,
    error: *const c_char,
    user_data: *mut c_void,
) {
    if cid.is_null() || user_data.is_null() {
        return;
    }

    let events = unsafe { &*(user_data as *const NodeEvents) };
    let cid = unsafe { CStr::from_ptr(cid) }.to_string_lossy();

    let error = if error.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned(),
        )
    };
    let error = error.filter(|message| !message.is_empty());

    let downloads = events.lock_downloads();
    if let Some((_, listener)) = downloads.get(cid.as_ref()) {
        (listener.on_done)(error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener() -> DownloadListener {
        DownloadListener {
            on_chunk: Box::new(|_| {}),
            on_done: Box::new(|_| {}),
        }
    }

    #[test]
    fn test_remove_download_keeps_the_listener_that_replaced_it() {
        let events = NodeEvents::new();
        let first = events.add_download("cid", listener());
        let second = events.add_download("cid", listener());

        events.remove_download("cid", first);
        assert!(events.lock_downloads().contains_key("cid"));

        events.remove_download("cid", second);
        assert!(!events.lock_downloads().contains_key("cid"));
    }
}
