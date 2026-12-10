use crate::callback::{with_libstorage_lock, CallbackFuture};
use crate::error::{Result, StorageError};
use crate::events::NodeEvents;
use crate::ffi::{
    bridge_create, bridge_destroy, bridge_get_metrics, bridge_peer_id, bridge_repo, bridge_spr,
    bridge_start, bridge_stop, c_str_to_string, storage_revision, storage_version,
    string_to_c_string, SendSafePtr,
};
use crate::node::config::StorageConfig;
use libc::c_void;
use std::ptr;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct StorageNode {
    inner: Arc<Mutex<StorageNodeInner>>,
}

struct StorageNodeInner {
    ctx: *mut c_void,
    started: bool,
    /// The node calls it on every event until the context is destroyed
    events: Arc<NodeEvents>,
}

unsafe impl Send for StorageNodeInner {}
unsafe impl Sync for StorageNodeInner {}

unsafe impl Send for StorageNode {}
unsafe impl Sync for StorageNode {}

impl StorageNode {
    /// Create a new Storage node
    ///
    /// # Example
    ///
    /// ```no_run
    /// use storage_bindings::{LogLevel, StorageConfig, StorageNode};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let config = StorageConfig::new()
    ///         .log_level(LogLevel::Info)
    ///         .data_dir("./storage");
    ///
    ///     let node = StorageNode::new(config).await?;
    ///     node.start().await?;
    ///
    ///     let peer_id = node.peer_id().await?;
    ///     println!("Peer ID: {}", peer_id);
    ///
    ///     node.stop().await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn new(config: StorageConfig) -> Result<Self> {
        let json_config = config.to_json()?;

        // Use a blocking task to avoid capturing the CallbackFuture in the async block
        let node_ctx_ptr = tokio::task::spawn_blocking(move || {
            // Create the CallbackFuture inside the blocking task
            let future = CallbackFuture::new();
            let context = future.context.clone();
            let context_id = future.context_id();

            // Call bridge_create inside the lock, using the context ID.
            // The callback fires even when the call fails, so we always wait for it.
            with_libstorage_lock(|| {
                let c_json_config = string_to_c_string(&json_config);

                unsafe {
                    bridge_create(c_json_config.as_ptr(), context_id as *mut c_void);
                }

                // c_json_config is automatically freed when it goes out of scope here
            });

            // Wait for the callback to complete
            let rt = tokio::runtime::Handle::current();
            rt.block_on(future)?;

            // The callback gives the context of the new node
            let node_ctx = context.created_ctx();
            if node_ctx.is_null() {
                return Err(StorageError::node_error("new", "Failed to create node"));
            }

            // Wrap the raw pointer in SendSafePtr to make it Send
            let node_ctx_ptr = unsafe { SendSafePtr::new(node_ctx) };

            Ok::<SendSafePtr<c_void>, StorageError>(node_ctx_ptr)
        })
        .await
        .map_err(|e| StorageError::node_error("new", format!("Blocking task failed: {}", e)))??;

        // Extract the raw pointer from SendSafePtr
        let node_ctx = unsafe { node_ctx_ptr.as_ptr() };

        let events = Arc::new(NodeEvents::new());
        if let Err(e) = unsafe { events.listen(node_ctx) } {
            if unsafe { bridge_destroy(node_ctx) } != 0 {
                // The node can still call the events: keep them alive
                std::mem::forget(events);
            }

            return Err(e);
        }

