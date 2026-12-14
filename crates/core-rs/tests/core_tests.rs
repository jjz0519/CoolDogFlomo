use std::path::PathBuf;

use core_rs::{
    parse_content, rewrite_tag_in_content, CoolDogStore, CreateMemoInput, ListMemosQuery,
    MemoSortOrder, MemoSource, MemoViewFilter, ReviewRule, UpdateMemoInput,
};
use image::{ImageBuffer, Rgba};
use serde::Deserialize;
use tempfile::TempDir;

#[derive(Debug, Deserialize)]
struct SharedSuite {
    cases: Vec<SharedCase>,
}

#[derive(Debug, Deserialize)]
struct SharedCase {
    name: String,
    input: String,
    expected_explicit_tags: Vec<String>,
    expected_expanded_tags: Vec<String>,
    expected_refs: Vec<String>,
}

#[test]
fn shared_tag_and_ref_syntax_suite() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let suite_path = manifest_dir.join("../../shared/tag-syntax-tests.json");
    let raw = std::fs::read_to_string(&suite_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", suite_path.display()));
    let suite: SharedSuite = serde_json::from_str(&raw).expect("valid json suite");
    assert!(!suite.cases.is_empty());

    for case in suite.cases {
        let parsed = parse_content(&case.input);
        assert_eq!(
            parsed.explicit_tags, case.expected_explicit_tags,
            "explicit_tags mismatch on case '{}'",
            case.name
        );
        assert_eq!(
            parsed.tags, case.expected_expanded_tags,
            "expanded_tags mismatch on case '{}'",
            case.name
        );
        assert_eq!(
            parsed.referenced_ids, case.expected_refs,
            "referenced_ids mismatch on case '{}'",
            case.name
        );
    }
}

#[test]
fn rewrite_tag_respects_code_and_urls() {
    let content = "看看 #工作 和 #工作/项目A，保留 `#工作` 和 https://x.com/#工作 以及\n```\n#工作/项目A\n```";
    let (rewritten, changed) = rewrite_tag_in_content(content, "工作", "事业");
    assert!(changed);
    assert_eq!(
        rewritten,
        "看看 #事业 和 #事业/项目A，保留 `#工作` 和 https://x.com/#工作 以及\n```\n#工作/项目A\n```"
    );
}

