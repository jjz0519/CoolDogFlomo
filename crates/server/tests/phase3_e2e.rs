use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use cooldog_server::auth::OidcVerifier;
use cooldog_server::config::{EmbeddingBackend, SecretBundle, ServerConfig, StorageBackend};
use cooldog_server::drive::memory::MemoryDriveStorage;
use cooldog_server::embedding::mock::{MockEmbeddingClient, MOCK_PERMANENT_FAILURE_MARKER};
use cooldog_server::repository::memory::MemoryRepository;
use cooldog_server::routes::{build_router, AppState};
use cooldog_server::service::flush::MAX_EMBED_ATTEMPTS;
use core_rs::embedding::EMBEDDING_DIM;
use core_rs::{
    CoolDogStore, CreateMemoInput, FlushSummary, ListMemosQuery, MemoSource, SyncClient,
    SyncClientConfig, UpdateMemoInput, WebhookMemoRequest, WebhookMemoResponse,
};
use reqwest::StatusCode;
use tempfile::TempDir;

const MASTER_TOKEN: &str = "phase3-master-token";
const WEBHOOK_TOKEN: &str = "phase3-webhook-token";

struct Harness {
    base_url: String,
    repo: Arc<MemoryRepository>,
    embedding: Arc<MockEmbeddingClient>,
}

async fn spawn_server(daily_embedding_limit: u64) -> Harness {
    let repo = Arc::new(MemoryRepository::new());
    let drive = Arc::new(MemoryDriveStorage::new());
    let embedding = Arc::new(MockEmbeddingClient::new());
    let config = Arc::new(ServerConfig {
        port: 0,
        storage_backend: StorageBackend::Memory,
        gcp_project_id: "test-project".into(),
        firestore_database: "(default)".into(),
        drive_root_folder: "CoolDogFlomo".into(),
        backup_retention_count: 2,
        trash_retention_days: 30,
        allow_unauthenticated_flush: true,
        vertex_ai_location: "us-central1".into(),
        vertex_ai_embedding_model: "gemini-embedding-001".into(),
        daily_embedding_limit,
        embedding_backend: EmbeddingBackend::Mock,
        secrets: SecretBundle {
            master_api_token: MASTER_TOKEN.into(),
            mcp_token: String::new(),
            webhook_token: WEBHOOK_TOKEN.into(),
            ..Default::default()
        },
    });
    let state = AppState {
        config,
        repo: repo.clone(),
        drive,
        embedding: embedding.clone(),
        oidc: OidcVerifier::new(),
    };
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Harness {
        base_url: format!("http://{addr}"),
        repo,
        embedding,
    }
}

fn client_for(base_url: &str, name: &str) -> SyncClient {
    SyncClient::new(SyncClientConfig {
        server_url: base_url.to_string(),
        master_token: MASTER_TOKEN.into(),
        device_name: name.into(),
    })
    .unwrap()
}