        Ok(StorageNode {
            inner: Arc::new(Mutex::new(StorageNodeInner {
                ctx: node_ctx,
                started: false,
                events,
            })),
        })
    }

    /// Start the Storage node
    ///
    /// # Errors
    ///
    /// Returns an error if the node is already started.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use storage_bindings::{LogLevel, StorageConfig, StorageNode};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let config = StorageConfig::new()
    ///         .log_level(LogLevel::Info)
    ///         .data_dir("./storage");
    ///
    ///     let node = StorageNode::new(config).await?;
    ///     node.start().await?;
    ///
    ///     let peer_id = node.peer_id().await?;
    ///     println!("Peer ID: {}", peer_id);
    ///
    ///     node.stop().await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn start(&self) -> Result<()> {
        let node = self.clone();

        {
            let inner = node.inner.lock().unwrap();
            if inner.started {
                return Err(StorageError::node_error("start", "Node is already started"));
            }
        }

        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = node.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_start(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error("start", "Failed to start node"));
        }

        let _result = future.await?;

        {
            let mut inner = node.inner.lock().unwrap();
            inner.started = true;
        }

        Ok(())
    }

    pub async fn start_async(&self) -> Result<()> {
        self.start().await
    }

    /// Stop the Storage node
    ///
    /// A stopped node cannot start again: destroy it and create a new one.
    ///
    /// # Errors
    ///
    /// Returns an error if the node is not started.
    pub async fn stop(&self) -> Result<()> {
        let node = self.clone();

        {
            let inner = node.inner.lock().unwrap();
            if !inner.started {
                return Err(StorageError::node_error("stop", "Node is not started"));
            }
        }

        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = node.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_stop(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error("stop", "Failed to stop node"));
        }

        let _result = future.await?;

        {
            let mut inner = node.inner.lock().unwrap();
            inner.started = false;
        }

        Ok(())
    }

    pub async fn stop_async(&self) -> Result<()> {
        self.stop().await
    }

    /// Destroy the Storage node
    ///
    /// This method closes the node and releases all resources. The node must be
    /// stopped before it can be destroyed.
    /// A destroyed node cannot be used again, even when this method returns an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the node is still started or if there are multiple
    /// references to the node.
    pub async fn destroy(self) -> Result<()> {
        if Arc::strong_count(&self.inner) != 1 {
            return Err(StorageError::node_error(
                "destroy",
                "Cannot destroy: multiple references exist",
            ));
        }

        {
            let inner = self.inner.lock().unwrap();
            if inner.started {
                return Err(StorageError::node_error("destroy", "Node is still started"));
            }
        }

        let ctx = {
            let inner = self.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        // bridge_destroy is synchronous: it closes the node and frees the context,
        // even when it fails.
        let result = unsafe { bridge_destroy(ctx) };

        // Null the context before reporting the failure, so Drop does not free it again.
        {
            let mut inner = self.inner.lock().unwrap();
            inner.ctx = ptr::null_mut();

            if result != 0 {
                // The node can still call the events: keep them alive
                std::mem::forget(inner.events.clone());
            }
        }

        if result != 0 {
            return Err(StorageError::node_error(
                "destroy",
                "Failed to destroy node",
            ));
        }

        Ok(())
    }

    pub async fn destroy_async(self) -> Result<()> {
        self.destroy().await
    }

    /// Get the version of the Storage node
    ///
    /// # Example
    ///
    /// ```no_run
    /// use storage_bindings::{LogLevel, StorageConfig, StorageNode};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let config = StorageConfig::new()
    ///         .log_level(LogLevel::Info)
    ///         .data_dir("./storage");
    ///
    ///     let node = StorageNode::new(config).await?;
    ///     node.start().await?;
    ///
    ///     let version = node.version().await?;
    ///     println!("Version: {}", version);
    ///
    ///     node.stop().await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn version(&self) -> Result<String> {
        // storage_version is synchronous and returns a thread-local buffer that the
        // next call on the same thread overwrites, so we copy it at once.
        let version = with_libstorage_lock(|| unsafe {
            let c_ptr = storage_version();
            if c_ptr.is_null() {
                return Err(StorageError::node_error("version", "Failed to get version"));
            }

            Ok(c_str_to_string(c_ptr))
        })?;

        version.map_err(|e| StorageError::node_error("version", format!("Invalid UTF-8: {}", e)))
    }

    /// Get the revision of the Storage node
    pub async fn revision(&self) -> Result<String> {
        // storage_revision is synchronous and returns a thread-local buffer that the
        // next call on the same thread overwrites, so we copy it at once.
        let revision = with_libstorage_lock(|| unsafe {
            let c_ptr = storage_revision();
            if c_ptr.is_null() {
                return Err(StorageError::node_error(
                    "revision",
                    "Failed to get revision",
                ));
            }

            Ok(c_str_to_string(c_ptr))
        })?;

        revision.map_err(|e| StorageError::node_error("revision", format!("Invalid UTF-8: {}", e)))
    }

    /// Get the repository path of the Storage node
    pub async fn repo(&self) -> Result<String> {
        let node = self.clone();
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = node.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_repo(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error("repo", "Failed to get repo path"));
        }

        future.await
    }

    /// Get the SPR (Storage Provider Record) of the Storage node
    pub async fn spr(&self) -> Result<String> {
        let node = self.clone();
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = node.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_spr(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error("spr", "Failed to get SPR"));
        }

        future.await
    }

    /// Get the peer ID of the Storage node
    ///
    /// # Example
    ///
    /// ```no_run
    /// use storage_bindings::{LogLevel, StorageConfig, StorageNode};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let config = StorageConfig::new()
    ///         .log_level(LogLevel::Info)
    ///         .data_dir("./storage");
    ///
    ///     let node = StorageNode::new(config).await?;
    ///     node.start().await?;
    ///
    ///     let peer_id = node.peer_id().await?;
    ///     println!("Peer ID: {}", peer_id);
    ///
    ///     node.stop().await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn peer_id(&self) -> Result<String> {
        let node = self.clone();
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = node.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_peer_id(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error("peer_id", "Failed to get peer ID"));
        }

        future.await
    }

    /// Get the node metrics in the Logos openmetrics-compatible format
    /// (https://github.com/logos-co/openmetrics-module).
    pub async fn get_metrics(&self) -> Result<String> {
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        let ctx = {
            let inner = self.inner.lock().unwrap();
            inner.ctx as *mut _
        };

        let result = unsafe { bridge_get_metrics(ctx, context_ptr.as_ptr()) };

        if result != 0 {
            return Err(StorageError::node_error(
                "get_metrics",
                "Failed to get metrics",
            ));
        }

        future.await
    }

    pub fn is_started(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.started
    }

    #[allow(dead_code)]
    pub(crate) fn ctx(&self) -> *mut c_void {
        let inner = self.inner.lock().unwrap();
        inner.ctx
    }

    pub(crate) fn events(&self) -> Arc<NodeEvents> {
        let inner = self.inner.lock().unwrap();
        inner.events.clone()
    }

    pub(crate) fn with_ctx<F, R>(&self, f: F) -> R
    where
        F: FnOnce(*mut c_void) -> R,
    {
        let inner = self.inner.lock().unwrap();
        f(inner.ctx)
    }

    pub(crate) fn with_ctx_locked<F, R>(&self, f: F) -> R
    where
        F: FnOnce(*mut c_void) -> R,
    {
        with_libstorage_lock(|| {
            let inner = self.inner.lock().unwrap();
            f(inner.ctx)
        })
    }
}

impl Drop for StorageNode {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            let mut inner = self.inner.lock().unwrap();

            // Destroy the node: bridge_destroy stops and closes it first
            if !inner.ctx.is_null() {
                let result = unsafe { bridge_destroy(inner.ctx as *mut _) };
                if result != 0 {
                    // The node can still call the events: keep them alive
                    std::mem::forget(inner.events.clone());
                }
                inner.ctx = ptr::null_mut();
                inner.started = false;
            }
        }
    }
}
