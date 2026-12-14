use std::collections::HashMap;

use core_rs::{
    content_hash, render_monthly_markdown, CoolDogStore, CreateMemoInput, FlagUpdatedAt,
    MemoSource, PushItemResult, PushItemStatus, RemoteAttachment, RemoteMemo, SyncCursor,
    SyncCursors, SyncPullResponse, SyncPushResponse, UpdateMemoInput, BUCKET_TIMEZONE,
};
use tempfile::TempDir;

#[test]
fn outbox_local_seq_watermark_preserves_inflight_edits() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    let created = store
        .create_memo(CreateMemoInput {
            content: "初始内容 #sync".into(),
            ..Default::default()
        })
        .unwrap();

    // Snapshot batch 1
    let (batch1, pushed_seq) = store.build_push_batch("Win-A", None).unwrap().unwrap();
    assert_eq!(batch1.mutations.len(), 1);

    // Simulate user editing the SAME memo while batch 1 HTTP push is still in flight!
    let _updated = store
        .update_memo(
            &created.memo.id,
            UpdateMemoInput {
                content: Some("飞行期间的新修改 #sync".into()),
                ..Default::default()
            },
        )
        .unwrap();

    // Ack batch 1 using pushed_seq watermark
    let ack_resp = SyncPushResponse {
        results: vec![PushItemResult {
            local_seq: pushed_seq,
            entity_type: "memos".into(),
            entity_id: created.memo.id.clone(),
            status: PushItemStatus::Applied,
            server_updated_at: Some("2026-12-12T10:00:00.000Z".into()),
            conflict_copy_id: None,
        }],
        conflict_copies: vec![],
        ..Default::default()
    };
    store.ack_push_response(pushed_seq, &ack_resp).unwrap();

    // The in-flight edit MUST still be waiting in sync_outbox!
    assert_eq!(store.count_pending_outbox().unwrap(), 1);
    let (batch2, _) = store.build_push_batch("Win-A", None).unwrap().unwrap();
    assert_eq!(batch2.mutations.len(), 1);
    assert_eq!(batch2.mutations[0].op_type, "update");
    assert_eq!(
        batch2.mutations[0].base_content_hash.as_deref(),
        Some(content_hash("初始内容 #sync").as_str())
    );
}

#[test]
fn pull_cursor_rewind_and_attachment_placeholder_fk_safety() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // Pull a memo referencing an attachment that hasn't arrived in `attachments` yet
    let memo_id = "01JF1234567890123456789012".to_string();
    let att_id = "01JF9999999999999999999999".to_string();
    let pull_page1 = SyncPullResponse {
        memos: vec![RemoteMemo {
            id: memo_id.clone(),
            content: "带占位附件的卡片 #测试".into(),
            content_hash: content_hash("带占位附件的卡片 #测试"),
            tags: vec!["测试".into()],
            referenced_ids: vec![],
            annotation_of: None,
            attachment_ids: vec![att_id.clone()],
            is_pinned: false,
            is_starred: false,
            review_excluded: false,
            flag_updated_at: FlagUpdatedAt::default(),
            last_reviewed_at: None,
            prev_reviewed_at: None,
            created_at: "2026-12-12T08:00:00.000Z".into(),
            updated_at: "2026-12-12T08:00:00.000Z".into(),
            server_updated_at: "2026-12-12T08:00:10.000Z".into(),
            deleted_at: None,
            purged_at: None,
            source: MemoSource::Manual,
            embedding_i8: None,
            embedding_content_hash: None,
        }],
        attachments: vec![],
        tags: vec![],
        settings: vec![],
        next_cursors: SyncCursors {
            memos: SyncCursor {
                server_updated_at: Some("2026-12-12T08:00:10.000Z".into()),
                last_id: Some(memo_id.clone()),
            },
            ..Default::default()
        },
        has_more: false,
    };

    let stats = store.apply_pull_response(&pull_page1).unwrap();
    assert_eq!(stats.memos_applied, 1);

    let fetched = store.get_memo(&memo_id).unwrap();
    assert_eq!(fetched.memo.attachment_ids, vec![att_id.clone()]);

    // Verify 5-second cursor rewind clears last_id and subtracts 5 seconds
    let rewound = store.get_sync_cursors(5).unwrap();
    assert_eq!(
        rewound.memos.server_updated_at.as_deref(),
        Some("2026-12-12T08:00:05.000Z")
    );
    assert_eq!(rewound.memos.last_id, None);
}