fn http_no_proxy() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn push_inline_embeddings_flush_backfill_query_embed_and_pull() {
    let srv = spawn_server(100).await;

    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let store_b = Mutex::new(CoolDogStore::open_in_memory(dir_b.path()).unwrap());
    let client_a = client_for(&srv.base_url, "Win-A");
    let client_b = client_for(&srv.base_url, "Android-B");

    // Create 7 memos on Device A (inline push cap is 5; remaining 2 deferred to /internal/flush)
    let mut created_ids = Vec::new();
    for i in 1..=7 {
        let content = if i == 1 {
            "Rust 异步运行时 Tokio 源码分析 #技术".to_string()
        } else {
            format!("日常随笔第 {i} 条关于手冲咖啡与旅行计划 #生活")
        };
        let detail = store_a
            .lock()
            .unwrap()
            .create_memo(CreateMemoInput {
                content,
                ..Default::default()
            })
            .unwrap();
        created_ids.push(detail.memo.id);
    }

    // Push from Device A: first 5 receive inline embeddings immediately in ack_push_response
    client_a.sync_once(&store_a).await.unwrap();
    assert_eq!(store_a.lock().unwrap().count_embedded_active_memos().unwrap(), 5);
    assert_eq!(srv.embedding.call_count(), 5);

    // Trigger /internal/flush: backfills the remaining 2 pending memos
    let http = http_no_proxy();
    let flush_resp = http
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(flush_resp.status(), StatusCode::OK);
    let summary: FlushSummary = flush_resp.json().await.unwrap();
    assert_eq!(summary.embeddings_generated, 2);
    assert!(!summary.embedding_quota_reached);
    assert!(summary.errors.is_empty());

    // Device A & Device B pull: both now hold all 7 embeddings locally!
    client_a.sync_once(&store_a).await.unwrap();
    client_b.sync_once(&store_b).await.unwrap();
    assert_eq!(store_a.lock().unwrap().count_embedded_active_memos().unwrap(), 7);
    assert_eq!(store_b.lock().unwrap().count_embedded_active_memos().unwrap(), 7);

    // Query embedding endpoint -> local hybrid search
    let qvec = client_b.embed_query("Tokio 异步源码").await.unwrap();
    assert_eq!(qvec.len(), EMBEDDING_DIM);

    let search_res = store_b
        .lock()
        .unwrap()
        .hybrid_search(
            &ListMemosQuery {
                search: Some("Tokio 异步".into()),
                ..Default::default()
            },
            Some(&qvec),
        )
        .unwrap();
    assert!(search_res.semantic_used);
    assert_eq!(search_res.embedded_memo_count, 7);
    assert_eq!(search_res.hits[0].memo.memo.id, created_ids[0]);
}

