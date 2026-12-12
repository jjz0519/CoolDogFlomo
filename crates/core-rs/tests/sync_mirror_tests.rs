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
            created_at: "2026-12-12T08:00:00.000Z".into(),
            updated_at: "2026-12-12T08:00:00.000Z".into(),
            server_updated_at: "2026-12-12T08:00:10.000Z".into(),
            deleted_at: None,
            purged_at: None,
            source: MemoSource::Manual,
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
        // 2026-12-12 11:09:00 Pacific/Auckland (NZDT UTC+13) == 2026-12-11T22:09:00Z
        created_at: "2026-12-11T22:09:00.000Z".into(),
        updated_at: "2026-12-11T22:09:00.000Z".into(),
        server_updated_at: "2026-12-11T22:09:01.000Z".into(),
        deleted_at: None,
        purged_at: None,
        source: MemoSource::Manual,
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
        // 2026-12-12 10:57:00 Pacific/Auckland (NZDT UTC+13) == 2026-12-11T21:57:00Z
        created_at: "2026-12-11T21:57:00.000Z".into(),
        updated_at: "2026-12-11T21:57:00.000Z".into(),
        server_updated_at: "2026-12-11T21:57:01.000Z".into(),
        deleted_at: None,
        purged_at: None,
        source: MemoSource::Manual,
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
