use crate::error::{Result, StorageError};
use crate::ffi::{CallbackReturn, SendSafePtr};
use libc::{c_char, c_int, c_void, size_t};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

static LIBSTORAGE_MUTEX: Mutex<()> = Mutex::new(());

static CALLBACK_REGISTRY: LazyLock<Mutex<HashMap<u64, Arc<CallbackContext>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_CALLBACK_ID: LazyLock<Mutex<u64>> = LazyLock::new(|| Mutex::new(1));

pub struct CallbackContext {
    /// The reply as bytes: a text for most calls, the chunk data for download_chunk
    result: Mutex<Option<Result<Vec<u8>>>>,
    waker: Mutex<Option<Waker>>,
    /// The node context that the create call gives, see c_create_callback
    created_ctx: Mutex<*mut c_void>,
    completed: Mutex<bool>,
    id: u64,
}

impl Default for CallbackContext {
    fn default() -> Self {
        Self::new()
    }
}

impl CallbackContext {
    pub fn new() -> Self {
        let id = {
            let mut next_id = NEXT_CALLBACK_ID
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let id = *next_id;
            *next_id += 1;
            id
        };
        Self {
            result: Mutex::new(None),
            waker: Mutex::new(None),
            created_ctx: Mutex::new(std::ptr::null_mut()),
            completed: Mutex::new(false),
            id,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap() = Some(waker);
    }

    /// Returns the reply as a text. A reply that is not valid UTF-8 gives an empty text.
    pub fn get_result(&self) -> Option<Result<String>> {
        match &*self.result.lock().unwrap() {
            Some(Ok(bytes)) => Some(Ok(String::from_utf8(bytes.clone()).unwrap_or_default())),
            Some(Err(e)) => Some(Err(e.clone())),
            None => None,
        }
    }

    /// Returns the reply as bytes
    pub fn get_bytes_result(&self) -> Option<Result<Vec<u8>>> {
        match &*self.result.lock().unwrap() {
            Some(Ok(bytes)) => Some(Ok(bytes.clone())),
            Some(Err(e)) => Some(Err(e.clone())),
            None => None,
        }
    }

    /// Returns the node context that the create call gave, or null
    pub fn created_ctx(&self) -> *mut c_void {
        *self.created_ctx.lock().unwrap()
    }

    /// Handles a callback from the C library
    ///
    /// # Safety
    ///
    /// The `msg` pointer must be either:
    /// - A valid pointer to `len` bytes
    /// - A null pointer (which will be handled appropriately)
    ///
    /// The memory pointed to by `msg` must remain valid for the duration of this call.
    pub unsafe fn handle_callback(&self, ret: i32, msg: *const c_char, len: size_t) {
        match CallbackReturn::from(ret) {
            CallbackReturn::Ok => {
                let message = unsafe {
                    if msg.is_null() {
                        Vec::new()
                    } else {
                        std::slice::from_raw_parts(msg as *const u8, len).to_vec()
                    }
                };

                *self.result.lock().unwrap() = Some(Ok(message));
                *self.completed.lock().unwrap() = true;

                if let Some(waker) = self.waker.lock().unwrap().take() {
                    waker.wake();
                }
            }
            CallbackReturn::Error => {
                let message = unsafe {
                    if msg.is_null() {
                        "Unknown error".to_string()
                    } else {
                        let bytes = std::slice::from_raw_parts(msg as *const u8, len).to_vec();
                        String::from_utf8(bytes)
                            .unwrap_or_else(|_| "Invalid UTF-8 in error message".to_string())
                    }
                };

                *self.result.lock().unwrap() = Some(Err(StorageError::library_error(message)));
                *self.completed.lock().unwrap() = true;

                if let Some(waker) = self.waker.lock().unwrap().take() {
                    waker.wake();
                }
            }
        }
    }
}

impl Drop for CallbackContext {
    fn drop(&mut self) {
        if let Ok(mut registry) = CALLBACK_REGISTRY.lock() {
            registry.remove(&self.id);
        } else if let Err(poisoned) = CALLBACK_REGISTRY.lock() {
            let mut registry = poisoned.into_inner();
            registry.remove(&self.id);
        }
    }
}

unsafe impl Send for CallbackContext {}
unsafe impl Sync for CallbackContext {}

pub struct CallbackFuture {
    pub(crate) context: Arc<CallbackContext>,
}

impl Default for CallbackFuture {
    fn default() -> Self {
        Self::new()
    }
}

impl CallbackFuture {
    pub fn new() -> Self {
        let context = Arc::new(CallbackContext::new());

        {
            let mut registry = CALLBACK_REGISTRY
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry.insert(context.id(), context.clone());
        }

        Self { context }
    }

    pub fn context_ptr(&self) -> SendSafePtr<c_void> {
        unsafe { SendSafePtr::new(self.context.id() as *mut c_void) }
    }

    pub fn context_id(&self) -> u64 {
        self.context.id()
    }

    /// Wait for the callback to complete with a timeout (async)
    ///
    /// This method provides a timeout wrapper around the Future implementation.
    /// If the callback does not complete within the specified duration, a timeout error is returned.
    ///
    /// # Arguments
    ///
    /// * `duration` - The maximum time to wait for the callback to complete
    ///
    /// # Example
    ///
    /// ```no_run
    /// use storage_bindings::callback::CallbackFuture;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let future = CallbackFuture::new();
    ///     let result = future.wait_with_timeout(Duration::from_secs(30)).await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn wait_with_timeout(self, duration: Duration) -> Result<String> {
        tokio::time::timeout(duration, self)
            .await
            .map_err(|_| StorageError::timeout("callback operation"))?
    }
}