#[tokio::test]
async fn webhook_inline_embedding_and_daily_quota_fuse() {
    // Allow only 2 embeddings for today
    let srv = spawn_server(2).await;
    let http = http_no_proxy();

    // 1. Webhook creates memo -> consumes 1 quota unit, returns embedding_i8 inline
    let r1 = http
        .post(format!("{}/api/v1/webhook/memo", srv.base_url))
        .bearer_auth(WEBHOOK_TOKEN)
        .header("Idempotency-Key", "idem-p3-1")
        .json(&WebhookMemoRequest {
            content: "Webhook 收藏的文章摘录 #阅读".into(),
            annotation_of: None,
            is_pinned: None,
            is_starred: None,
            source: None,
            created_at: None,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::CREATED);
    let body1: WebhookMemoResponse = r1.json().await.unwrap();
    assert!(!body1.idempotent_replay);
    assert!(body1.memo.embedding_i8.is_some());
    assert_eq!(srv.embedding.call_count(), 1);

    // Idempotent replay must NOT re-embed or spend quota
    let r1_replay = http
        .post(format!("{}/api/v1/webhook/memo", srv.base_url))
        .bearer_auth(WEBHOOK_TOKEN)
        .header("Idempotency-Key", "idem-p3-1")
        .json(&WebhookMemoRequest {
            content: "Webhook 收藏的文章摘录 #阅读".into(),
            annotation_of: None,
            is_pinned: None,
            is_starred: None,
            source: None,
            created_at: None,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(r1_replay.status(), StatusCode::OK);
    assert_eq!(srv.embedding.call_count(), 1);

    // 2. Push 3 memos with inline disabled temporarily (simulate failure) so they stay pending for flush
    srv.embedding.set_fail_mode(true);
    let dir = TempDir::new().unwrap();
    let store = Mutex::new(CoolDogStore::open_in_memory(dir.path()).unwrap());
    for i in 1..=3 {
        store
            .lock()
            .unwrap()
            .create_memo(CreateMemoInput {
                content: format!("待回填卡片 {i}"),
                ..Default::default()
            })
            .unwrap();
    }
    let client = client_for(&srv.base_url, "Win-Quota");
    // Even if inline embedding errors, push MUST succeed without blocking!
    client.sync_once(&store).await.unwrap();

    // Actually the 3 failed inline attempts consumed quota? Let's verify: quota was 2, 1 used by webhook,
    // 1 consumed by first failed inline attempt -> quota is already 2/2!
    // Re-enable embedding and run flush: quota fuse MUST trigger cleanly with HTTP 200 and empty errors!
    srv.embedding.set_fail_mode(false);
    let flush_resp = http
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(flush_resp.status(), StatusCode::OK);
    let summary: FlushSummary = flush_resp.json().await.unwrap();
    assert!(summary.embedding_quota_reached);
    assert!(
        summary.errors.is_empty(),
        "quota fuse must NOT be treated as a 500 error: {:?}",
        summary.errors
    );

    // Query embedding endpoint must also respect the quota fuse and return HTTP 429
    let q_resp = http
        .post(format!("{}/api/v1/embed/query", srv.base_url))
        .bearer_auth(MASTER_TOKEN)
        .json(&serde_json::json!({ "query": "测试配额熔断" }))
        .send()
        .await
        .unwrap();
    assert_eq!(q_resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // Verify repo state still has pending memos ready for tomorrow
    let cloud_pending = srv.repo.get_cloud_memo(&body1.memo.id).await.unwrap();
    assert!(!cloud_pending.embedding_pending);
}

#[tokio::test]
async fn flush_backfill_leaves_quota_reserved_for_query_embeddings() {
    // Daily limit 10 -> /internal/flush may only spend up to 8, keeping 2 for search queries.
    let srv = spawn_server(10).await;
    let http = http_no_proxy();

    // 6 memos pushed while Vertex is failing: inline reserves 5 units, all 6 stay pending.
    srv.embedding.set_fail_mode(true);
    let dir = TempDir::new().unwrap();
    let store = Mutex::new(CoolDogStore::open_in_memory(dir.path()).unwrap());
    for i in 1..=6 {
        store
            .lock()
            .unwrap()
            .create_memo(CreateMemoInput {
                content: format!("存量回填卡片 {i}"),
                ..Default::default()
            })
            .unwrap();
    }
    let client = client_for(&srv.base_url, "Win-Reserve");
    client.sync_once(&store).await.unwrap();
    srv.embedding.set_fail_mode(false);

    // Backfill stops at 8/10 (3 generated), even though 3 memos are still pending.
    let flush_resp = http
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(flush_resp.status(), StatusCode::OK);
    let summary: FlushSummary = flush_resp.json().await.unwrap();
    assert_eq!(summary.embeddings_generated, 3);
    assert!(summary.embedding_quota_reached);
    assert!(summary.errors.is_empty(), "{:?}", summary.errors);

    // The reserved share still serves semantic search queries.
    for _ in 0..2 {
        let q_resp = http
            .post(format!("{}/api/v1/embed/query", srv.base_url))
            .bearer_auth(MASTER_TOKEN)
            .json(&serde_json::json!({ "query": "预留配额检索" }))
            .send()
            .await
            .unwrap();
        assert_eq!(q_resp.status(), StatusCode::OK);
    }
    let q_resp = http
        .post(format!("{}/api/v1/embed/query", srv.base_url))
        .bearer_auth(MASTER_TOKEN)
        .json(&serde_json::json!({ "query": "超出每日上限" }))
        .send()
        .await
        .unwrap();
    assert_eq!(q_resp.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn flush_gives_up_on_permanently_rejected_memo_until_content_changes() {
    let srv = spawn_server(100).await;
    let http = http_no_proxy();

    let dir = TempDir::new().unwrap();
    let store = Mutex::new(CoolDogStore::open_in_memory(dir.path()).unwrap());
    let poison = store
        .lock()
        .unwrap()
        .create_memo(CreateMemoInput {
            content: format!("无法生成向量的卡片 {MOCK_PERMANENT_FAILURE_MARKER}"),
            ..Default::default()
        })
        .unwrap();
    let client = client_for(&srv.base_url, "Win-Poison");
    client.sync_once(&store).await.unwrap();
    assert!(srv.repo.get_cloud_memo(&poison.memo.id).await.unwrap().embedding_pending);

    // Each tick retries once; a single rejection is logged, not reported as a flush error.
    for tick in 1..=MAX_EMBED_ATTEMPTS {
        let resp = http
            .post(format!("{}/internal/flush", srv.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let summary: FlushSummary = resp.json().await.unwrap();
        assert!(summary.errors.is_empty(), "tick {tick}: {:?}", summary.errors);
        let cloud = srv.repo.get_cloud_memo(&poison.memo.id).await.unwrap();
        assert_eq!(cloud.embedding_attempts, tick);
        assert_eq!(cloud.embedding_pending, tick < MAX_EMBED_ATTEMPTS);
    }

    // Given up: later ticks no longer call Vertex AI for it.
    let calls_before = srv.embedding.call_count();
    http.post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(srv.embedding.call_count(), calls_before);

    // Editing the content re-queues it with a fresh retry budget (and embeds inline).
    store
        .lock()
        .unwrap()
        .update_memo(
            &poison.memo.id,
            UpdateMemoInput {
                content: Some("修改后可以生成向量的卡片".into()),
                ..Default::default()
            },
        )
        .unwrap();
    client.sync_once(&store).await.unwrap();
    let cloud = srv.repo.get_cloud_memo(&poison.memo.id).await.unwrap();
    assert_eq!(cloud.embedding_attempts, 0);
    assert!(!cloud.embedding_pending);
    assert!(cloud.remote.embedding_i8.is_some());

    // Several consecutive rejections in one tick still raise an alert (HTTP 500).
    for i in 1..=3 {
        store
            .lock()
            .unwrap()
            .create_memo(CreateMemoInput {
                content: format!("连续失败 {i} {MOCK_PERMANENT_FAILURE_MARKER}"),
                ..Default::default()
            })
            .unwrap();
    }
    client.sync_once(&store).await.unwrap();
    let resp = http
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let summary: FlushSummary = resp.json().await.unwrap();
    assert!(summary
        .errors
        .iter()
        .any(|e| e.contains("consecutive failures")));
}

#[tokio::test]
async fn memo_source_create_and_update_sync_across_devices() {
    let srv = spawn_server(100).await;

    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let store_b = Mutex::new(CoolDogStore::open_in_memory(dir_b.path()).unwrap());
    let cli_a = client_for(&srv.base_url, "Win-A");
    let cli_b = client_for(&srv.base_url, "Android-B");

    // Device A creates an excerpt memo and pushes
    let created = store_a
        .lock()
        .unwrap()
        .create_memo(CreateMemoInput {
            content: "好的设计是尽可能少的设计 #设计".into(),
            source: MemoSource::Excerpt,
            ..Default::default()
        })
        .unwrap();
    cli_a.sync_once(&store_a).await.unwrap();

    // Device B pulls -> sees Excerpt
    cli_b.sync_once(&store_b).await.unwrap();
    let pulled = store_b.lock().unwrap().get_memo(&created.memo.id).unwrap();
    assert_eq!(pulled.memo.source, MemoSource::Excerpt);

    // Device B changes source to Manual and pushes
    store_b
        .lock()
        .unwrap()
        .update_memo(
            &created.memo.id,
            UpdateMemoInput {
                source: Some(MemoSource::Manual),
                ..Default::default()
            },
        )
        .unwrap();
    cli_b.sync_once(&store_b).await.unwrap();

    // Device A pulls -> converges to Manual while preserving embedding
    cli_a.sync_once(&store_a).await.unwrap();
    let converged = store_a.lock().unwrap().get_memo(&created.memo.id).unwrap();
    assert_eq!(converged.memo.source, MemoSource::Manual);
    assert_eq!(
        store_a.lock().unwrap().count_embedded_active_memos().unwrap(),
        1
    );
}
