//! Integration tests for download_stream with a writer.

use std::io::Write;
use std::sync::{Arc, Mutex};
use storage_bindings::{
    download_stream, upload_chunk, upload_finalize, upload_init, DownloadStreamOptions,
    StorageConfig, StorageNode, UploadOptions,
};
use tempfile::tempdir;

/// Without bootstrap peers, libstorage only allows an external IP.
fn base_config(dir: &std::path::Path) -> StorageConfig {
    StorageConfig::new()
        .data_dir(dir.join("storage_data"))
        .nat("extip:127.0.0.1")
}

async fn upload(node: &StorageNode) -> Result<String, Box<dyn std::error::Error>> {
    let session_id = upload_init(node, &UploadOptions::new().filepath("hello.txt")).await?;
    upload_chunk(node, &session_id, b"Hello World!".to_vec()).await?;
    Ok(upload_finalize(node, &session_id).await?)
}

/// Keeps what it gets, so the test can read it after the download
#[derive(Clone)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Fails on every write
struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the writer is broken"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_download_stream_to_writer() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;

    let node = StorageNode::new(base_config(temp_dir.path())).await?;
    node.start().await?;

    let cid = upload(&node).await?;

    let buffer = SharedBuffer(Arc::new(Mutex::new(Vec::new())));
    let options = DownloadStreamOptions::new(&cid).writer(buffer.clone());
    let result = download_stream(&node, &cid, options).await?;

    assert_eq!(*buffer.0.lock().unwrap(), b"Hello World!".to_vec());
    assert_eq!(result.size, 12);

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_download_stream_writer_error() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;

    let node = StorageNode::new(base_config(temp_dir.path())).await?;
    node.start().await?;

    let cid = upload(&node).await?;

    let options = DownloadStreamOptions::new(&cid).writer(FailingWriter);
    let err = download_stream(&node, &cid, options)
        .await
        .expect_err("a writer error should fail the download");

    assert!(
        err.to_string().contains("the writer is broken"),
        "unexpected error: {}",
        err
    );

    Ok(())
}
