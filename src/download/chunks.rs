//! Chunk download operations for Storage
//!
//! This module provides functionality for downloading individual chunks of data
//! from the Storage network. Chunks are the basic unit of data transfer
//! and can be downloaded individually or as part of a larger download.

use crate::callback::{with_libstorage_lock, CallbackFuture};
use crate::error::{Result, StorageError};
use crate::ffi::{bridge_download_chunk, string_to_c_string};
use crate::node::lifecycle::StorageNode;

/// Download a single chunk of data
///
/// Downloads a single chunk of data for the specified content ID (CID).
/// This is useful for downloading specific parts of content or for
/// implementing custom download strategies.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cid` - The content ID of the chunk to download
///
/// # Returns
///
/// The chunk data as a vector of bytes, empty at the end of the content
///
/// # Errors
///
/// Returns an error if:
/// - The CID is empty
/// - The chunk download fails
pub async fn download_chunk(node: &StorageNode, cid: &str) -> Result<Vec<u8>> {
    if cid.is_empty() {
        return Err(StorageError::invalid_parameter(
            "cid",
            "CID cannot be empty",
        ));
    }

    let future = CallbackFuture::new();
    let context = future.context.clone();
    let context_ptr = future.context_ptr();

    let result = with_libstorage_lock(|| unsafe {
        let ctx = node.ctx();
        let c_cid = string_to_c_string(cid);

        bridge_download_chunk(ctx as *mut _, c_cid.as_ptr(), context_ptr.as_ptr())
    });

    if result != 0 {
        return Err(StorageError::download_error("Failed to download chunk"));
    }

    future.await?;

    // The reply is the chunk as bytes
    context
        .get_bytes_result()
        .unwrap_or_else(|| Err(StorageError::download_error("No reply for the chunk")))
}

/// Download multiple chunks in parallel
///
/// Downloads multiple chunks concurrently for better performance.
/// This is useful when you need to download multiple parts of content
/// or when implementing parallel download strategies.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cids` - A vector of content IDs to download
///
/// # Returns
///
/// A vector of chunk data in the same order as the input CIDs
///
/// # Errors
///
/// Returns an error if any chunk download fails
pub async fn download_chunks(node: &StorageNode, cids: Vec<String>) -> Result<Vec<Vec<u8>>> {
    let node = node.clone();

    let futures: Vec<_> = cids
        .into_iter()
        .enumerate()
        .map(|(index, cid)| {
            let node = node.clone();
            async move { download_chunk(&node, &cid).await.map_err(|e| (index, e)) }
        })
        .collect();

    let results = futures::future::join_all(futures).await;

    let mut chunks = Vec::with_capacity(results.len());
    for result in results {
        match result {
            Ok(chunk) => chunks.push(chunk),
            Err((index, e)) => {
                return Err(StorageError::download_error(format!(
                    "Failed to download chunk {}: {}",
                    index, e
                )));
            }
        }
    }

    Ok(chunks)
}

/// Download a chunk with progress callback
///
/// Downloads a single chunk and calls the provided progress callback
/// with the downloaded data. This is useful for streaming large chunks
/// or implementing custom progress tracking.
///
/// # Arguments
///
/// * `node` - The Storage node to use for the download
/// * `cid` - The content ID of the chunk to download
/// * `progress_callback` - Callback function called with chunk data
///
/// # Returns
///
/// Ok(()) if the chunk was downloaded successfully
///
/// # Errors
///
/// Returns an error if:
/// - The CID is empty
/// - The chunk download fails
pub async fn download_chunk_with_progress<F>(
    node: &StorageNode,
    cid: &str,
    progress_callback: F,
) -> Result<()>
where
    F: Fn(&[u8]) + Send + Sync + 'static,
{
    if cid.is_empty() {
        return Err(StorageError::invalid_parameter(
            "cid",
            "CID cannot be empty",
        ));
    }

    let chunk = download_chunk(node, cid).await?;

    if !chunk.is_empty() {
        progress_callback(&chunk);
    }

    Ok(())
}