#[test]
fn memo_crud_tags_refs_annotations_and_trash() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // Create first memo
    let m1 = store
        .create_memo(CreateMemoInput {
            content: "第一条想法 #工作/项目A #AI".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(m1.memo.tags, vec!["AI", "工作", "工作/项目A"]);

    // Create memo referencing m1
    let m2 = store
        .create_memo(CreateMemoInput {
            content: format!("延展思考 @memo:{} #工作/项目B", m1.memo.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(m2.references.len(), 1);
    assert_eq!(m2.references[0].id, m1.memo.id);
    assert!(!m2.references[0].is_deleted);

    // Create annotation on m1
    let ann = store
        .create_memo(CreateMemoInput {
            content: "这是针对第一条的批注 #复盘".into(),
            annotation_of: Some(m1.memo.id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(ann.annotation_parent.as_ref().unwrap().id, m1.memo.id);

    // Reload m1 and verify backlinks & annotations
    let m1_reloaded = store.get_memo(&m1.memo.id).unwrap();
    assert_eq!(m1_reloaded.backlinks.len(), 1);
    assert_eq!(m1_reloaded.backlinks[0].id, m2.memo.id);
    assert_eq!(m1_reloaded.annotations.len(), 1);
    assert_eq!(m1_reloaded.annotations[0].id, ann.memo.id);

    // Parent tag filter `#工作` aggregates `#工作/项目A` and `#工作/项目B`
    let work_memos = store
        .list_memos(&ListMemosQuery {
            tags: vec!["工作".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(work_memos.len(), 2);

    // Multi-tag AND filter
    let narrow = store
        .list_memos(&ListMemosQuery {
            tags: vec!["工作".into(), "AI".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(narrow.len(), 1);
    assert_eq!(narrow[0].memo.id, m1.memo.id);

    // Pin & Star with field-level flag_updated_at
    let m1_pinned = store.toggle_pin(&m1.memo.id).unwrap();
    assert!(m1_pinned.memo.is_pinned);
    assert!(m1_pinned.memo.flag_updated_at.is_pinned.is_some());
    let m1_starred = store.toggle_star(&m1.memo.id).unwrap();
    assert!(m1_starred.memo.is_starred);
    assert!(m1_starred.memo.flag_updated_at.is_starred.is_some());

    // Soft-delete m2 -> excluded from m1 backlinks!
    store.soft_delete_memo(&m2.memo.id).unwrap();
    let m1_after_del = store.get_memo(&m1.memo.id).unwrap();
    assert!(m1_after_del.backlinks.is_empty());

    // Trash view shows m2
    let trash = store
        .list_memos(&ListMemosQuery {
            view: MemoViewFilter::Trash,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].memo.id, m2.memo.id);

    // Restore m2 -> backlink returns
    store.restore_memo(&m2.memo.id).unwrap();
    let m1_after_restore = store.get_memo(&m1.memo.id).unwrap();
    assert_eq!(m1_after_restore.backlinks.len(), 1);

    // Soft-delete & purge m1 -> m2 reference shows deleted placeholder, tombstone remains
    store.soft_delete_memo(&m1.memo.id).unwrap();
    store.purge_memo(&m1.memo.id).unwrap();
    let m2_after_purge = store.get_memo(&m2.memo.id).unwrap();
    assert!(m2_after_purge.references[0].is_deleted);
    assert!(m2_after_purge.references[0].is_purged);
    assert_eq!(m2_after_purge.references[0].content_preview, "原卡片已删除");
}

#[test]
fn hybrid_fts5_and_short_term_search() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    store
        .create_memo(CreateMemoInput {
            content: "Rust 本地优先架构配合 SQLite FTS5 非常快 #技术".into(),
            ..Default::default()
        })
        .unwrap();
    store
        .create_memo(CreateMemoInput {
            content: "今天买了一杯 100% 纯美式咖啡_测试".into(),
            ..Default::default()
        })
        .unwrap();

    // >= 3 chars Chinese trigram FTS5
    let r1 = store
        .list_memos(&ListMemosQuery {
            search: Some("本地优先".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r1.len(), 1);

    // < 3 chars fallback LIKE + >= 3 chars FTS5 intersection
    let r2 = store
        .list_memos(&ListMemosQuery {
            search: Some("快 SQLite".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r2.len(), 1);

    // Escaped `%` and `_` in short LIKE terms
    let r3 = store
        .list_memos(&ListMemosQuery {
            search: Some("%".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r3.len(), 1);

    let r4 = store
        .list_memos(&ListMemosQuery {
            search: Some("_".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r4.len(), 1);
}

#[test]
fn tag_rename_pin_and_review_rules_migration() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    let m = store
        .create_memo(CreateMemoInput {
            content: "测试 #旧标签/子类 和 `#旧标签`".into(),
            ..Default::default()
        })
        .unwrap();

    assert!(store.toggle_tag_pin("旧标签").unwrap());
    store
        .set_review_rule(&ReviewRule {
            daily_count: 6,
            range: "all".into(),
            tag_whitelist: vec![],
            tag_blacklist: vec!["旧标签".into(), "旧标签/子类".into()],
        })
        .unwrap();

    let affected = store.rename_tag("旧标签", "新标签").unwrap();
    assert_eq!(affected, 1);

    let reloaded = store.get_memo(&m.memo.id).unwrap();
    assert_eq!(reloaded.memo.content, "测试 #新标签/子类 和 `#旧标签`");
    assert_eq!(reloaded.memo.tags, vec!["新标签", "新标签/子类"]);

    let tree = store.get_tag_tree().unwrap();
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].full_path, "新标签");
    assert!(tree[0].is_pinned);

    let rule = store.get_review_rule().unwrap();
    assert_eq!(rule.tag_blacklist, vec!["新标签", "新标签/子类"]);
}

#[test]
fn auckland_bucketing_heatmap_and_date_filter() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // All bucketing is fixed to Pacific/Auckland (NZDT = UTC+13 in December):
    // 2026-12-11T12:30:00.000Z is 2026-12-12 01:30:00 in Pacific/Auckland!
    store
        .create_memo(CreateMemoInput {
            content: "深夜灵感 #夜猫子".into(),
            created_at: Some("2026-12-11T12:30:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    // Under Pacific/Auckland it belongs to 2026-12-12, NOT 2026-12-11
    let dec12 = store
        .list_memos(&ListMemosQuery {
            date: Some("2026-12-12".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(dec12.len(), 1);

    let dec11 = store
        .list_memos(&ListMemosQuery {
            date: Some("2026-12-11".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(dec11.is_empty());

    // Calendar stats aggregates monthly counts & char counts accurately in Pacific/Auckland
    let cal = store.get_calendar_stats().unwrap();
    assert!(cal.available_years.contains(&2026));
    let y2026 = cal.years.iter().find(|y| y.year == 2026).unwrap();
    assert_eq!(y2026.memo_count, 1);
    assert_eq!(y2026.active_days, 1);
    let dec_stats = y2026.months.iter().find(|m| m.month == 12).unwrap();
    assert_eq!(dec_stats.memo_count, 1);
    assert_eq!(dec_stats.char_count, 8); // "深夜灵感#夜猫子" (whitespace excluded)
}

#[test]
fn image_attachment_processing_and_purge() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // Opaque PNG -> lossy JPEG (avoids lossless-WebP bloat on photographs)
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(400, 200, |x, y| Rgba([(x % 255) as u8, (y % 255) as u8, 120, 255]));
    let mut png_bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();

    let att = store.stage_attachment(&png_bytes.into_inner()).unwrap();
    assert_eq!(att.mime_type, "image/jpeg");
    assert_eq!(att.width, 400);
    assert_eq!(att.height, 200);
    assert!(std::path::Path::new(att.local_path.as_ref().unwrap()).exists());
    assert!(std::path::Path::new(att.local_thumb_path.as_ref().unwrap()).exists());

    // Transparent PNG -> lossless WebP (preserves alpha)
    let alpha_img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(64, 64, |x, y| Rgba([100, 150, 200, if x < 32 && y < 32 { 128 } else { 255 }]));
    let mut alpha_bytes = std::io::Cursor::new(Vec::new());
    alpha_img.write_to(&mut alpha_bytes, image::ImageFormat::Png).unwrap();
    let alpha_att = store.stage_attachment(&alpha_bytes.into_inner()).unwrap();
    assert_eq!(alpha_att.mime_type, "image/webp");
    store.cancel_staged_attachment(&alpha_att.id).unwrap();

    let memo = store
        .create_memo(CreateMemoInput {
            content: "带图片的卡片".into(),
            attachment_ids: vec![att.id.clone()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(memo.attachments.len(), 1);

    // Update memo with outbox base_content_hash check
    let old_hash = memo.memo.content_hash.clone();
    let updated = store
        .update_memo(
            &memo.memo.id,
            UpdateMemoInput {
                content: Some("更新后的图片卡片".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_ne!(updated.memo.content_hash, old_hash);

    let outbox = store.list_outbox(50).unwrap();
    let update_entry = outbox.iter().find(|e| e.op_type == "update").unwrap();
    assert_eq!(update_entry.base_content_hash.as_deref(), Some(old_hash.as_str()));

    // Purge cleans up local files
    let path1 = att.local_path.unwrap();
    let path2 = att.local_thumb_path.unwrap();
    store.purge_memo(&memo.memo.id).unwrap();
    assert!(!std::path::Path::new(&path1).exists());
    assert!(!std::path::Path::new(&path2).exists());
}

#[test]
fn daily_review_same_day_stability_and_random_walk() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // Seed several historical memos on different dates and tags
    let dates = [
        ("2025-12-12T04:00:00.000Z", "去年今日的思考 #复盘"),
        ("2026-12-05T04:00:00.000Z", "七天前的想法 #工具"),
        ("2026-11-12T04:00:00.000Z", "三十天前的灵感 #阅读"),
        ("2026-09-10T04:00:00.000Z", "沉睡卡片一号 #生活"),
        ("2026-08-01T04:00:00.000Z", "沉睡卡片二号 #写作"),
        ("2026-07-01T04:00:00.000Z", "应被黑名单过滤 #临时"),
    ];
    for (ts, content) in dates {
        store
            .create_memo(CreateMemoInput {
                content: content.into(),
                created_at: Some(ts.into()),
                ..Default::default()
            })
            .unwrap();
    }

    store
        .set_review_rule(&ReviewRule {
            daily_count: 4,
            range: "all".into(),
            tag_whitelist: vec![],
            tag_blacklist: vec!["临时".into()],
        })
        .unwrap();

    let first = store.get_daily_review().unwrap();
    assert_eq!(first.items.len(), 4);
    assert!(first
        .items
        .iter()
        .all(|item| !item.memo.memo.tags.contains(&"临时".to_string())));

    let first_ids: Vec<String> = first.items.iter().map(|i| i.memo.memo.id.clone()).collect();

    // Mark first card as reviewed today -> same-day pool MUST NOT drift!
    store.mark_reviewed(&first_ids[0]).unwrap();
    let second = store.get_daily_review().unwrap();
    let second_ids: Vec<String> = second.items.iter().map(|i| i.memo.memo.id.clone()).collect();
    assert_eq!(first_ids, second_ids);
    assert!(second.items[0].reviewed_today);

    // Random walk visits distinct memos without repeating
    let mut visited = Vec::new();
    let mut current: Option<String> = None;
    for _ in 0..6 {
        let next = store
            .random_walk_next(&visited, current.as_deref())
            .unwrap()
            .expect("should find unvisited memo");
        assert!(!visited.contains(&next.memo.id));
        visited.push(next.memo.id.clone());
        current = Some(next.memo.id);
    }
    assert!(store
        .random_walk_next(&visited, current.as_deref())
        .unwrap()
        .is_none());
}

#[test]
fn memo_sorting_source_filtering_and_v1_migration() {
    let dir = TempDir::new().unwrap();

    // Simulate an existing v1 database without `source` column
    {
        let db_path = dir.path().join("cooldog.db");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE memos (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                annotation_of TEXT,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                is_starred INTEGER NOT NULL DEFAULT 0,
                review_excluded INTEGER NOT NULL DEFAULT 0,
                flag_updated_at TEXT NOT NULL DEFAULT '{}',
                last_reviewed_at TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                server_updated_at TEXT,
                deleted_at TEXT,
                purged_at TEXT
            );
            INSERT INTO memos (
                id, content, content_hash, created_at, updated_at
            ) VALUES (
                '01LEGACY000000000000000001',
                '旧版本存量卡片',
                'legacyhash',
                '2026-01-01T00:00:00.000Z',
                '2026-01-01T00:00:00.000Z'
            );
            "#,
        )
        .unwrap();
    }

    // Re-open with CoolDogStore -> should auto-migrate and default legacy rows to `manual`
    let store = CoolDogStore::open(dir.path()).unwrap();
    let legacy = store.get_memo("01LEGACY000000000000000001").unwrap();
    assert_eq!(legacy.memo.source, MemoSource::Manual);

    // Create memos with distinct sources and created_at timestamps
    let m_ai = store
        .create_memo(CreateMemoInput {
            content: "AI 生成卡片".into(),
            source: MemoSource::Ai,
            created_at: Some("2026-02-01T00:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    let m_api = store
        .create_memo(CreateMemoInput {
            content: "API 写入卡片".into(),
            source: MemoSource::Api,
            created_at: Some("2026-03-01T00:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    let m_excerpt = store
        .create_memo(CreateMemoInput {
            content: "摘录卡片".into(),
            source: MemoSource::Excerpt,
            created_at: Some("2026-04-01T00:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    // Update `m_ai` so its updated_at becomes the newest
    store
        .update_memo(
            &m_ai.memo.id,
            UpdateMemoInput {
                content: Some("AI 生成卡片（已编辑）".into()),
                ..Default::default()
            },
        )
        .unwrap();

    // 1. CreatedDesc (default)
    let created_desc: Vec<String> = store
        .list_memos(&ListMemosQuery {
            sort: MemoSortOrder::CreatedDesc,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|d| d.memo.id)
        .collect();
    assert_eq!(
        created_desc,
        vec![
            m_excerpt.memo.id.clone(),
            m_api.memo.id.clone(),
            m_ai.memo.id.clone(),
            legacy.memo.id.clone(),
        ]
    );

    // 2. CreatedAsc
    let created_asc: Vec<String> = store
        .list_memos(&ListMemosQuery {
            sort: MemoSortOrder::CreatedAsc,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|d| d.memo.id)
        .collect();
    assert_eq!(
        created_asc,
        vec![
            legacy.memo.id.clone(),
            m_ai.memo.id.clone(),
            m_api.memo.id.clone(),
            m_excerpt.memo.id.clone(),
        ]
    );

    // 3. UpdatedDesc -> m_ai was just edited, so it comes first
    let updated_desc: Vec<String> = store
        .list_memos(&ListMemosQuery {
            sort: MemoSortOrder::UpdatedDesc,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|d| d.memo.id)
        .collect();
    assert_eq!(updated_desc[0], m_ai.memo.id);
    assert_eq!(updated_desc[3], legacy.memo.id);

    // 4. UpdatedAsc -> legacy is oldest updated, m_ai is newest updated
    let updated_asc: Vec<String> = store
        .list_memos(&ListMemosQuery {
            sort: MemoSortOrder::UpdatedAsc,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|d| d.memo.id)
        .collect();
    assert_eq!(updated_asc[0], legacy.memo.id);
    assert_eq!(updated_asc[3], m_ai.memo.id);

    // 5. Source filtering
    let only_ai = store
        .list_memos(&ListMemosQuery {
            source: Some(MemoSource::Ai),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_ai.len(), 1);
    assert_eq!(only_ai[0].memo.id, m_ai.memo.id);

    let only_api = store
        .list_memos(&ListMemosQuery {
            source: Some(MemoSource::Api),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_api.len(), 1);
    assert_eq!(only_api[0].memo.id, m_api.memo.id);

    let only_excerpt = store
        .list_memos(&ListMemosQuery {
            source: Some(MemoSource::Excerpt),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_excerpt.len(), 1);
    assert_eq!(only_excerpt[0].memo.id, m_excerpt.memo.id);

    let only_manual = store
        .list_memos(&ListMemosQuery {
            source: Some(MemoSource::Manual),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_manual.len(), 1);
    assert_eq!(only_manual[0].memo.id, legacy.memo.id);
}

#[test]
fn audit_regressions_created_at_rename_tag_review_and_bounds() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // 1. created_at normalization (+13:00 offset -> canonical UTC .fffZ)
    let m_tz = store
        .create_memo(CreateMemoInput {
            content: "时区规范化 #my_tag/sub".into(),
            created_at: Some("2026-12-12T01:30:00+13:00".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(m_tz.memo.created_at, "2026-12-11T12:30:00.000Z");

    // 2. normalize_tag rejects spaces/punctuation
    assert!(core_rs::normalize_tag("new tag").is_none());
    assert!(core_rs::normalize_tag("a!b").is_none());
    assert!(store.rename_tag("my_tag", "bad tag").is_err());

    // 3. rename_tag handles `_` tags, descendant rename `a` -> `a/b`, and preserves merged pin in outbox
    store.toggle_tag_pin("my_tag/sub").unwrap();
    let renamed = store.rename_tag("my_tag", "my_tag/nested").unwrap();
    assert_eq!(renamed, 1);
    let tree = store.get_tag_tree().unwrap();
    assert!(tree[0].full_path == "my_tag");
    assert_eq!(tree[0].children[0].full_path, "my_tag/nested");
    assert!(tree[0].children[0].children[0].is_pinned);
    assert_eq!(
        tree[0].children[0].children[0].full_path,
        "my_tag/nested/sub"
    );

    // 4. suggest_tags(limit = 0) returns empty
    assert!(store.suggest_tags("", 0).unwrap().is_empty());

    // 5. Invalid tag filter returns 0 memos instead of all memos
    let invalid_tag_list = store
        .list_memos(&ListMemosQuery {
            tags: vec!["invalid tag!".into()],
            ..Default::default()
        })
        .unwrap();
    assert!(invalid_tag_list.is_empty());

    // 6. Calendar stats handles extreme outlier year without OOM
    store
        .create_memo(CreateMemoInput {
            content: "古老卡片 #历史".into(),
            created_at: Some("1990-05-01T00:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    let cal = store.get_calendar_stats().unwrap();
    assert!(cal.available_years.contains(&1990));
    assert!(cal.available_years.len() <= 3);

    // 7. Purged memo cannot be modified by flag/review mutations
    let doomed = store
        .create_memo(CreateMemoInput {
            content: "待彻底删除".into(),
            ..Default::default()
        })
        .unwrap();
    store.purge_memo(&doomed.memo.id).unwrap();
    assert!(store.toggle_pin(&doomed.memo.id).is_err());
    assert!(store.toggle_star(&doomed.memo.id).is_err());
    assert!(store.set_review_excluded(&doomed.memo.id, true).is_err());
    assert!(store.mark_reviewed(&doomed.memo.id).is_err());
}

#[test]
fn month_heatmap_queries_arbitrary_months_and_validates_bounds() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    store
        .create_memo(CreateMemoInput {
            content: "二月记录".into(),
            created_at: Some("2024-02-29T00:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    store
        .create_memo(CreateMemoInput {
            content: "十一月记录一".into(),
            created_at: Some("2026-11-10T01:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    store
        .create_memo(CreateMemoInput {
            content: "十一月记录二".into(),
            created_at: Some("2026-11-10T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    // Leap-year February should have 29 days and include the 2024-02-29 memo
    let feb_2024 = store.get_month_heatmap(2024, 2).unwrap();
    assert_eq!(feb_2024.year, 2024);
    assert_eq!(feb_2024.month, 2);
    assert_eq!(feb_2024.days.len(), 29);
    assert_eq!(feb_2024.memo_count, 1);
    assert_eq!(feb_2024.active_days, 1);

    // November 2026 should count both memos on the same active day
    let nov_2026 = store.get_month_heatmap(2026, 11).unwrap();
    assert_eq!(nov_2026.year, 2026);
    assert_eq!(nov_2026.month, 11);
    assert_eq!(nov_2026.days.len(), 30);
    assert_eq!(nov_2026.memo_count, 2);
    assert_eq!(nov_2026.active_days, 1);

    // Empty month returns zero counts with full calendar days
    let oct_2026 = store.get_month_heatmap(2026, 10).unwrap();
    assert_eq!(oct_2026.days.len(), 31);
    assert_eq!(oct_2026.memo_count, 0);
    assert_eq!(oct_2026.active_days, 0);

    // Out-of-range month/year rejected cleanly
    assert!(store.get_month_heatmap(2026, 0).is_err());
    assert!(store.get_month_heatmap(2026, 13).is_err());
    assert!(store.get_month_heatmap(1969, 12).is_err());
}

#[test]
fn test_heatmap_dot_count_scales_with_memos_and_chars() {
    use core_rs::heatmap_dot_count;

    assert_eq!(heatmap_dot_count(0, 0), 0);
    assert_eq!(heatmap_dot_count(0, 500), 0);
    assert_eq!(heatmap_dot_count(1, 20), 1);
    assert_eq!(heatmap_dot_count(1, 150), 2);
    assert_eq!(heatmap_dot_count(1, 300), 3);
    assert_eq!(heatmap_dot_count(1, 600), 4);
    assert_eq!(heatmap_dot_count(1, 1200), 5);
    assert_eq!(heatmap_dot_count(2, 10), 2);
    assert_eq!(heatmap_dot_count(3, 10), 3);
    assert_eq!(heatmap_dot_count(5, 10), 4);
    assert_eq!(heatmap_dot_count(8, 10), 5);

    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // Long single memo on 2026-08-05 (Pacific/Auckland) -> 1 memo, 300 chars -> 3 dots
    let long_body = "字".repeat(300);
    store
        .create_memo(CreateMemoInput {
            content: long_body,
            created_at: Some("2026-08-05T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    let aug = store.get_month_heatmap(2026, 8).unwrap();
    let day5 = aug.days.iter().find(|d| d.date == "2026-08-05").unwrap();
    assert_eq!(day5.count, 1);
    assert_eq!(day5.char_count, 300);
    assert_eq!(day5.dot_count, 3);

    let day1 = aug.days.iter().find(|d| d.date == "2026-08-01").unwrap();
    assert_eq!(day1.count, 0);
    assert_eq!(day1.char_count, 0);
    assert_eq!(day1.dot_count, 0);
}