#[test]
fn monthly_markdown_mirror_format_and_cross_month_attachment_path() {
    let att_id = "01JFATT0000000000000000001".to_string();
    let ref_id = "01JFREF0000000000000000001".to_string();
    let memo1 = RemoteMemo {
        id: "01JFMEMO000000000000000002".into(),
        content: "#订阅\n- Google AI Pro - $20/month\n参考 @memo:01JFREF0000000000000000001".into(),
        content_hash: "h1".into(),
        tags: vec!["订阅".into()],
        referenced_ids: vec![ref_id.clone()],
        annotation_of: None,
        attachment_ids: vec![att_id.clone()],
        is_pinned: false,
        is_starred: false,
        review_excluded: false,
        flag_updated_at: FlagUpdatedAt::default(),
        last_reviewed_at: None,
        prev_reviewed_at: None,
        // 2026-12-12 11:09:00 Pacific/Auckland (NZDT UTC+13) == 2026-12-11T22:09:00Z
        created_at: "2026-12-11T22:09:00.000Z".into(),
        updated_at: "2026-12-11T22:09:00.000Z".into(),
        server_updated_at: "2026-12-11T22:09:01.000Z".into(),
        deleted_at: None,
        purged_at: None,
        source: MemoSource::Manual,
        embedding_i8: None,
        embedding_content_hash: None,
    };
    let memo2 = RemoteMemo {
        id: "01JFMEMO000000000000000001".into(),
        content: "旧一条卡片 #工具".into(),
        content_hash: "h2".into(),
        tags: vec!["工具".into()],
        referenced_ids: vec![],
        annotation_of: None,
        attachment_ids: vec![],
        is_pinned: false,
        is_starred: false,
        review_excluded: false,
        flag_updated_at: FlagUpdatedAt::default(),
        last_reviewed_at: None,
        prev_reviewed_at: None,
        // 2026-12-12 10:57:00 Pacific/Auckland (NZDT UTC+13) == 2026-12-11T21:57:00Z
        created_at: "2026-12-11T21:57:00.000Z".into(),
        updated_at: "2026-12-11T21:57:00.000Z".into(),
        server_updated_at: "2026-12-11T21:57:01.000Z".into(),
        deleted_at: None,
        purged_at: None,
        source: MemoSource::Manual,
        embedding_i8: None,
        embedding_content_hash: None,
    };

    let mut atts = HashMap::new();
    // Cross-month attachment (uploaded in 2027-01 while editing a 2026-12 memo!)
    atts.insert(
        att_id.clone(),
        RemoteAttachment {
            id: att_id.clone(),
            memo_id: memo1.id.clone(),
            mime_type: "image/webp".into(),
            width: 800,
            height: 600,
            size_bytes: 12345,
            sha256: "abc".into(),
            drive_file_id: Some("df1".into()),
            thumb_drive_file_id: Some("tf1".into()),
            drive_rel_path: format!("Attachments/2027/01/{att_id}.webp"),
            updated_at: "2027-01-02T00:00:00.000Z".into(),
            server_updated_at: "2027-01-02T00:00:01.000Z".into(),
            deleted_at: None,
        },
    );

    let mut previews = HashMap::new();
    previews.insert(ref_id.clone(), "被引用的原始笔记摘要".into());

    let md = render_monthly_markdown("2026-12", &[memo2, memo1], &atts, &previews, BUCKET_TIMEZONE);

    assert!(md.starts_with("# 2026-12\n\n## 2026-12-12 11:09:00 <!-- id:01JFMEMO000000000000000002 -->\n"));
    assert!(md.contains("<!-- ref:01JFREF0000000000000000001 被引用的原始笔记摘要 -->"));
    // Must use attachment.drive_rel_path (2027/01), NOT memo's created_at month (2026/12)!
    assert!(md.contains(&format!("![img](../../Attachments/2027/01/{att_id}.webp)")));
    assert!(md.contains("\n---\n\n## 2026-12-12 10:57:00 <!-- id:01JFMEMO000000000000000001 -->\n"));
}

