//! Stream download operations for Storage
//!
//! This module provides high-level streaming download functionality for the Storage network.
//! It supports downloading content directly to files, writers, or custom destinations
//! with progress tracking and verification.

use crate::callback::{with_libstorage_lock, CallbackFuture};
use crate::download::session::download_init_sync;
use crate::download::types::{DownloadOptions, DownloadResult, DownloadStreamOptions};
use crate::error::{Result, StorageError};
use crate::events::DownloadListener;
use crate::ffi::{bridge_download_cancel, bridge_download_stream, string_to_c_string};
use crate::node::lifecycle::StorageNode;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// Removes the download listener of a CID and closes its download session when
/// it is dropped, so this also happens when the download_stream future is dropped
struct DownloadStreamGuard {
    node: StorageNode,
    cid: String,
    listener_id: u64,
}

impl Drop for DownloadStreamGuard {
    fn drop(&mut self) {
        self.node
            .events()
            .remove_download(&self.cid, self.listener_id);

        // Like Go's DownloadStream, we always close the session at the end.
        // Nobody waits for the reply: after a full stream, libstorage already
        // closed the session and the reply is an error.
        let c_cid = string_to_c_string(&self.cid);
        let result = with_libstorage_lock(|| unsafe {
            self.node.with_ctx(|ctx| {
                bridge_download_cancel(ctx as *mut _, c_cid.as_ptr(), std::ptr::null_mut())
            })
        });

        if result != 0 {
            eprintln!("Failed to close the download session of {}", self.cid);
        }
    }
}

