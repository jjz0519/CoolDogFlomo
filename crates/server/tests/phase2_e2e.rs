use std::io::{Cursor, Read};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use cooldog_server::auth::OidcVerifier;
use cooldog_server::config::{EmbeddingBackend, SecretBundle, ServerConfig, StorageBackend};
use cooldog_server::drive::memory::MemoryDriveStorage;
use cooldog_server::drive::DriveStorage;
use cooldog_server::embedding::mock::MockEmbeddingClient;
use cooldog_server::repository::memory::MemoryRepository;
use cooldog_server::repository::CloudRepository;
use cooldog_server::routes::{build_router, AppState};
use cooldog_server::service::backup::{export_backup_jsonl_gz, restore_backup_jsonl_gz};
use core_rs::{
    CoolDogStore, CreateMemoInput, FlushSummary, ListMemosQuery, MemoSource, PushItemStatus,
    ReviewRule, SyncClient, SyncClientConfig, SyncCursor, SyncPushResponse, UpdateMemoInput,
    WebhookMemoRequest, WebhookMemoResponse,
};
use flate2::read::GzDecoder;
use image::{ImageBuffer, Rgba};
use reqwest::StatusCode;
use tempfile::TempDir;

const TEST_MASTER_TOKEN: &str = "test-master-token-256bit-secret";
const TEST_WEBHOOK_TOKEN: &str = "test-webhook-token-256bit-secret";

struct TestHarness {
    base_url: String,
    repo: Arc<MemoryRepository>,
    drive: Arc<MemoryDriveStorage>,
}

