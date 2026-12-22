//! Integration tests for the names API.

use storage_bindings::{
    name_is_key, name_list, name_publish, name_refresh, name_resolve, name_resolve_key,
    name_stop_publishing, upload_chunk, upload_finalize, upload_init, PublishedName, StorageConfig,
    StorageNode, UploadOptions,
};
use tempfile::{tempdir, TempDir};

// A name record signed with a throwaway key. It expires in 100 years.
// It comes from tests/cbindings/refresh_record.h in Logos Storage Nim.
const REFRESH_NAME_KEY: &str = "zE2PfUh7A1Zr2sF1VbvfCR6yDoqjqyMvG45k2J7t7Mox6J18soFm";
const REFRESH_RECORD: &str =
    "CiUIAhIhAroQyCU4-gAT2oqn7BbRQVm6m--2-YNWlIid3qrqsebGEgOFmgMaYaVndmVyc2lvbgFlbGFiZWxncmVmcmVzaGNjaWRYJgGBmgMSIO8-e1YFCmbdPL52jdlUvYYsiJjPfnXDtqvBJDSAvLwNZnNlcW51bQFqZXhwaXJhdGlvbsEbAAAAAScFTsgqRjBEAiB4tZDYW7BaT3YfC584JqBBM22e_GkWAba4Lh7novhvYAIgYm9-qYV8YwQ-YYiTtwFGVQFeov5sFLomH0qaAiZXP3o";

/// Without bootstrap peers, libstorage only allows an external IP.
fn base_config(dir: &std::path::Path) -> StorageConfig {
    StorageConfig::new()
        .data_dir(dir.join("storage_data"))
        .nat("extip:127.0.0.1")
}

async fn new_node(dir: &std::path::Path) -> Result<StorageNode, Box<dyn std::error::Error>> {
    let node = StorageNode::new(base_config(dir)).await?;
    node.start().await?;
    Ok(node)
}

/// Node 2 bootstraps on node 1, so they share the DHT.
async fn two_nodes(
    temp_dir: &TempDir,
) -> Result<(StorageNode, StorageNode), Box<dyn std::error::Error>> {
    let node1 = new_node(&temp_dir.path().join("node1")).await?;
    let spr = node1.spr().await?;

    let node2_dir = temp_dir.path().join("node2");
    let node2_config = base_config(&node2_dir).add_bootstrap_node(spr);
    let node2 = StorageNode::new(node2_config).await?;
    node2.start().await?;

    Ok((node1, node2))
}

async fn upload(node: &StorageNode) -> Result<String, Box<dyn std::error::Error>> {
    let session_id = upload_init(node, &UploadOptions::new().filepath("hello.txt")).await?;
    upload_chunk(node, &session_id, b"Hello World!".to_vec()).await?;
    Ok(upload_finalize(node, &session_id).await?)
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_publish() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let node = new_node(temp_dir.path()).await?;

    let cid = upload(&node).await?;

    let name_key = name_publish(&node, "hello", &cid, 0).await?;

    assert!(
        name_is_key(&node, &name_key).await?,
        "{} should be a name key",
        name_key
    );

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_is_key_with_dataset_cid() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let node = new_node(temp_dir.path()).await?;

    let cid = upload(&node).await?;

    assert!(
        !name_is_key(&node, &cid).await?,
        "a dataset cid should not be a name key"
    );

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_stop_publishing() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let node = new_node(temp_dir.path()).await?;

    let cid = upload(&node).await?;
    name_publish(&node, "hello", &cid, 0).await?;

    name_stop_publishing(&node, "hello").await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_resolve() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let (node1, node2) = two_nodes(&temp_dir).await?;

    let cid = upload(&node1).await?;
    let name_key = name_publish(&node1, "hello", &cid, 0).await?;

    assert_eq!(name_resolve(&node2, &name_key).await?, cid);

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_resolve_key() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let (node1, node2) = two_nodes(&temp_dir).await?;

    let cid = upload(&node1).await?;
    name_publish(&node1, "hello", &cid, 0).await?;

    let peer_id = node1.peer_id().await?;

    assert_eq!(name_resolve_key(&node2, &peer_id, "hello").await?, cid);

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_list() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let node = new_node(temp_dir.path()).await?;

    let cid = upload(&node).await?;
    let name_key = name_publish(&node, "hello", &cid, 0).await?;

    let expected = vec![PublishedName {
        label: "hello".to_string(),
        cid,
        name_key,
    }];
    assert_eq!(name_list(&node).await?, expected);

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_refresh() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let (_node1, node2) = two_nodes(&temp_dir).await?;

    name_refresh(&node2, REFRESH_NAME_KEY, REFRESH_RECORD).await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_name_refresh_with_another_name_key() -> Result<(), Box<dyn std::error::Error>> {
    let _ = env_logger::try_init();
    let temp_dir = tempdir()?;
    let (node1, node2) = two_nodes(&temp_dir).await?;

    let cid = upload(&node1).await?;
    let name_key = name_publish(&node1, "hello", &cid, 0).await?;

    assert!(
        name_refresh(&node2, &name_key, REFRESH_RECORD)
            .await
            .is_err(),
        "a record signed for another name key should be refused"
    );

    Ok(())
}