fn sample_png() -> Vec<u8> {
    use image::{ImageBuffer, Rgba};
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(64, 48, |x, y| Rgba([(x * 3) as u8, (y * 5) as u8, 90, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Simulate the server accepting every pending outbox entry.
fn ack_all(store: &CoolDogStore) {
    while let Some((_, seq)) = store.build_push_batch("Win-A", None).unwrap() {
        store.ack_push_response(seq, &SyncPushResponse::default()).unwrap();
    }
}

fn remote_tombstone(id: &str) -> RemoteMemo {
    RemoteMemo {
        id: id.to_string(),
        content: String::new(),
        content_hash: String::new(),
        tags: vec![],
        referenced_ids: vec![],
        annotation_of: None,
        attachment_ids: vec![],
        is_pinned: false,
        is_starred: false,
        review_excluded: false,
        flag_updated_at: FlagUpdatedAt::default(),
        last_reviewed_at: None,
        prev_reviewed_at: None,
        created_at: "2026-12-01T00:00:00.000Z".into(),
        updated_at: "2026-12-12T09:00:00.000Z".into(),
        server_updated_at: "2026-12-12T09:00:00.000Z".into(),
        deleted_at: Some("2026-12-12T09:00:00.000Z".into()),
        purged_at: Some("2026-12-12T09:00:00.000Z".into()),
        source: MemoSource::Manual,
        embedding_i8: None,
        embedding_content_hash: None,
    }
}

#[test]
fn trashed_memo_keeps_unuploaded_attachment_until_purged() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();
    let att = store.stage_attachment(&sample_png()).unwrap();
    let memo = store
        .create_memo(CreateMemoInput {
            content: "带图卡片 #trash".into(),
            attachment_ids: vec![att.id.clone()],
            ..Default::default()
        })
        .unwrap();
    let local = att.local_path.clone().unwrap();
    // Not uploadable until the memo that attaches it has been pushed.
    assert!(store.list_pending_attachment_uploads(10).unwrap().is_empty());

    // Moving to the trash must neither delete the local image nor cancel its upload.
    store.soft_delete_memo(&memo.memo.id).unwrap();
    ack_all(&store);
    let pending = store.list_pending_attachment_uploads(10).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(std::path::Path::new(&local).exists());

    // After restoring, the image is still there and still queued.
    store.restore_memo(&memo.memo.id).unwrap();
    ack_all(&store);
    assert_eq!(store.list_pending_attachment_uploads(10).unwrap().len(), 1);
    assert!(store.read_attachment_bytes(&att.id, false).is_ok());

    // Only purging abandons the upload.
    store.purge_memo(&memo.memo.id).unwrap();
    assert!(store.list_pending_attachment_uploads(10).unwrap().is_empty());
    assert!(!std::path::Path::new(&local).exists());
}

#[test]
fn push_ack_applies_untouched_server_records_unless_edited_again() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();
    let a = store
        .create_memo(CreateMemoInput { content: "另一端已彻底删除".into(), ..Default::default() })
        .unwrap()
        .memo
        .id;
    let b = store
        .create_memo(CreateMemoInput { content: "推送期间又被编辑".into(), ..Default::default() })
        .unwrap()
        .memo
        .id;
    let (batch, pushed_seq) = store.build_push_batch("Win-B", None).unwrap().unwrap();
    // Edit `b` while the push is in flight.
    store.toggle_star(&b).unwrap();

    let ignored = |seq: i64, id: &str| PushItemResult {
        local_seq: seq,
        entity_type: "memos".into(),
        entity_id: id.to_string(),
        status: PushItemStatus::IgnoredTombstone,
        server_updated_at: Some("2026-12-12T09:00:00.000Z".into()),
        conflict_copy_id: None,
    };
    let resp = SyncPushResponse {
        results: vec![
            ignored(batch.mutations[0].local_seq, &a),
            ignored(batch.mutations[1].local_seq, &b),
        ],
        server_memos: vec![remote_tombstone(&a), remote_tombstone(&b)],
        ..Default::default()
    };
    let ack = store.ack_push_response(pushed_seq, &resp).unwrap();

    assert_eq!(ack.server_records_applied, 1);
    assert!(store.get_memo(&a).unwrap().memo.purged_at.is_some());
    // `b` has a newer pending edit: the next push resolves it against the tombstone.
    assert!(store.get_memo(&b).unwrap().memo.purged_at.is_none());
    assert_eq!(store.count_pending_outbox().unwrap(), 1);
}

#[test]
fn full_resync_rebuilds_outbox_from_local_state() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();
    let att = store.stage_attachment(&sample_png()).unwrap();
    let active = store
        .create_memo(CreateMemoInput {
            content: "保留的卡片 #迁移".into(),
            attachment_ids: vec![att.id.clone()],
            created_at: Some("2026-11-02T03:04:05.000Z".into()),
            ..Default::default()
        })
        .unwrap()
        .memo
        .id;
    let purged = store
        .create_memo(CreateMemoInput { content: "已删除".into(), ..Default::default() })
        .unwrap()
        .memo
        .id;
    store.purge_memo(&purged).unwrap();
    store.toggle_tag_pin("迁移").unwrap();
    store.set_setting("review.daily_count", &serde_json::json!(8)).unwrap();
    store
        .mark_attachment_uploaded(&att.id, "old-fid", "old-tid", Some("2026-12-01T00:00:00.000Z"))
        .unwrap();
    ack_all(&store);
    assert!(store.list_pending_attachment_uploads(10).unwrap().is_empty());

    let enqueued = store.prepare_full_resync().unwrap();
    assert_eq!(enqueued, 4);

    let outbox = store.list_outbox(100).unwrap();
    let find = |id: &str| outbox.iter().find(|e| e.entity_id == id).unwrap();
    let create = find(&active);
    assert_eq!(create.op_type, "create");
    let payload: serde_json::Value = serde_json::from_str(&create.payload_json).unwrap();
    assert_eq!(payload["created_at"], "2026-11-02T03:04:05.000Z");
    assert_eq!(payload["add_attachment_ids"], serde_json::json!([att.id.clone()]));
    assert_eq!(find(&purged).op_type, "purge");
    assert_eq!(find("迁移").entity_type, "tags");
    assert_eq!(find("review.daily_count").entity_type, "settings");

    // Uploaded images with a local copy are re-uploaded to the new server (after their memo is
    // pushed); cursors start over.
    assert!(store.get_attachment(&att.id).unwrap().drive_file_id.is_none());
    ack_all(&store);
    assert_eq!(store.list_pending_attachment_uploads(10).unwrap().len(), 1);
    assert_eq!(store.get_sync_cursors(0).unwrap(), SyncCursors::default());
}

#[test]
fn deterministic_ulid_is_stable_per_seed() {
    use core_rs::time::deterministic_ulid;
    let a = deterministic_ulid(1_765_500_000_000, b"device|memo|7");
    assert_eq!(a, deterministic_ulid(1_765_500_000_000, b"device|memo|7"));
    assert_ne!(a, deterministic_ulid(1_765_500_000_000, b"device|memo|8"));
    assert_eq!(a.len(), 26);
    assert!(core_rs::parse_content(&format!("@memo:{a}")).referenced_ids == vec![a.clone()]);
}

#[test]
fn cursor_never_regresses_and_tombstone_cannot_resurrect_and_traversal_rejected() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // 1. Seed a memo and purge it locally.
    let m = store
        .create_memo(CreateMemoInput {
            content: "将被永久清除 #test".into(),
            ..Default::default()
        })
        .unwrap();
    store.purge_memo(&m.memo.id).unwrap();
    ack_all(&store);

    // 2. Apply a stale remote snapshot with purged_at = None -> MUST NOT resurrect!
    let stale_pull = SyncPullResponse {
        memos: vec![RemoteMemo {
            id: m.memo.id.clone(),
            content: "试图复活的内容".into(),
            content_hash: content_hash("试图复活的内容"),
            tags: vec![],
            referenced_ids: vec![],
            annotation_of: None,
            attachment_ids: vec![],
            is_pinned: false,
            is_starred: false,
            review_excluded: false,
            flag_updated_at: FlagUpdatedAt::default(),
            last_reviewed_at: None,
            prev_reviewed_at: None,
            created_at: "2026-12-01T00:00:00.000Z".into(),
            updated_at: "2026-12-12T10:00:00.000Z".into(),
            server_updated_at: "2026-12-12T10:00:10.000Z".into(),
            deleted_at: None,
            purged_at: None,
            source: MemoSource::Manual,
            embedding_i8: None,
            embedding_content_hash: None,
        }],
        next_cursors: SyncCursors {
            memos: SyncCursor {
                server_updated_at: Some("2026-12-12T10:00:10.000Z".into()),
                last_id: Some(m.memo.id.clone()),
            },
            ..Default::default()
        },
        ..Default::default()
    };
    store.apply_pull_response(&stale_pull).unwrap();
    assert!(store.get_memo(&m.memo.id).unwrap().memo.purged_at.is_some());

    // 3. Idle pull echoing a 5-second rewound cursor MUST NOT regress stored cursor.
    let idle_pull = SyncPullResponse {
        next_cursors: SyncCursors {
            memos: SyncCursor {
                server_updated_at: Some("2026-12-12T10:00:05.000Z".into()),
                last_id: None,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    store.apply_pull_response(&idle_pull).unwrap();
    let cur = store.get_sync_cursors(0).unwrap();
    assert_eq!(
        cur.memos.server_updated_at.as_deref(),
        Some("2026-12-12T10:00:10.000Z")
    );
    assert_eq!(cur.memos.last_id.as_deref(), Some(m.memo.id.as_str()));

    // 4. Path traversal attachment IDs must be rejected on cache write.
    assert!(store
        .cache_downloaded_attachment("../../evil", false, b"abc")
        .is_err());
}