async fn spawn_test_server(allow_unauth_flush: bool) -> TestHarness {
    let repo = Arc::new(MemoryRepository::new());
    let drive = Arc::new(MemoryDriveStorage::new());
    let config = Arc::new(ServerConfig {
        port: 0,
        storage_backend: StorageBackend::Memory,
        gcp_project_id: "test-project".into(),
        firestore_database: "(default)".into(),
        drive_root_folder: "CoolDogFlomo".into(),
        backup_retention_count: 2,
        trash_retention_days: 30,
        allow_unauthenticated_flush: allow_unauth_flush,
        vertex_ai_location: "us-central1".into(),
        vertex_ai_embedding_model: "gemini-embedding-001".into(),
        daily_embedding_limit: 2000,
        embedding_backend: EmbeddingBackend::Mock,
        secrets: SecretBundle {
            master_api_token: TEST_MASTER_TOKEN.into(),
            mcp_token: "test-mcp-token".into(),
            webhook_token: TEST_WEBHOOK_TOKEN.into(),
            scheduler_service_account: Some("cooldog-scheduler@test.iam.gserviceaccount.com".into()),
            ..Default::default()
        },
    });

    let state = AppState {
        config,
        repo: repo.clone(),
        drive: drive.clone(),
        embedding: Arc::new(MockEmbeddingClient::new()),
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

    TestHarness {
        base_url: format!("http://{addr}"),
        repo,
        drive,
    }
}

fn make_client(base_url: &str, device_name: &str) -> SyncClient {
    SyncClient::new(SyncClientConfig {
        server_url: base_url.to_string(),
        master_token: TEST_MASTER_TOKEN.into(),
        device_name: device_name.into(),
    })
    .unwrap()
}

fn test_http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn sample_png_bytes(r: u8, g: u8, b: u8) -> Vec<u8> {
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(32, 32, |_, _| Rgba([r, g, b, 255]));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

#[tokio::test]
async fn two_device_sync_conflicts_flags_and_tombstones() {
    let srv = spawn_test_server(true).await;

    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let store_b = Mutex::new(CoolDogStore::open_in_memory(dir_b.path()).unwrap());

    let client_a = make_client(&srv.base_url, "Win-A");
    let client_b = make_client(&srv.base_url, "Android-B");

    client_a.test_connection().await.unwrap();

    // 1. Device A creates a memo, pins a tag, updates review rule -> syncs
    let memo = {
        let s = store_a.lock().unwrap();
        s.set_review_rule(&ReviewRule {
            daily_count: 8,
            range: "1y".into(),
            tag_whitelist: vec![],
            tag_blacklist: vec!["临时".into()],
        })
        .unwrap();
        s.toggle_tag_pin("工作/项目A").unwrap();
        s.create_memo(CreateMemoInput {
            content: "第一版想法 #工作/项目A".into(),
            ..Default::default()
        })
        .unwrap()
    };

    let rep_a = client_a.sync_once(&store_a).await.unwrap();
    assert!(rep_a.pushed_mutations >= 6);

    // 2. Device B pulls everything cleanly
    let rep_b = client_b.sync_once(&store_b).await.unwrap();
    assert_eq!(rep_b.pulled_memos, 1);
    assert_eq!(rep_b.pulled_tags, 1);
    assert_eq!(rep_b.pulled_settings, 4);
    {
        let s = store_b.lock().unwrap();
        let m = s.get_memo(&memo.memo.id).unwrap();
        assert_eq!(m.memo.content, "第一版想法 #工作/项目A");
        let rule = s.get_review_rule().unwrap();
        assert_eq!(rule.daily_count, 8);
        assert_eq!(rule.tag_blacklist, vec!["临时".to_string()]);
    }

    // 3. NO FALSE CONFLICT: Device A stars the memo (pushes server_updated_at forward),
    // while Device B edits the content based on the original content_hash!
    {
        let s = store_a.lock().unwrap();
        s.toggle_star(&memo.memo.id).unwrap();
    }
    client_a.sync_once(&store_a).await.unwrap();

    {
        let s = store_b.lock().unwrap();
        s.update_memo(
            &memo.memo.id,
            UpdateMemoInput {
                content: Some("Device B 无冲突更新正文 #工作/项目A".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let rep_b2 = client_b.sync_once(&store_b).await.unwrap();
    assert_eq!(rep_b2.conflict_copies_created, 0);

    // Both devices now have starred=true AND Device B's new content!
    client_a.sync_once(&store_a).await.unwrap();
    {
        let sa = store_a.lock().unwrap();
        let sb = store_b.lock().unwrap();
        let ma = sa.get_memo(&memo.memo.id).unwrap();
        let mb = sb.get_memo(&memo.memo.id).unwrap();
        assert!(ma.memo.is_starred);
        assert!(mb.memo.is_starred);
        assert_eq!(ma.memo.content, "Device B 无冲突更新正文 #工作/项目A");
        assert_eq!(mb.memo.content, "Device B 无冲突更新正文 #工作/项目A");
    }

    // 4. REAL CONTENT CONFLICT: both A and B edit content offline from the same base_content_hash
    {
        let sa = store_a.lock().unwrap();
        sa.update_memo(
            &memo.memo.id,
            UpdateMemoInput {
                content: Some("Device A 并发版本 #工作/项目A".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    {
        let sb = store_b.lock().unwrap();
        sb.update_memo(
            &memo.memo.id,
            UpdateMemoInput {
                content: Some("Device B 并发版本 #工作/项目A".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    client_a.sync_once(&store_a).await.unwrap();
    let rep_conflict = client_b.sync_once(&store_b).await.unwrap();
    assert_eq!(rep_conflict.conflict_copies_created, 1);

    // Pull on Device A too: both devices must have 2 active memos (A's version + B's conflict copy!)
    client_a.sync_once(&store_a).await.unwrap();
    {
        let sa = store_a.lock().unwrap();
        let sb = store_b.lock().unwrap();
        let list_a = sa.list_memos(&ListMemosQuery::default()).unwrap();
        let list_b = sb.list_memos(&ListMemosQuery::default()).unwrap();
        assert_eq!(list_a.len(), 2);
        assert_eq!(list_b.len(), 2);
        assert!(list_a.iter().any(|m| m.memo.content.contains("冲突副本") && m.memo.content.contains("Android-B") && m.memo.content.contains("Device B 并发版本")));
        assert!(list_b.iter().any(|m| m.memo.content == "Device A 并发版本 #工作/项目A"));
    }

    // 5. TOMBSTONE PROTECTION: Device A purges the memo; Device B tries flag edit (ignored) & content edit (conflict copy!)
    {
        let sa = store_a.lock().unwrap();
        sa.purge_memo(&memo.memo.id).unwrap();
    }
    client_a.sync_once(&store_a).await.unwrap();

    // Device B (before pulling tombstone) toggles star AND edits content
    {
        let sb = store_b.lock().unwrap();
        sb.toggle_star(&memo.memo.id).unwrap();
        sb.update_memo(
            &memo.memo.id,
            UpdateMemoInput {
                content: Some("墓碑后抢救的文字".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let rep_tomb = client_b.sync_once(&store_b).await.unwrap();
    assert_eq!(rep_tomb.conflict_copies_created, 1);

    // Tombstone remains purged on server and Device B; saved content is preserved in new conflict copy
    let cloud_tomb = srv.repo.get_cloud_memo(&memo.memo.id).await.unwrap();
    assert!(cloud_tomb.remote.purged_at.is_some());
    assert!(!cloud_tomb.is_active);
    assert!(cloud_tomb.remote.content.is_empty());

    let list_b_after = store_b
        .lock()
        .unwrap()
        .list_memos(&ListMemosQuery::default())
        .unwrap();
    assert!(list_b_after
        .iter()
        .any(|m| m.memo.content.contains("原卡片已彻底删除") && m.memo.content.contains("墓碑后抢救的文字")));
}

#[tokio::test]
async fn attachments_concurrent_merge_drive_upload_download_and_async_cleanup() {
    let srv = spawn_test_server(true).await;

    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let store_b = Mutex::new(CoolDogStore::open_in_memory(dir_b.path()).unwrap());
    let client_a = make_client(&srv.base_url, "Win-A");
    let client_b = make_client(&srv.base_url, "Win-B");

    // Device A creates a memo with Image 1 and syncs
    let (memo_id, att1_id) = {
        let sa = store_a.lock().unwrap();
        let att1 = sa.stage_attachment(&sample_png_bytes(255, 0, 0)).unwrap();
        let m = sa
            .create_memo(CreateMemoInput {
                content: "带图卡片 #相册".into(),
                attachment_ids: vec![att1.id.clone()],
                ..Default::default()
            })
            .unwrap();
        (m.memo.id, att1.id)
    };

    let rep_a = client_a.sync_once(&store_a).await.unwrap();
    assert_eq!(rep_a.uploaded_attachments, 1);
    assert_eq!(srv.drive.all_files().await.len(), 2); // original + thumb

    // Device B pulls metadata and downloads both thumb and original on-demand!
    client_b.sync_once(&store_b).await.unwrap();
    let (mime_t, thumb_bytes) = client_b
        .ensure_attachment_bytes(&store_b, &att1_id, true)
        .await
        .unwrap();
    assert_eq!(mime_t, "image/jpeg");
    assert!(!thumb_bytes.is_empty());

    let (mime_f, full_bytes) = client_b
        .ensure_attachment_bytes(&store_b, &att1_id, false)
        .await
        .unwrap();
    assert_eq!(mime_f, "image/jpeg");
    assert!(!full_bytes.is_empty());

    // Now BOTH Device A and Device B add another image concurrently to the same memo!
    let att2_id = {
        let sa = store_a.lock().unwrap();
        let att2 = sa.stage_attachment(&sample_png_bytes(0, 255, 0)).unwrap();
        sa.update_memo(
            &memo_id,
            UpdateMemoInput {
                add_attachment_ids: vec![att2.id.clone()],
                ..Default::default()
            },
        )
        .unwrap();
        att2.id
    };
    let att3_id = {
        let sb = store_b.lock().unwrap();
        let att3 = sb.stage_attachment(&sample_png_bytes(0, 0, 255)).unwrap();
        sb.update_memo(
            &memo_id,
            UpdateMemoInput {
                add_attachment_ids: vec![att3.id.clone()],
                ..Default::default()
            },
        )
        .unwrap();
        att3.id
    };

    client_a.sync_once(&store_a).await.unwrap();
    client_b.sync_once(&store_b).await.unwrap();
    client_a.sync_once(&store_a).await.unwrap();

    // All 3 attachments must be preserved (no lost image)!
    let final_memo = store_a.lock().unwrap().get_memo(&memo_id).unwrap();
    assert_eq!(final_memo.memo.attachment_ids.len(), 3);
    assert!(final_memo.memo.attachment_ids.contains(&att1_id));
    assert!(final_memo.memo.attachment_ids.contains(&att2_id));
    assert!(final_memo.memo.attachment_ids.contains(&att3_id));

    // Purge memo on Device A -> sync -> run /internal/flush -> Drive files asynchronously deleted!
    {
        store_a.lock().unwrap().purge_memo(&memo_id).unwrap();
    }
    client_a.sync_once(&store_a).await.unwrap();

    let flush_resp: FlushSummary = test_http()
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(flush_resp.deleted_drive_attachments, 3);
    assert!(flush_resp.errors.is_empty());

    // Only monthly mirror + backup should remain in Drive; all 6 attachment files are gone!
    let remaining_files = srv.drive.all_files().await;
    assert!(!remaining_files
        .iter()
        .any(|f| f.name.ends_with(".webp") || f.name.ends_with(".jpg")));
}

#[tokio::test]
async fn flush_monthly_mirror_auckland_bucketing_trash_and_backup_restore() {
    let srv = spawn_test_server(true).await;

    let dir = TempDir::new().unwrap();
    let store = Mutex::new(CoolDogStore::open_in_memory(dir.path()).unwrap());
    let client = make_client(&srv.base_url, "Win-Main");

    // Create 1 memo crossing UTC month boundary (Pacific/Auckland NZDT = UTC+13) and 1 old trashed memo (>30d)
    let (m_dec_id, m_old_trash_id) = {
        let s = store.lock().unwrap();
        let m1 = s
            .create_memo(CreateMemoInput {
                content: "十二月第一条 #复盘".into(),
                // 2026-12-01 01:00:00 Pacific/Auckland (UTC+13) == 2026-11-30T12:00:00.000Z!
                created_at: Some("2026-11-30T12:00:00.000Z".into()),
                ..Default::default()
            })
            .unwrap();
        let m2 = s
            .create_memo(CreateMemoInput {
                content: "过期回收站卡片".into(),
                created_at: Some("2026-10-01T10:00:00.000Z".into()),
                ..Default::default()
            })
            .unwrap();
        s.soft_delete_memo(&m2.memo.id).unwrap();
        (m1.memo.id, m2.memo.id)
    };

    client.sync_once(&store).await.unwrap();

    // Backdate deleted_at to 40 days ago to test 30-day server-side trash purge
    srv.repo
        .set_memo_deleted_at_for_test(&m_old_trash_id, "2020-01-01T00:00:00.000Z")
        .await;

    // 1. First /internal/flush: purges expired trash, writes 2026-12.md & 2026-10.md, creates weekly backup
    let flush1: FlushSummary = test_http()
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(flush1.purged_trash, 1);
    assert!(flush1.rendered_months.contains(&"2026-12".to_string()));
    assert!(flush1.backup_created.is_some());
    assert!(flush1.errors.is_empty());

    // Verify 2026-12.md content in Drive (fixed Pacific/Auckland -> 2026-12-01 01:00:00!)
    let dec_file_v1 = srv
        .drive
        .get_file_by_path("CoolDogFlomo/Memos/2026", "2026-12.md")
        .await
        .unwrap();
    let dec_text_v1 = String::from_utf8(dec_file_v1.bytes.clone()).unwrap();
    assert!(dec_text_v1.contains("# 2026-12"));
    assert!(dec_text_v1.contains("2026-12-01 01:00:00"));
    assert!(dec_text_v1.contains("十二月第一条 #复盘"));

    // 2. Flag-only change (toggle_star) MUST NOT mark 2026-12 dirty!
    {
        store.lock().unwrap().toggle_star(&m_dec_id).unwrap();
    }
    client.sync_once(&store).await.unwrap();

    let flush2: FlushSummary = test_http()
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(flush2.rendered_months.is_empty());
    assert!(flush2.backup_created.is_none()); // Already backed up within 7 days

    // 3. Content edit updates the SAME drive_file_id in place (no duplicate file!)
    {
        store
            .lock()
            .unwrap()
            .update_memo(
                &m_dec_id,
                UpdateMemoInput {
                    content: Some("十二月修订版 #复盘".into()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    client.sync_once(&store).await.unwrap();
    let flush3: FlushSummary = test_http()
        .post(format!("{}/internal/flush", srv.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(flush3.rendered_months, vec!["2026-12".to_string()]);

    let dec_file_v2 = srv
        .drive
        .get_file_by_path("CoolDogFlomo/Memos/2026", "2026-12.md")
        .await
        .unwrap();
    assert_eq!(dec_file_v2.id, dec_file_v1.id);
    assert_eq!(dec_file_v2.update_count, 2);
    assert!(String::from_utf8(dec_file_v2.bytes).unwrap().contains("十二月修订版 #复盘"));

    // 4. Streaming full backup excludes `embedding`, records Pacific/Auckland, and restores cleanly!
    let gz = export_backup_jsonl_gz(srv.repo.as_ref()).await.unwrap();
    let mut jsonl_text = String::new();
    GzDecoder::new(Cursor::new(&gz))
        .read_to_string(&mut jsonl_text)
        .unwrap();
    assert!(!jsonl_text.contains("\"embedding\""));
    assert!(jsonl_text.contains("\"Pacific/Auckland\""));
    assert!(jsonl_text.contains("十二月修订版 #复盘"));

    let restored_repo = MemoryRepository::new();
    let restore_stats = restore_backup_jsonl_gz(&restored_repo, Cursor::new(&gz))
        .await
        .unwrap();
    assert_eq!(restore_stats.memos_restored, 2); // 1 active + 1 tombstone
    assert!(restore_stats.dirty_months_marked >= 1);

    let restored_active = restored_repo.get_cloud_memo(&m_dec_id).await.unwrap();
    assert!(restored_active.is_active);
    assert!(restored_active.embedding_pending);
    assert_eq!(restored_active.remote.content, "十二月修订版 #复盘");
    assert!(restored_active.remote.is_starred);

    let restored_tomb = restored_repo.get_cloud_memo(&m_old_trash_id).await.unwrap();
    assert!(!restored_tomb.is_active);
    assert!(!restored_tomb.embedding_pending);
    assert!(restored_tomb.remote.purged_at.is_some());
}

#[tokio::test]
async fn webhook_idempotency_and_strict_token_isolation() {
    let srv = spawn_test_server(false).await;
    let http = test_http();

    // 1. MASTER_API_TOKEN MUST be rejected on /api/v1/webhook/memo
    let resp_wrong_tok = http
        .post(format!("{}/api/v1/webhook/memo", srv.base_url))
        .bearer_auth(TEST_MASTER_TOKEN)
        .json(&WebhookMemoRequest {
            content: "should fail".into(),
            annotation_of: None,
            is_pinned: None,
            is_starred: None,
            source: None,
            created_at: None,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(resp_wrong_tok.status(), StatusCode::UNAUTHORIZED);

    // 2. WEBHOOK_TOKEN MUST be rejected on /api/v1/sync/pull
    let resp_wrong_sync = http
        .post(format!("{}/api/v1/sync/pull", srv.base_url))
        .bearer_auth(TEST_WEBHOOK_TOKEN)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp_wrong_sync.status(), StatusCode::UNAUTHORIZED);

    // 3. /internal/flush MUST reject unauthenticated / static-token calls when allow_unauthenticated_flush=false
    let resp_flush_unauth = http
        .post(format!("{}/internal/flush", srv.base_url))
        .bearer_auth(TEST_MASTER_TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_flush_unauth.status(), StatusCode::UNAUTHORIZED);

    // 4. Valid WEBHOOK_TOKEN + Idempotency-Key creates once (201), replays identically (200)
    let body = WebhookMemoRequest {
        content: "通过手机快捷指令写入 #收件箱".into(),
        annotation_of: None,
        is_pinned: Some(false),
        is_starred: Some(true),
        source: None,
        created_at: None,
    };

    let r1 = http
        .post(format!("{}/api/v1/webhook/memo", srv.base_url))
        .bearer_auth(TEST_WEBHOOK_TOKEN)
        .header("Idempotency-Key", "ios-shortcut-2026-12-12-001")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::CREATED);
    let w1: WebhookMemoResponse = r1.json().await.unwrap();
    assert!(!w1.idempotent_replay);
    assert_eq!(w1.memo.source, MemoSource::Api);
    assert!(w1.memo.is_starred);
    assert_eq!(w1.memo.tags, vec!["收件箱".to_string()]);

    let r2 = http
        .post(format!("{}/api/v1/webhook/memo", srv.base_url))
        .bearer_auth(TEST_WEBHOOK_TOKEN)
        .header("Idempotency-Key", "ios-shortcut-2026-12-12-001")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::OK);
    let w2: WebhookMemoResponse = r2.json().await.unwrap();
    assert!(w2.idempotent_replay);
    assert_eq!(w2.memo.id, w1.memo.id);

    // 5. Desktop client pulls the webhook memo cleanly
    let dir = TempDir::new().unwrap();
    let store = Mutex::new(CoolDogStore::open_in_memory(dir.path()).unwrap());
    let client = make_client(&srv.base_url, "Win-A");
    let rep = client.sync_once(&store).await.unwrap();
    assert_eq!(rep.pulled_memos, 1);
    let fetched = store.lock().unwrap().get_memo(&w1.memo.id).unwrap();
    assert_eq!(fetched.memo.source, MemoSource::Api);
    assert_eq!(fetched.memo.content, "通过手机快捷指令写入 #收件箱");
}

/// Push the store's next outbox batch over raw HTTP (without acking), returning the server response.
async fn raw_push(base_url: &str, store: &Mutex<CoolDogStore>) -> (SyncPushResponse, i64) {
    let (req, seq) = store
        .lock()
        .unwrap()
        .build_push_batch("Win-B", None)
        .unwrap()
        .expect("outbox should not be empty");
    let resp = test_http()
        .post(format!("{base_url}/api/v1/sync/push"))
        .bearer_auth(TEST_MASTER_TOKEN)
        .json(&req)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    (resp.json().await.unwrap(), seq)
}

#[tokio::test]
async fn push_returns_untouched_records_and_conflict_retries_are_idempotent() {
    let srv = spawn_test_server(true).await;
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let store_b = Mutex::new(CoolDogStore::open_in_memory(dir_b.path()).unwrap());
    let client_a = make_client(&srv.base_url, "Win-A");
    let client_b = make_client(&srv.base_url, "Win-B");

    let (purged_id, edited_id) = {
        let sa = store_a.lock().unwrap();
        let p = sa.create_memo(CreateMemoInput { content: "将被彻底删除".into(), ..Default::default() }).unwrap();
        let e = sa.create_memo(CreateMemoInput { content: "双端同时编辑".into(), ..Default::default() }).unwrap();
        (p.memo.id, e.memo.id)
    };
    client_a.sync_once(&store_a).await.unwrap();
    client_b.sync_once(&store_b).await.unwrap();

    // A purges one memo and rewrites the other; B (offline) stars the first and rewrites the second.
    {
        let sa = store_a.lock().unwrap();
        sa.purge_memo(&purged_id).unwrap();
        sa.update_memo(&edited_id, UpdateMemoInput { content: Some("A 的版本".into()), ..Default::default() }).unwrap();
    }
    client_a.sync_once(&store_a).await.unwrap();
    {
        let sb = store_b.lock().unwrap();
        sb.toggle_star(&purged_id).unwrap();
        sb.update_memo(&edited_id, UpdateMemoInput { content: Some("B 的版本".into()), ..Default::default() }).unwrap();
    }

    // The same batch delivered twice (e.g. the first response was lost).
    let (first, _) = raw_push(&srv.base_url, &store_b).await;
    let (second, seq) = raw_push(&srv.base_url, &store_b).await;

    let tombstone_result = first.results.iter().find(|r| r.entity_id == purged_id).unwrap();
    assert_eq!(tombstone_result.status, PushItemStatus::IgnoredTombstone);
    let server_tombstone = first.server_memos.iter().find(|m| m.id == purged_id).unwrap();
    assert!(server_tombstone.purged_at.is_some());

    assert_eq!(first.conflict_copies.len(), 1);
    assert_eq!(first.conflict_copies[0].id, second.conflict_copies[0].id);
    let page = srv.repo.pull_memos(&SyncCursor::default(), 500).await.unwrap();
    let copies = page.items.iter().filter(|m| m.content.contains("冲突副本")).count();
    assert_eq!(copies, 1, "a retried push must not duplicate the conflict copy");

    // B applies the tombstone straight from the push response.
    let ack = store_b.lock().unwrap().ack_push_response(seq, &second).unwrap();
    assert!(ack.server_records_applied >= 1);
    assert!(store_b.lock().unwrap().get_memo(&purged_id).unwrap().memo.purged_at.is_some());
}

#[tokio::test]
async fn upload_for_purged_memo_is_recorded_deleted_and_retries_reuse_drive_files() {
    let srv = spawn_test_server(true).await;
    let dir_a = TempDir::new().unwrap();
    let store_a = Mutex::new(CoolDogStore::open_in_memory(dir_a.path()).unwrap());
    let client_a = make_client(&srv.base_url, "Win-A");

    // 1. The memo is purged on the server before its image upload arrives.
    let (gone_memo, gone_att) = {
        let sa = store_a.lock().unwrap();
        let att = sa.stage_attachment(&sample_png_bytes(0, 0, 255)).unwrap();
        let m = sa
            .create_memo(CreateMemoInput {
                content: "上传前已被删除".into(),
                attachment_ids: vec![att.id.clone()],
                ..Default::default()
            })
            .unwrap();
        (m.memo.id, att.id)
    };
    let (_, seq) = raw_push(&srv.base_url, &store_a).await;
    store_a.lock().unwrap().ack_push_response(seq, &SyncPushResponse::default()).unwrap();
    srv.repo.purge_memo_server(&gone_memo, "2026-12-12T00:00:00.000Z").await.unwrap();

    let rep = client_a.sync_once(&store_a).await.unwrap();
    assert_eq!(rep.uploaded_attachments, 0);
    assert_eq!(rep.failed_uploads, 0);
    assert!(srv.drive.all_files().await.is_empty());
    let server_att = srv.repo.get_attachment(&gone_att).await.unwrap().unwrap();
    assert!(server_att.remote.deleted_at.is_some());
    assert!(store_a.lock().unwrap().get_memo(&gone_memo).unwrap().memo.purged_at.is_some());

    // 2. An earlier attempt already put the original on Drive but failed before recording it.
    let att = store_a.lock().unwrap().stage_attachment(&sample_png_bytes(9, 9, 9)).unwrap();
    let parts: Vec<&str> = att.drive_rel_path.split('/').collect();
    let folder = srv
        .drive
        .ensure_folder_path(srv.repo.as_ref(), &["CoolDogFlomo", "Attachments", parts[1], parts[2]])
        .await
        .unwrap();
    let orphan_id = srv
        .drive
        .upload_or_update_file(&folder, &format!("{}.jpg", att.id), None, "image/jpeg", vec![1, 2, 3])
        .await
        .unwrap();
    store_a
        .lock()
        .unwrap()
        .create_memo(CreateMemoInput {
            content: "重试上传".into(),
            attachment_ids: vec![att.id.clone()],
            ..Default::default()
        })
        .unwrap();
    let rep = client_a.sync_once(&store_a).await.unwrap();
    assert_eq!(rep.uploaded_attachments, 1);
    let server_att = srv.repo.get_attachment(&att.id).await.unwrap().unwrap();
    assert_eq!(server_att.remote.drive_file_id.as_deref(), Some(orphan_id.as_str()));
    assert_eq!(srv.drive.all_files().await.len(), 2, "original reused, only the thumb is new");
}

#[tokio::test]
async fn android_uniffi_client_bidirectional_sync_with_desktop() {
    let srv = spawn_test_server(true).await;

    let desktop_dir = TempDir::new().unwrap();
    let android_dir = TempDir::new().unwrap();
    let desktop_store = Arc::new(Mutex::new(CoolDogStore::open(desktop_dir.path()).unwrap()));
    let desktop_client = make_client(&srv.base_url, "Windows-Desktop");

    // 1. Desktop creates a memo with an image attachment and syncs to server.
    let desk_att = desktop_store
        .lock()
        .unwrap()
        .stage_attachment(&sample_png_bytes(48, 207, 121))
        .unwrap();
    let desk_memo = desktop_store
        .lock()
        .unwrap()
        .create_memo(CreateMemoInput {
            content: "来自 Windows 桌面端的卡片 #工作/桌面".into(),
            attachment_ids: vec![desk_att.id.clone()],
            ..Default::default()
        })
        .unwrap();
    let rep_desk = desktop_client.sync_once(&desktop_store).await.unwrap();
    assert_eq!(rep_desk.pushed_mutations, 1);
    assert_eq!(rep_desk.uploaded_attachments, 1);

    // 2. Android UniFFI CoolDogClient tests connection, pulls desktop memo, downloads image on demand,
    //    creates a mobile memo with a photo, and pushes back to server.
    let base_url = srv.base_url.clone();
    let android_path = android_dir.path().to_string_lossy().to_string();
    let desk_memo_id = desk_memo.memo.id.clone();
    let desk_att_id = desk_att.id.clone();
    let mobile_img = sample_png_bytes(30, 120, 240);

    let mobile_memo_id = tokio::task::spawn_blocking(move || {
        core_uniffi::test_sync_connection(
            base_url.clone(),
            TEST_MASTER_TOKEN.into(),
            "Android-Pixel".into(),
        )
        .unwrap();

        let android = core_uniffi::CoolDogClient::open(android_path).unwrap();
        let pull_rep = android
            .sync_once(
                base_url.clone(),
                TEST_MASTER_TOKEN.into(),
                "Android-Pixel".into(),
                false,
            )
            .unwrap();
        assert_eq!(pull_rep.pulled_memos, 1);
        assert_eq!(pull_rep.pulled_attachments, 1);

        let pulled = android.get_memo(desk_memo_id).unwrap();
        assert!(pulled.content.contains("来自 Windows 桌面端"));
        assert_eq!(pulled.attachments.len(), 1);

        // On-demand Drive proxy thumbnail & full image fetch via UniFFI
        let thumb_data = android
            .ensure_attachment_bytes(
                Some(base_url.clone()),
                Some(TEST_MASTER_TOKEN.into()),
                Some("Android-Pixel".into()),
                desk_att_id.clone(),
                true,
            )
            .unwrap();
        assert!(!thumb_data.bytes.is_empty());
        assert!(!thumb_data.is_fallback);

        // Android stages a photo & creates a new memo offline, then syncs back
        let staged = android.stage_attachment(mobile_img).unwrap();
        let created = android
            .create_memo(
                "手机端离线速记 #移动/随想".into(),
                None,
                vec![staged.id],
                None,
            )
            .unwrap();
        assert!(android.count_pending_sync().unwrap() >= 2);

        let push_rep = android
            .sync_once(
                base_url,
                TEST_MASTER_TOKEN.into(),
                "Android-Pixel".into(),
                false,
            )
            .unwrap();
        assert_eq!(push_rep.pushed_mutations, 1);
        assert_eq!(push_rep.uploaded_attachments, 1);
        assert_eq!(android.count_pending_sync().unwrap(), 0);
        created.id
    })
    .await
    .unwrap();

    // 3. Desktop pulls Android's memo & attachment metadata cleanly (5s cursor rewind may idempotently replay desktop's own recent memo).
    let rep_desk_pull = desktop_client.sync_once(&desktop_store).await.unwrap();
    assert!(rep_desk_pull.pulled_memos >= 1);
    assert!(rep_desk_pull.pulled_attachments >= 1);
    let on_desk = desktop_store.lock().unwrap().get_memo(&mobile_memo_id).unwrap();
    assert!(on_desk.memo.content.contains("手机端离线速记"));
    assert_eq!(on_desk.attachments.len(), 1);
}