/// Download content as a stream to various destinations
///
/// High-level function that downloads content from the Storage network and streams it
/// to a file, writer, or custom callback. This function handles the complete download
/// process including session management, progress tracking, and error handling.
///
/// If a session already exists for this CID, it is kept and the `local` and `advertise`
/// options are ignored. A different `private` value is an error.
///
/// libstorage writes the file of `filepath` itself.
///
/// The chunks come as events of libstorage, and the function returns after the
/// event that comes after the last chunk. libstorage drops events when its event
/// queue is full. Then this function doesn't return: wrap it in a timeout,
/// e.g. with `tokio::time::timeout`. Dropping the future closes the download session.
///
/// The first error of the writer is returned once the download is done.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cid` - The content ID to download
/// * `options` - Stream download options including destination and configuration
///
/// # Returns
///
/// A `DownloadResult` containing download statistics and metadata
///
/// # Errors
///
/// Returns an error if:
/// - The CID is empty
/// - The options are invalid
/// - The download fails for any reason
pub async fn download_stream(
    node: &StorageNode,
    cid: &str,
    options: DownloadStreamOptions,
) -> Result<DownloadResult> {
    if cid.is_empty() {
        return Err(StorageError::invalid_parameter(
            "cid",
            "CID cannot be empty",
        ));
    }

    options.validate()?;

    let start_time = std::time::Instant::now();
    let chunk_size = options.chunk_size.unwrap_or(64 * 1024);

    let total_bytes = Arc::new(Mutex::new(0usize));
    let total_bytes_clone = total_bytes.clone();

    let future = CallbackFuture::new();

    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let tx_clone = tx.clone();
    let writer_task = if options.writer.is_some() {
        let mut writer = options.writer.unwrap();
        // The thread stops at the first error of the writer and returns it
        Some(std::thread::spawn(move || -> std::io::Result<()> {
            while let Ok(chunk) = rx.recv() {
                writer.write_all(&chunk)?;
            }
            Ok(())
        }))
    } else {
        // Without a writer, the chunks are not kept
        drop(rx);
        None
    };

    let download_options = DownloadOptions::new(cid)
        .chunk_size(chunk_size)
        .timeout(options.timeout.unwrap_or(300))
        .verify(options.verify)
        .local(options.local)
        .private(options.private)
        .advertise(options.advertise);

    download_init_sync(node, cid, &download_options)?;

    // done_tx gets the error of the done event, which comes after the last chunk
    let (done_tx, done_rx) = futures::channel::oneshot::channel::<Option<String>>();
    let done_tx = Mutex::new(Some(done_tx));

    let events = node.events();
    let listener_id = events.add_download(
        cid,
        DownloadListener {
            on_chunk: Box::new(move |chunk_bytes| {
                let mut total = total_bytes_clone.lock().unwrap();
                *total += chunk_bytes.len();

                // The send fails without a writer, or after an error of the writer,
                // which download_stream returns at the end
                let _ = tx_clone.send(chunk_bytes.to_vec());
            }),
            on_done: Box::new(move |error| {
                // Only the first done event counts. The send fails only when
                // download_stream is already gone, so nobody waits for it.
                if let Some(done_tx) = done_tx.lock().unwrap().take() {
                    let _ = done_tx.send(error);
                }
            }),
        },
    );
    let guard = DownloadStreamGuard {
        node: node.clone(),
        cid: cid.to_string(),
        listener_id,
    };

    let context_ptr = future.context_ptr();
    let filepath_str = options
        .filepath
        .as_ref()
        .and_then(|p| p.to_str())
        .unwrap_or("");

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            let c_cid = string_to_c_string(cid);
            let c_filepath = string_to_c_string(filepath_str);

            bridge_download_stream(
                ctx as *mut _,
                c_cid.as_ptr(),
                chunk_size as u64,
                c_filepath.as_ptr(),
                context_ptr.as_ptr(),
            )
        })
    });

    if result != 0 {
        return Err(StorageError::download_error("Failed to download stream"));
    }

    let reply = future.await;

    // The reply can come before the last chunks, so we wait for the done event.
    // We wait for it even after an error: otherwise its late events could reach
    // the next download_stream of the same CID.
    let done = done_rx.await;

    reply?;

    match done {
        Ok(None) => {}
        Ok(Some(message)) => return Err(StorageError::download_error(message)),
        Err(_) => {
            return Err(StorageError::download_error(
                "The download listener was replaced before the end of the download",
            ));
        }
    }

    // No event reaches the listener after this, so the writer thread got every chunk
    drop(guard);
    drop(tx);

    if let Some(handle) = writer_task {
        match handle.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(StorageError::Io(e)),
            Err(e) => eprintln!("Writer thread failed: {:?}", e),
        }
    }

    let duration = start_time.elapsed();
    let bytes_downloaded = *total_bytes.lock().unwrap();

    let mut result = DownloadResult::new(cid.to_string(), bytes_downloaded)
        .duration_ms(duration.as_millis() as u64)
        .verified(options.verify);

    if let Some(filepath) = options.filepath {
        result = result.filepath(filepath);
    }

    Ok(result)
}

/// Download content directly to a file
///
/// Convenience function that downloads content directly to a file.
/// This is a simplified version of `download_stream` for the common case
/// of downloading to a file.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cid` - The content ID to download
/// * `filepath` - The path where the file should be saved
///
/// # Returns
///
/// A `DownloadResult` containing download statistics
///
/// # Errors
///
/// Returns an error if the download fails
pub async fn download_to_file(
    node: &StorageNode,
    cid: &str,
    filepath: &std::path::Path,
) -> Result<DownloadResult> {
    let options = DownloadStreamOptions::new(cid).filepath(filepath.to_path_buf());

    download_stream(node, cid, options).await
}

/// Download content to a custom writer
///
/// Convenience function that downloads content to any type that implements Write.
/// This is useful for streaming to memory buffers, network streams, or custom destinations.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cid` - The content ID to download
/// * `writer` - Any type that implements Write
///
/// # Returns
///
/// A `DownloadResult` containing download statistics
///
/// # Errors
///
/// Returns an error if the download fails
pub async fn download_to_writer<W>(
    node: &StorageNode,
    cid: &str,
    writer: W,
) -> Result<DownloadResult>
where
    W: Write + Send + 'static,
{
    let options = DownloadStreamOptions::new(cid).writer(writer);
    download_stream(node, cid, options).await
}
