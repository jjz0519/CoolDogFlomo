use std::path::PathBuf;

use core_rs::{
    parse_content, rewrite_tag_in_content, CoolDogStore, CreateMemoInput, ListMemosQuery,
    MemoViewFilter, ReviewRule, UpdateMemoInput,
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
fn timezone_heatmap_and_date_filter() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // Default reads system timezone and parses validly
    assert!(store.is_using_system_timezone().unwrap());
    let sys_tz = store.get_timezone_name().unwrap();
    assert!(!sys_tz.is_empty());

    // Explicitly switch to Asia/Shanghai (+08:00):
    // 2026-12-11T17:30:00.000Z is 2026-12-12 01:30:00 in Asia/Shanghai!
    store.set_timezone("Asia/Shanghai").unwrap();
    assert!(!store.is_using_system_timezone().unwrap());
    store
        .create_memo(CreateMemoInput {
            content: "深夜灵感 #夜猫子".into(),
            created_at: Some("2026-12-11T17:30:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    // Under Asia/Shanghai it belongs to 2026-12-12, NOT 2026-12-11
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

    // Calendar stats aggregates monthly counts & char counts accurately
    let cal = store.get_calendar_stats().unwrap();
    assert!(cal.available_years.contains(&2026));
    let y2026 = cal.years.iter().find(|y| y.year == 2026).unwrap();
    assert_eq!(y2026.memo_count, 1);
    assert_eq!(y2026.active_days, 1);
    let dec_stats = y2026.months.iter().find(|m| m.month == 12).unwrap();
    assert_eq!(dec_stats.memo_count, 1);
    assert_eq!(dec_stats.char_count, 8); // "深夜灵感#夜猫子" (whitespace excluded)

    // Switch timezone to UTC -> now belongs to 2026-12-11!
    store.set_timezone("UTC").unwrap();
    let dec11_utc = store
        .list_memos(&ListMemosQuery {
            date: Some("2026-12-11".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(dec11_utc.len(), 1);

    // Reset back to system timezone
    store.set_timezone("system").unwrap();
    assert!(store.is_using_system_timezone().unwrap());
}

#[test]
fn image_attachment_processing_and_purge() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open(dir.path()).unwrap();

    // Generate a tiny in-memory PNG
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(400, 200, |x, y| Rgba([(x % 255) as u8, (y % 255) as u8, 120, 255]));
    let mut png_bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();

    let att = store.stage_attachment(&png_bytes.into_inner()).unwrap();
    assert_eq!(att.mime_type, "image/webp");
    assert_eq!(att.width, 400);
    assert_eq!(att.height, 200);
    assert!(std::path::Path::new(att.local_path.as_ref().unwrap()).exists());
    assert!(std::path::Path::new(att.local_thumb_path.as_ref().unwrap()).exists());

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

