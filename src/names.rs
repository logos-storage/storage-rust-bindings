//! Name operations for Storage
//!
//! A name record points a label to a dataset CID. The node signs it with its
//! key and advertises it in the DHT. Other nodes read it with the name key.
//!
//! ## Core Functions
//!
//! - [`name_publish()`] - Publish a name record for a label
//! - [`name_stop_publishing()`] - Stop advertising the name record of a label
//! - [`name_list()`] - List the names the node publishes
//! - [`name_refresh()`] - Advertise a signed name record
//! - [`name_resolve()`] - Read the CID of a name key
//! - [`name_is_key()`] - Check if a string is a name key
//! - [`name_resolve_key()`] - Read the CID that a peer publishes for a label

use crate::callback::{with_libstorage_lock, CallbackFuture};
use crate::error::{Result, StorageError};
use crate::ffi::{
    bridge_name_is_key, bridge_name_list, bridge_name_publish, bridge_name_refresh,
    bridge_name_resolve, bridge_name_resolve_key, bridge_name_stop_publishing, string_to_c_string,
};
use crate::node::lifecycle::StorageNode;
use serde::{Deserialize, Serialize};

/// A name that the node publishes
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedName {
    /// The label given to `name_publish`
    pub label: String,
    /// The dataset CID the name points to
    pub cid: String,
    /// The key of the name in the DHT
    #[serde(rename = "nameKey")]
    pub name_key: String,
}

/// Signs a name record that points the label to the CID, stores it and
/// advertises it in the DHT. It returns the name key.
///
/// The label is a UTF-8 string of 1 to 256 bytes.
/// A seqnum of 0 means the current Unix time in seconds.
/// The call fails when seqnum is lower than the one of the stored name record,
/// or equal to it with another CID.
/// The call succeeds once the name record is stored, even if the DHT doesn't take it.
/// The node advertises the name record again every 4 hours and after a restart.
/// The name record expires after 8 hours.
pub async fn name_publish(
    node: &StorageNode,
    label: &str,
    cid: &str,
    seqnum: u64,
) -> Result<String> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_label = string_to_c_string(label);
    let c_cid = string_to_c_string(cid);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_publish(
                ctx as *mut _,
                c_label.as_ptr(),
                c_cid.as_ptr(),
                seqnum,
                context_ptr.as_ptr(),
            )
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_publish",
            "Failed to publish the name",
        ));
    }

    future.await
}

/// Deletes the stored name record of the label, so the node stops advertising it.
///
/// The name record stays in the DHT until it expires.
pub async fn name_stop_publishing(node: &StorageNode, label: &str) -> Result<()> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_label = string_to_c_string(label);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_stop_publishing(ctx as *mut _, c_label.as_ptr(), context_ptr.as_ptr())
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_stop_publishing",
            "Failed to stop publishing the name",
        ));
    }

    future.await?;

    Ok(())
}

/// Returns the names the node publishes.
pub async fn name_list(node: &StorageNode) -> Result<Vec<PublishedName>> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| bridge_name_list(ctx as *mut _, context_ptr.as_ptr()))
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_list",
            "Failed to list the names",
        ));
    }

    let names_json = future.await?;

    let names: Vec<PublishedName> = serde_json::from_str(&names_json)
        .map_err(|e| StorageError::library_error(format!("Failed to parse names: {}", e)))?;

    Ok(names)
}

/// Advertises a signed name record in the DHT.
///
/// The record is in base64url. It can be signed by another key than the node's key.
/// The node doesn't store the record, so it doesn't advertise it again.
/// The call fails when the record is not valid for the name key, when the node
/// holds a newer one, or when no peer of the DHT stores it.
pub async fn name_refresh(node: &StorageNode, name_key: &str, record: &str) -> Result<()> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_name_key = string_to_c_string(name_key);
    let c_record = string_to_c_string(record);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_refresh(
                ctx as *mut _,
                c_name_key.as_ptr(),
                c_record.as_ptr(),
                context_ptr.as_ptr(),
            )
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_refresh",
            "Failed to refresh the name",
        ));
    }

    future.await?;

    Ok(())
}

/// Reads the name record of the name key in the DHT and returns its CID.
///
/// It returns an empty string when the DHT doesn't have a name record.
pub async fn name_resolve(node: &StorageNode, name_key: &str) -> Result<String> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_name_key = string_to_c_string(name_key);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_resolve(ctx as *mut _, c_name_key.as_ptr(), context_ptr.as_ptr())
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_resolve",
            "Failed to resolve the name",
        ));
    }

    future.await
}

/// Reports whether the string is a name key.
///
/// It doesn't use the DHT. A dataset CID is not a name key.
pub async fn name_is_key(node: &StorageNode, name_key: &str) -> Result<bool> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_name_key = string_to_c_string(name_key);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_is_key(ctx as *mut _, c_name_key.as_ptr(), context_ptr.as_ptr())
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_is_key",
            "Failed to check the name key",
        ));
    }

    let is_key_str = future.await?;

    let is_key = is_key_str.parse::<bool>().map_err(|e| {
        StorageError::library_error(format!("Failed to parse name_is_key result: {}", e))
    })?;

    Ok(is_key)
}

/// Returns the CID that the peer publishes for the label.
///
/// It returns an empty string when the DHT doesn't have a name record.
pub async fn name_resolve_key(node: &StorageNode, peer_id: &str, label: &str) -> Result<String> {
    let future = CallbackFuture::new();
    let context_ptr = future.context_ptr();

    let c_peer_id = string_to_c_string(peer_id);
    let c_label = string_to_c_string(label);

    let result = with_libstorage_lock(|| unsafe {
        node.with_ctx(|ctx| {
            bridge_name_resolve_key(
                ctx as *mut _,
                c_peer_id.as_ptr(),
                c_label.as_ptr(),
                context_ptr.as_ptr(),
            )
        })
    });

    if result != 0 {
        return Err(StorageError::storage_operation_error(
            "name_resolve_key",
            "Failed to resolve the name of the peer",
        ));
    }

    future.await
}
