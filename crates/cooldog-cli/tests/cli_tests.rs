use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use clap::Parser;
use cooldog_cli::notify::external_write_event_name;
use cooldog_cli::{run_cli, Cli};
use cooldog_server::auth::OidcVerifier;
use cooldog_server::config::{EmbeddingBackend, SecretBundle, ServerConfig, StorageBackend};
use cooldog_server::drive::memory::MemoryDriveStorage;
use cooldog_server::embedding::mock::MockEmbeddingClient;
use cooldog_server::repository::memory::MemoryRepository;
use cooldog_server::routes::{build_router, AppState};
use core_rs::CoolDogStore;
use serde_json::Value;
use tempfile::TempDir;

#[test]
fn external_write_event_name_is_deterministic() {
    let a = external_write_event_name(Path::new(r"C:\Users\Alice\AppData\Roaming\com.cooldog.flomo"));
    let b = external_write_event_name(Path::new(
        r"\\?\c:/users/alice/appdata/roaming/com.cooldog.flomo\",
    ));
    let c = external_write_event_name(Path::new(r"C:\Users\Bob\AppData\Roaming\com.cooldog.flomo"));
    assert!(a.starts_with("Local\\CoolDogFlomo.ExternalWrite."));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn cli_enforces_append_only_security_boundary() {
    assert!(Cli::try_parse_from(["cooldog", "delete", "01JF1234567890123456789012"]).is_err());
    assert!(Cli::try_parse_from(["cooldog", "purge", "01JF1234567890123456789012"]).is_err());
    assert!(Cli::try_parse_from(["cooldog", "edit", "01JF1234567890123456789012", "x"]).is_err());
    assert!(Cli::try_parse_from(["cooldog", "update", "01JF1234567890123456789012", "x"]).is_err());
}

#[tokio::test]
async fn cli_local_read_append_comment_and_offline_search() {
    let dir = TempDir::new().unwrap();
    let dir_str = dir.path().to_string_lossy().to_string();

    // 1. Add a memo with --json (default source = ai)
    let cli = Cli::parse_from([
        "cooldog",
        "--data-dir",
        &dir_str,
        "--json",
        "add",
        "构建本地知识检索 CLI #工作/AI",
        "--star",
    ]);
    let add_out = run_cli(cli).await.unwrap();
    let add_val: Value = serde_json::from_str(&add_out).unwrap();
    let memo_id = add_val["memo"]["id"].as_str().unwrap().to_string();
    assert_eq!(add_val["memo"]["source"], "ai");
    assert_eq!(add_val["memo"]["is_starred"], true);

    // 2. Append a comment (annotation) without mutating the parent card
    let cli = Cli::parse_from([
        "cooldog",
        "--data-dir",
        &dir_str,
        "--json",
        "comment",
        &memo_id,
        "补充：支持 WAL 并发读写与 JSON 输出",
    ]);
    let comment_out = run_cli(cli).await.unwrap();
    let comment_val: Value = serde_json::from_str(&comment_out).unwrap();
    assert_eq!(comment_val["memo"]["annotation_of"], memo_id);

    // 3. Show parent memo -> original content untouched, annotations populated
    let cli = Cli::parse_from(["cooldog", "--data-dir", &dir_str, "--json", "show", &memo_id]);
    let show_val: Value = serde_json::from_str(&run_cli(cli).await.unwrap()).unwrap();
    assert_eq!(show_val["content"], "构建本地知识检索 CLI #工作/AI");
    assert_eq!(show_val["annotations"].as_array().unwrap().len(), 1);

    // 4. Tags, List, Stats, Offline Search
    let tags_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from(["cooldog", "--data-dir", &dir_str, "--json", "tags"]))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(tags_val[0]["full_path"], "工作");

    let list_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from([
            "cooldog",
            "--data-dir",
            &dir_str,
            "--json",
            "list",
            "--tag",
            "工作/AI",
            "--starred",
        ]))
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(list_val.as_array().unwrap().len(), 1);

    let search_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from([
            "cooldog",
            "--data-dir",
            &dir_str,
            "--json",
            "search",
            "知识检索",
        ]))
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(search_val["semantic_used"], false);
    assert_eq!(search_val["hits"].as_array().unwrap().len(), 1);

    let stats_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from(["cooldog", "--data-dir", &dir_str, "--json", "stats"]))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(stats_val["total_memos"], 2);
    assert_eq!(stats_val["embedded_active_memos"], 0);

    // 5. Commenting on a soft-deleted memo must be rejected
    {
        let store = CoolDogStore::open(dir.path()).unwrap();
        store.soft_delete_memo(&memo_id).unwrap();
    }
    let err = run_cli(Cli::parse_from([
        "cooldog",
        "--data-dir",
        &dir_str,
        "comment",
        &memo_id,
        "不应成功",
    ]))
    .await
    .unwrap_err();
    assert!(err.contains("deleted") || err.contains("purged"));
}

#[tokio::test]
async fn cli_add_with_sync_and_hybrid_semantic_search() {
    let token = "cli-test-master-token";
    let repo = Arc::new(MemoryRepository::new());
    let drive = Arc::new(MemoryDriveStorage::new());
    let embedding = Arc::new(MockEmbeddingClient::new());
    let config = Arc::new(ServerConfig {
        port: 0,
        storage_backend: StorageBackend::Memory,
        gcp_project_id: "test-proj".into(),
        firestore_database: "(default)".into(),
        drive_root_folder: "CoolDogFlomo".into(),
        backup_retention_count: 2,
        trash_retention_days: 30,
        allow_unauthenticated_flush: true,
        vertex_ai_location: "us-central1".into(),
        vertex_ai_embedding_model: "gemini-embedding-001".into(),
        daily_embedding_limit: 500,
        embedding_backend: EmbeddingBackend::Mock,
        secrets: SecretBundle {
            master_api_token: token.into(),
            ..Default::default()
        },
    });
    let app = build_router(AppState {
        config,
        repo,
        drive,
        embedding,
        oidc: OidcVerifier::new(),
    });
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let dir = TempDir::new().unwrap();
    let dir_str = dir.path().to_string_lossy().to_string();

    // Add with --sync so server generates inline embedding and CLI persists it locally
    let add_out = run_cli(Cli::parse_from([
        "cooldog",
        "--data-dir",
        &dir_str,
        "--server-url",
        &base_url,
        "--token",
        token,
        "--json",
        "add",
        "意式浓缩与手冲咖啡风味对比 #咖啡",
        "--sync",
    ]))
    .await
    .unwrap();
    let add_val: Value = serde_json::from_str(&add_out).unwrap();
    assert_eq!(add_val["sync_report"]["pushed_mutations"], 1);

    // Stats should show 100% embedding coverage (1/1)
    let stats_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from(["cooldog", "--data-dir", &dir_str, "--json", "stats"]))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(stats_val["embedded_active_memos"], 1);
    assert_eq!(stats_val["embedding_coverage_pct"], 100.0);

    // Hybrid search with live /api/v1/embed/query
    let search_val: Value = serde_json::from_str(
        &run_cli(Cli::parse_from([
            "cooldog",
            "--data-dir",
            &dir_str,
            "--server-url",
            &base_url,
            "--token",
            token,
            "--json",
            "search",
            "手冲咖啡风味",
        ]))
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(search_val["semantic_used"], true);
    assert_eq!(search_val["hits"].as_array().unwrap().len(), 1);
}