impl std::future::Future for CallbackFuture {
    type Output = Result<String>;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.context.set_waker(cx.waker().clone());

        if let Some(result) = self.context.get_result() {
            Poll::Ready(result)
        } else {
            Poll::Pending
        }
    }
}

unsafe impl Send for CallbackFuture {}
unsafe impl Sync for CallbackFuture {}

pub fn with_libstorage_lock<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    let _lock = LIBSTORAGE_MUTEX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f()
}

/// C callback function that is called from the libstorage library
///
/// # Safety
///
/// The `msg` pointer must be either:
/// - A valid pointer to a byte array of length `len`
/// - A null pointer (which will be handled appropriately)
///
/// The `resp` pointer must be either:
/// - A valid pointer to a u64 callback ID that was previously registered
/// - A null pointer (which will cause the function to return early)
///
/// The memory pointed to by `msg` and `resp` must remain valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn c_callback(
    ret: c_int,
    msg: *const c_char,
    len: size_t,
    resp: *mut c_void,
) {
    if resp.is_null() {
        return;
    }

    let callback_id = resp as u64;

    let context = {
        if let Ok(registry) = CALLBACK_REGISTRY.lock() {
            registry.get(&callback_id).cloned()
        } else if let Err(poisoned) = CALLBACK_REGISTRY.lock() {
            let registry = poisoned.into_inner();
            registry.get(&callback_id).cloned()
        } else {
            None
        }
    };

    if let Some(context) = context {
        unsafe {
            context.handle_callback(ret, msg, len);
        }
    }
}

/// C callback function that the C bridge calls when the create call succeeds,
/// with the context of the new node, see src/ffi/bridge.c
///
/// # Safety
///
/// The `resp` pointer must be either:
/// - A u64 callback ID that was previously registered
/// - A null pointer (which will cause the function to return early)
#[no_mangle]
pub unsafe extern "C" fn c_create_callback(ctx: *mut c_void, resp: *mut c_void) {
    if resp.is_null() {
        return;
    }

    let callback_id = resp as u64;

    let context = CALLBACK_REGISTRY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&callback_id)
        .cloned();

    if let Some(context) = context {
        *context.created_ctx.lock().unwrap() = ctx;
        unsafe {
            context.handle_callback(CallbackReturn::Ok as i32, std::ptr::null(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_callback_context_creation() {
        let context = CallbackContext::new();
        assert!(context.get_result().is_none());
    }

    #[test]
    fn test_callback_context_success() {
        let context = CallbackContext::new();
        unsafe {
            context.handle_callback(0, std::ptr::null_mut(), 0);
        }
        let result = context.get_result().unwrap();
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "");
    }

    #[test]
    fn test_callback_context_error() {
        let context = CallbackContext::new();
        unsafe {
            context.handle_callback(1, std::ptr::null_mut(), 0);
        }
        let result = context.get_result().unwrap();
        assert!(result.is_err());

        match result {
            Err(StorageError::LibraryError { message, .. }) => {
                assert_eq!(message, "Unknown error");
            }
            other => {
                assert!(
                    matches!(other, Err(StorageError::LibraryError { .. })),
                    "Expected LibraryError with message 'Unknown error', got: {:?}",
                    other
                );
            }
        }
    }

    #[test]
    fn test_callback_context_binary_reply() {
        let context = CallbackContext::new();
        let test_data = b"chunk\0data";
        unsafe {
            context.handle_callback(0, test_data.as_ptr() as *const c_char, test_data.len());
        }

        let result = context.get_bytes_result().unwrap();
        assert_eq!(result.unwrap(), test_data.to_vec());
    }

    #[test]
    fn test_callback_future_creation() {
        let future = CallbackFuture::new();
        let ptr = future.context_ptr();
        assert!(!ptr.is_null());
    }

    #[test]
    fn test_c_create_callback_keeps_the_context() {
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();
        let mut node_ctx = 0u8;
        let node_ctx_ptr = &mut node_ctx as *mut u8 as *mut c_void;

        unsafe {
            c_create_callback(node_ctx_ptr, context_ptr.as_ptr());
        }

        assert_eq!(future.context.created_ctx(), node_ctx_ptr);
        assert!(future.context.get_result().unwrap().is_ok());
    }

    #[tokio::test]
    async fn test_callback_future_success() {
        let future = CallbackFuture::new();
        unsafe {
            future.context.handle_callback(0, std::ptr::null_mut(), 0);
        }
        let result = future.await;
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "");
    }

    #[tokio::test]
    async fn test_callback_future_error() {
        let future = CallbackFuture::new();
        unsafe {
            future.context.handle_callback(1, std::ptr::null_mut(), 0);
        }
        let result = future.await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_callback_wait_success() {
        let future = CallbackFuture::new();
        unsafe {
            future.context.handle_callback(0, std::ptr::null_mut(), 0);
        }
        let result = future.await;
        assert!(result.is_ok());
    }

    #[test]
    fn test_c_callback_null_context() {
        unsafe {
            c_callback(0, std::ptr::null_mut(), 0, std::ptr::null_mut());
        }
    }

    #[test]
    fn test_c_callback_with_valid_context() {
        let future = CallbackFuture::new();
        let context_ptr = future.context_ptr();

        unsafe {
            c_callback(0, std::ptr::null_mut(), 0, context_ptr.as_ptr());
        }

        let result = future.context.get_result();
        assert!(result.is_some());
        assert!(result.unwrap().is_ok());
    }
}
