use chrono::Duration;
use core_rs::embedding::{
    cosine_similarity_f32_i8, cosine_similarity_i8, decode_embedding_b64, encode_embedding_b64,
    quantize_f32_to_i8, EMBEDDING_DIM,
};
use core_rs::time::{format_utc_iso, today_in_tz};
use core_rs::{
    content_hash, CoolDogStore, CreateMemoInput, FlagUpdatedAt, HybridSearchMatchKind,
    InlineEmbeddingAck, ListMemosQuery, MemoSource, PushItemResult, PushItemStatus, RemoteMemo,
    ReviewRule, SyncPullResponse, SyncPushResponse, UpdateMemoInput, WalkCandidateSource,
    BUCKET_TIMEZONE,
};
use tempfile::TempDir;

fn unit_vec(primary_idx: usize, secondary_idx: Option<(usize, f32)>) -> Vec<u8> {
    let mut raw = vec![0.0f32; EMBEDDING_DIM];
    raw[primary_idx % EMBEDDING_DIM] = 1.0;
    if let Some((idx, weight)) = secondary_idx {
        raw[idx % EMBEDDING_DIM] += weight;
    }
    quantize_f32_to_i8(&raw).unwrap()
}

#[test]
fn quantization_accuracy_base64_and_validation() {
    // Reject wrong dimension, NaN, and all-zero
    assert!(quantize_f32_to_i8(&[1.0; 128]).is_err());
    let mut nan_vec = vec![0.1f32; EMBEDDING_DIM];
    nan_vec[5] = f32::NAN;
    assert!(quantize_f32_to_i8(&nan_vec).is_err());
    assert!(quantize_f32_to_i8(&vec![0.0f32; EMBEDDING_DIM]).is_err());

    // Deterministic synthetic vectors to verify quantization preserves cosine similarity within < 0.005
    let mut a = vec![0.0f32; EMBEDDING_DIM];
    let mut b = vec![0.0f32; EMBEDDING_DIM];
    for i in 0..EMBEDDING_DIM {
        a[i] = ((i as f32 * 0.37).sin()) + 0.1 * ((i as f32 * 0.13).cos());
        b[i] = ((i as f32 * 0.37).sin()) * 0.7 + ((i as f32 * 0.89).cos()) * 0.4;
    }
    let dot_f32: f64 = a.iter().zip(&b).map(|(&x, &y)| (x as f64) * (y as f64)).sum();
    let na: f64 = a.iter().map(|&x| (x as f64).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|&x| (x as f64).powi(2)).sum::<f64>().sqrt();
    let exact_cos = (dot_f32 / (na * nb)) as f32;

    let qa = quantize_f32_to_i8(&a).unwrap();
    let qb = quantize_f32_to_i8(&b).unwrap();
    assert_eq!(qa.len(), EMBEDDING_DIM);

    let b64 = encode_embedding_b64(&qa);
    assert_eq!(decode_embedding_b64(&b64).unwrap(), qa);
    assert!(decode_embedding_b64("AAAA").is_err());

    let i8_cos = cosine_similarity_i8(&qa, &qb);
    let mixed_cos = cosine_similarity_f32_i8(&a, &qb);
    assert!(
        (exact_cos - i8_cos).abs() < 0.005,
        "exact={exact_cos}, i8={i8_cos}"
    );
    assert!(
        (exact_cos - mixed_cos).abs() < 0.005,
        "exact={exact_cos}, mixed={mixed_cos}"
    );
    assert!((cosine_similarity_i8(&qa, &qa) - 1.0).abs() < 1e-5);
}

#[test]
fn inline_push_and_pull_embeddings_sync_and_invalidate_on_edit() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    let created = store
        .create_memo(CreateMemoInput {
            content: "Rust 异步编程笔记 #rust".into(),
            ..Default::default()
        })
        .unwrap();
    let (batch, seq) = store.build_push_batch("Win-A", None).unwrap().unwrap();
    let vec_a = unit_vec(3, None);
    let b64_a = encode_embedding_b64(&vec_a);

    let ack_resp = SyncPushResponse {
        results: vec![PushItemResult {
            local_seq: batch.mutations[0].local_seq,
            entity_type: "memos".into(),
            entity_id: created.memo.id.clone(),
            status: PushItemStatus::Applied,
            server_updated_at: Some("2026-12-14T00:00:01.000Z".into()),
            conflict_copy_id: None,
        }],
        inline_embeddings: vec![InlineEmbeddingAck {
            memo_id: created.memo.id.clone(),
            content_hash: created.memo.content_hash.clone(),
            embedding_i8: b64_a.clone(),
        }],
        ..Default::default()
    };
    store.ack_push_response(seq, &ack_resp).unwrap();

    assert_eq!(store.count_embedded_active_memos().unwrap(), 1);
    assert_eq!(
        store.get_memo_embedding(&created.memo.id).unwrap(),
        Some(vec_a)
    );

    // Editing content invalidates the local embedding immediately
    store
        .update_memo(
            &created.memo.id,
            UpdateMemoInput {
                content: Some("修改后的 Rust 笔记 #rust".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(store.count_embedded_active_memos().unwrap(), 0);
    assert_eq!(store.get_memo_embedding(&created.memo.id).unwrap(), None);

    // Pulling a remote memo with matching embedding_content_hash persists its vector
    let vec_b = unit_vec(7, None);
    let pull_id = "01JFPULL000000000000000001".to_string();
    let pull_content = "云端同步下来的语义卡片 #云端".to_string();
    let pull_hash = content_hash(&pull_content);
    let pull = SyncPullResponse {
        memos: vec![RemoteMemo {
            id: pull_id.clone(),
            content: pull_content,
            content_hash: pull_hash.clone(),
            tags: vec!["云端".into()],
            referenced_ids: vec![],
            annotation_of: None,
            attachment_ids: vec![],
            is_pinned: false,
            is_starred: false,
            review_excluded: false,
            flag_updated_at: FlagUpdatedAt::default(),
            last_reviewed_at: None,
            prev_reviewed_at: None,
            created_at: "2026-12-10T00:00:00.000Z".into(),
            updated_at: "2026-12-10T00:00:00.000Z".into(),
            server_updated_at: "2026-12-14T00:00:05.000Z".into(),
            deleted_at: None,
            purged_at: None,
            source: MemoSource::Manual,
            embedding_i8: Some(encode_embedding_b64(&vec_b)),
            embedding_content_hash: Some(pull_hash),
        }],
        ..Default::default()
    };
    store.apply_pull_response(&pull).unwrap();
    assert_eq!(store.count_embedded_active_memos().unwrap(), 1);
    assert_eq!(store.get_memo_embedding(&pull_id).unwrap(), Some(vec_b));

    // Purging clears the embedding
    store.purge_memo(&pull_id).unwrap();
    assert_eq!(store.count_embedded_active_memos().unwrap(), 0);
}

#[test]
fn hybrid_search_rrf_fusion_filters_and_offline_fallback() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // Card 1: matches BOTH keyword ("咖啡") and semantic vector (axis 10)
    let both_card = store
        .create_memo(CreateMemoInput {
            content: "手冲咖啡萃取参数记录 #生活".into(),
            ..Default::default()
        })
        .unwrap();
    // Card 2: matches KEYWORD only ("咖啡"), orthogonal semantic vector (axis 20)
    let kw_only = store
        .create_memo(CreateMemoInput {
            content: "买了一袋咖啡豆放厨房 #生活".into(),
            ..Default::default()
        })
        .unwrap();
    // Card 3: matches SEMANTIC only (no "咖啡" keyword, mentions "拿铁/浓缩"), very close to axis 10
    let sem_only = store
        .create_memo(CreateMemoInput {
            content: "意式浓缩与澳白拉花技巧 #生活".into(),
            ..Default::default()
        })
        .unwrap();
    // Card 4: semantically close to axis 10, but different tag (#工作) -> must be filtered out when tags=["生活"]
    let wrong_tag = store
        .create_memo(CreateMemoInput {
            content: "团队下午茶预算审批 #工作".into(),
            ..Default::default()
        })
        .unwrap();

    store
        .upsert_memo_embedding(
            &both_card.memo.id,
            &both_card.memo.content_hash,
            &unit_vec(10, Some((11, 0.2))),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &kw_only.memo.id,
            &kw_only.memo.content_hash,
            &unit_vec(20, None),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &sem_only.memo.id,
            &sem_only.memo.content_hash,
            &unit_vec(10, Some((12, 0.1))),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &wrong_tag.memo.id,
            &wrong_tag.memo.content_hash,
            &unit_vec(10, None),
        )
        .unwrap();

    let query_vec = unit_vec(10, None);
    let q = ListMemosQuery {
        search: Some("咖啡".into()),
        tags: vec!["生活".into()],
        ..Default::default()
    };

    // Offline fallback (no query vector): only keyword matches returned
    let offline = store.hybrid_search(&q, None).unwrap();
    assert!(!offline.semantic_used);
    assert_eq!(offline.embedded_memo_count, 4);
    assert_eq!(offline.hits.len(), 2);
    assert!(offline
        .hits
        .iter()
        .all(|h| h.match_kind == HybridSearchMatchKind::Keyword));

    // Hybrid RRF: `both_card` must rank #1, `sem_only` must surface, `wrong_tag` excluded by tag filter
    let hybrid = store.hybrid_search(&q, Some(&query_vec)).unwrap();
    assert!(hybrid.semantic_used);
    assert_eq!(hybrid.hits.len(), 3);
    assert_eq!(hybrid.hits[0].memo.memo.id, both_card.memo.id);
    assert_eq!(hybrid.hits[0].match_kind, HybridSearchMatchKind::Both);
    assert!(hybrid.hits[0].semantic_score.unwrap() > 0.9);

    let ids: Vec<&str> = hybrid.hits.iter().map(|h| h.memo.memo.id.as_str()).collect();
    assert!(ids.contains(&kw_only.memo.id.as_str()));
    assert!(ids.contains(&sem_only.memo.id.as_str()));
    assert!(!ids.contains(&wrong_tag.memo.id.as_str()));
    let sem_hit = hybrid
        .hits
        .iter()
        .find(|h| h.memo.memo.id == sem_only.memo.id)
        .unwrap();
    assert_eq!(sem_hit.match_kind, HybridSearchMatchKind::Semantic);
    assert!(sem_hit.semantic_score.unwrap() > 0.9);
}

#[test]
fn hybrid_keyword_track_ranks_by_relevance_not_pinned_recency() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // Pinned and newest, but mentions the keyword only once in a long, unrelated note.
    let relevant = store
        .create_memo(CreateMemoInput {
            content: "咖啡豆烘焙度对比：咖啡豆浅烘偏酸，咖啡豆深烘偏苦".into(),
            ..Default::default()
        })
        .unwrap();
    let pinned_weak = store
        .create_memo(CreateMemoInput {
            content: "周末计划：整理书架、修自行车、给阳台的花换盆、顺路买一包咖啡豆、晚上看电影、写周报、预约体检、给家里打电话".into(),
            is_pinned: true,
            ..Default::default()
        })
        .unwrap();
    for memo in [&relevant, &pinned_weak] {
        store
            .upsert_memo_embedding(&memo.memo.id, &memo.memo.content_hash, &unit_vec(30, None))
            .unwrap();
    }

    // Query vector orthogonal to both docs: the semantic track is empty, so the fused order is
    // exactly the keyword track order.
    let q = ListMemosQuery {
        search: Some("咖啡豆".into()),
        ..Default::default()
    };
    let resp = store.hybrid_search(&q, Some(&unit_vec(90, None))).unwrap();
    assert!(resp.semantic_used);
    let ids: Vec<&str> = resp.hits.iter().map(|h| h.memo.memo.id.as_str()).collect();
    assert_eq!(ids, vec![relevant.memo.id.as_str(), pinned_weak.memo.id.as_str()]);
}

#[test]
fn has_embedded_active_memos_ignores_stale_and_trashed_vectors() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();
    assert!(!store.has_embedded_active_memos().unwrap());

    let memo = store
        .create_memo(CreateMemoInput {
            content: "向量存在性探测".into(),
            ..Default::default()
        })
        .unwrap();
    // A vector for an outdated content hash does not count.
    store
        .upsert_memo_embedding(&memo.memo.id, "stale-hash", &unit_vec(1, None))
        .unwrap();
    assert!(!store.has_embedded_active_memos().unwrap());

    store
        .upsert_memo_embedding(&memo.memo.id, &memo.memo.content_hash, &unit_vec(1, None))
        .unwrap();
    assert!(store.has_embedded_active_memos().unwrap());

    store.soft_delete_memo(&memo.memo.id).unwrap();
    assert!(!store.has_embedded_active_memos().unwrap());
}

#[test]
fn two_processes_writing_the_same_wal_database_never_fail_busy() {
    // Desktop app and `cooldog` CLI open separate connections to the same data dir. Pull apply
    // reads before it writes; with deferred transactions a commit from the other connection in
    // between fails instantly with SQLITE_BUSY instead of waiting on busy_timeout.
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().to_path_buf();
    CoolDogStore::open(&data_dir).unwrap();
    const ROUNDS: usize = 150;

    let cli_dir = data_dir.clone();
    let cli = std::thread::spawn(move || {
        let store = CoolDogStore::open(&cli_dir).unwrap();
        for i in 0..ROUNDS {
            store
                .create_memo(CreateMemoInput {
                    content: format!("CLI 追加卡片 {i}"),
                    ..Default::default()
                })
                .unwrap();
        }
    });
    let desktop_dir = data_dir.clone();
    let desktop = std::thread::spawn(move || {
        let store = CoolDogStore::open(&desktop_dir).unwrap();
        for i in 0..ROUNDS {
            let content = format!("云端拉取卡片 {i}");
            let resp = SyncPullResponse {
                memos: vec![RemoteMemo {
                    id: format!("01JFCONC{i:018}"),
                    content_hash: content_hash(&content),
                    content,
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
                    created_at: "2026-12-10T00:00:00.000Z".into(),
                    updated_at: "2026-12-10T00:00:00.000Z".into(),
                    server_updated_at: "2026-12-14T00:00:05.000Z".into(),
                    deleted_at: None,
                    purged_at: None,
                    source: MemoSource::Manual,
                    embedding_i8: None,
                    embedding_content_hash: None,
                }],
                ..Default::default()
            };
            store.apply_pull_response(&resp).unwrap();
        }
    });
    cli.join().unwrap();
    desktop.join().unwrap();

    let store = CoolDogStore::open(&data_dir).unwrap();
    assert_eq!(store.get_overview_stats().unwrap().total_memos as usize, ROUNDS * 2);
}

#[test]
fn sync_lock_is_exclusive_across_processes_sharing_a_data_dir() {
    let dir = TempDir::new().unwrap();
    let desktop = CoolDogStore::open(dir.path()).unwrap();
    let cli = CoolDogStore::open(dir.path()).unwrap();

    let held = desktop.try_acquire_sync_lock().unwrap();
    assert!(held.is_some());
    assert!(cli.try_acquire_sync_lock().unwrap().is_none());

    drop(held);
    let cli_lock = cli.try_acquire_sync_lock().unwrap();
    assert!(cli_lock.is_some());
    assert!(desktop.try_acquire_sync_lock().unwrap().is_none());

    // In-memory stores (tests) never contend.
    let mem_dir = TempDir::new().unwrap();
    let mem = CoolDogStore::open_in_memory(mem_dir.path()).unwrap();
    let _a = mem.try_acquire_sync_lock().unwrap().unwrap();
    assert!(mem.try_acquire_sync_lock().unwrap().is_some());
}

#[test]
fn offline_semantic_random_walk_cross_day_cross_tag_and_exclude_rotation() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    // Current card: day 1, tag #rust
    let cur = store
        .create_memo(CreateMemoInput {
            content: "Rust 所有权模型思考 #rust".into(),
            created_at: Some("2026-11-01T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    // Same day, different tag -> should be deprioritized vs strict cross-day cross-tag
    let same_day = store
        .create_memo(CreateMemoInput {
            content: "同日语义相近 #架构".into(),
            created_at: Some("2026-11-01T03:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    // Different day, SAME tag (#rust) -> deprioritized vs strict cross-day cross-tag
    let same_tag = store
        .create_memo(CreateMemoInput {
            content: "跨日但同标签 #rust".into(),
            created_at: Some("2026-11-05T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    // Strict candidate 1: different day, different tag, high similarity
    let strict_1 = store
        .create_memo(CreateMemoInput {
            content: "跨日跨标签高相关 1 #系统".into(),
            created_at: Some("2026-11-10T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();
    // Strict candidate 2: different day, different tag, high similarity
    let strict_2 = store
        .create_memo(CreateMemoInput {
            content: "跨日跨标签高相关 2 #设计".into(),
            created_at: Some("2026-11-12T02:00:00.000Z".into()),
            ..Default::default()
        })
        .unwrap();

    let v_base = unit_vec(40, None);
    store
        .upsert_memo_embedding(&cur.memo.id, &cur.memo.content_hash, &v_base)
        .unwrap();
    store
        .upsert_memo_embedding(
            &same_day.memo.id,
            &same_day.memo.content_hash,
            &unit_vec(40, Some((41, 0.02))),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &same_tag.memo.id,
            &same_tag.memo.content_hash,
            &unit_vec(40, Some((42, 0.03))),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &strict_1.memo.id,
            &strict_1.memo.content_hash,
            &unit_vec(40, Some((43, 0.1))),
        )
        .unwrap();
    store
        .upsert_memo_embedding(
            &strict_2.memo.id,
            &strict_2.memo.content_hash,
            &unit_vec(40, Some((44, 0.2))),
        )
        .unwrap();

    // Ask for 2 candidates: must pick strict_1 and strict_2 first!
    let res1 = store
        .random_walk_candidates(&[cur.memo.id.clone()], &[], Some(&cur.memo.id), 2)
        .unwrap();
    assert!(res1.used_semantic);
    assert!(!res1.exhausted);
    assert_eq!(res1.candidates.len(), 2);
    let first_batch_ids: Vec<String> = res1.candidates.iter().map(|c| c.memo.memo.id.clone()).collect();
    assert!(first_batch_ids.contains(&strict_1.memo.id));
    assert!(first_batch_ids.contains(&strict_2.memo.id));
    assert!(res1
        .candidates
        .iter()
        .all(|c| c.source == WalkCandidateSource::Semantic && c.similarity.is_some()));

    // "换一批" excluding first_batch_ids must surface the relaxed semantic candidates (same_tag / same_day)
    let res2 = store
        .random_walk_candidates(
            &[cur.memo.id.clone()],
            &first_batch_ids,
            Some(&cur.memo.id),
            2,
        )
        .unwrap();
    assert!(res2.used_semantic);
    assert_eq!(res2.candidates.len(), 2);
    let second_ids: Vec<&str> = res2
        .candidates
        .iter()
        .map(|c| c.memo.memo.id.as_str())
        .collect();
    assert!(second_ids.contains(&same_tag.memo.id.as_str()));
    assert!(second_ids.contains(&same_day.memo.id.as_str()));

    // When all cards are visited -> exhausted = true
    let all_ids = vec![
        cur.memo.id.clone(),
        same_day.memo.id.clone(),
        same_tag.memo.id.clone(),
        strict_1.memo.id.clone(),
        strict_2.memo.id.clone(),
    ];
    let res_end = store
        .random_walk_candidates(&all_ids, &[], Some(&cur.memo.id), 3)
        .unwrap();
    assert!(res_end.exhausted);
    assert!(res_end.candidates.is_empty());
}

#[test]
fn daily_review_prev_reviewed_at_prevents_cross_device_drift() {
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let store_a = CoolDogStore::open_in_memory(dir_a.path()).unwrap();
    let store_b = CoolDogStore::open_in_memory(dir_b.path()).unwrap();

    let today = today_in_tz(BUCKET_TIMEZONE);
    let old_created = format_utc_iso(
        (today - Duration::days(25))
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc(),
    );
    let yesterday_review = format_utc_iso(
        core_rs::time::today_start_utc(BUCKET_TIMEZONE) - Duration::hours(12),
    );

    // Seed identical set of 3 dormant cards on Device A and Device B:
    // - card_never_1 & card_never_2: never reviewed before
    // - card_recent: reviewed yesterday (should NOT outrank never-reviewed cards even after being marked reviewed today!)
    let make_remote = |id: &str, text: &str, last_rev: Option<String>, prev_rev: Option<String>| RemoteMemo {
        id: id.to_string(),
        content: text.to_string(),
        content_hash: content_hash(text),
        tags: vec![],
        referenced_ids: vec![],
        annotation_of: None,
        attachment_ids: vec![],
        is_pinned: false,
        is_starred: false,
        review_excluded: false,
        flag_updated_at: FlagUpdatedAt::default(),
        last_reviewed_at: last_rev,
        prev_reviewed_at: prev_rev,
        created_at: old_created.clone(),
        updated_at: old_created.clone(),
        server_updated_at: "2026-12-13T00:00:00.000Z".into(),
        deleted_at: None,
        purged_at: None,
        source: MemoSource::Manual,
        embedding_i8: None,
        embedding_content_hash: None,
    };

    let id_never_1 = "01JFDRV0000000000000000001";
    let id_never_2 = "01JFDRV0000000000000000002";
    let id_recent = "01JFDRV0000000000000000003";

    let initial_pull = SyncPullResponse {
        memos: vec![
            make_remote(id_never_1, "从未回顾 1", None, None),
            make_remote(id_never_2, "从未回顾 2", None, None),
            make_remote(id_recent, "昨天刚回顾过", Some(yesterday_review.clone()), None),
        ],
        ..Default::default()
    };
    store_a.apply_pull_response(&initial_pull).unwrap();
    store_b.apply_pull_response(&initial_pull).unwrap();

    // Limit daily review to 1 card so top_window = 4 -> wait, set daily_count = 1 and add enough never-reviewed cards (>4)
    // so dormant sorting strictly separates never-reviewed vs reviewed-yesterday!
    let mut extra_memos = Vec::new();
    for i in 4..=10 {
        extra_memos.push(make_remote(
            &format!("01JFDRV00000000000000000{i:02}"),
            &format!("从未回顾 {i}"),
            None,
            None,
        ));
    }
    let extra_pull = SyncPullResponse {
        memos: extra_memos,
        ..Default::default()
    };
    store_a.apply_pull_response(&extra_pull).unwrap();
    store_b.apply_pull_response(&extra_pull).unwrap();

    let rule = ReviewRule {
        daily_count: 1,
        ..Default::default()
    };
    store_a.set_review_rule(&rule).unwrap();
    store_b.set_review_rule(&rule).unwrap();

    // Device A marks `id_recent` as reviewed today!
    let marked = store_a.mark_reviewed(id_recent).unwrap();
    assert_eq!(
        marked.memo.prev_reviewed_at.as_deref(),
        Some(yesterday_review.as_str())
    );
    // Marking a second time today must NOT overwrite prev_reviewed_at with today's timestamp!
    let marked_again = store_a.mark_reviewed(id_recent).unwrap();
    assert_eq!(
        marked_again.memo.prev_reviewed_at.as_deref(),
        Some(yesterday_review.as_str())
    );

    // Sync Device A's updated `last_reviewed_at` & `prev_reviewed_at` to Device B
    let sync_to_b = SyncPullResponse {
        memos: vec![make_remote(
            id_recent,
            "昨天刚回顾过",
            marked_again.memo.last_reviewed_at.clone(),
            marked_again.memo.prev_reviewed_at.clone(),
        )],
        ..Default::default()
    };
    store_b.apply_pull_response(&sync_to_b).unwrap();

    // Both devices compute daily review: `id_recent` MUST NOT drift into the top-4 never-reviewed window,
    // and both devices MUST pick the exact same card!
    let review_a = store_a.get_daily_review().unwrap();
    let review_b = store_b.get_daily_review().unwrap();
    assert_eq!(review_a.items.len(), 1);
    assert_eq!(review_b.items.len(), 1);
    assert_ne!(review_b.items[0].memo.memo.id, id_recent);
    assert_eq!(review_a.items[0].memo.memo.id, review_b.items[0].memo.memo.id);
}

#[test]
fn update_memo_source_persists_and_enqueues_outbox() {
    let dir = TempDir::new().unwrap();
    let store = CoolDogStore::open_in_memory(dir.path()).unwrap();

    let created = store
        .create_memo(CreateMemoInput {
            content: "读书摘录测试 #阅读".into(),
            source: MemoSource::Excerpt,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.memo.source, MemoSource::Excerpt);
    assert!(created.memo.flag_updated_at.source.is_some());

    // Source-only update should persist and enqueue outbox without clearing existing embedding
    let v = unit_vec(7, None);
    store
        .upsert_memo_embedding(&created.memo.id, &created.memo.content_hash, &v)
        .unwrap();
    let updated = store
        .update_memo(
            &created.memo.id,
            UpdateMemoInput {
                source: Some(MemoSource::Manual),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.memo.source, MemoSource::Manual);
    assert_eq!(store.count_embedded_active_memos().unwrap(), 1);

    let outbox = store.list_outbox(10).unwrap();
    let last = outbox.last().unwrap();
    let payload: serde_json::Value = serde_json::from_str(&last.payload_json).unwrap();
    assert_eq!(payload["source"], "manual");
    assert!(payload["flag_updated_at"]["source"].is_string());

    // Filtering by source reflects the updated value
    let excerpts = store
        .list_memos(&ListMemosQuery {
            source: Some(MemoSource::Excerpt),
            ..Default::default()
        })
        .unwrap();
    assert!(excerpts.is_empty());
}

#[test]
fn schema_v4_to_v5_resets_memos_cursor_only_when_embeddings_missing() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("cooldog.db");

    // 1. Create a DB with 1 memo and a memos sync cursor, WITHOUT embedding, downgraded to schema v4
    {
        let store = CoolDogStore::open(dir.path()).unwrap();
        let m = store
            .create_memo(CreateMemoInput {
                content: "等待补齐向量的历史笔记".into(),
                ..Default::default()
            })
            .unwrap();
        let mut pull = SyncPullResponse::default();
        pull.next_cursors.memos = core_rs::SyncCursor {
            server_updated_at: Some("2026-12-14T10:00:00.000Z".into()),
            last_id: Some(m.memo.id.clone()),
        };
        pull.next_cursors.tags = core_rs::SyncCursor {
            server_updated_at: Some("2026-12-14T10:00:00.000Z".into()),
            last_id: Some("tag1".into()),
        };
        store.apply_pull_response(&pull).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE schema_meta SET value = '4' WHERE key = 'version'",
            [],
        )
        .unwrap();
    }

    // Reopen -> migrates v4 -> v5 -> memos cursor must be cleared, tags cursor preserved!
    {
        let store = CoolDogStore::open(dir.path()).unwrap();
        let cursors = store.get_sync_cursors(0).unwrap();
        assert_eq!(cursors.memos.server_updated_at, None);
        assert_eq!(
            cursors.tags.server_updated_at.as_deref(),
            Some("2026-12-14T10:00:00.000Z")
        );

        // Now populate the embedding and restore a memos cursor, then simulate v4 -> v5 again
        let memos = store.list_memos(&ListMemosQuery::default()).unwrap();
        let m = &memos[0].memo;
        store
            .upsert_memo_embedding(&m.id, &m.content_hash, &unit_vec(12, None))
            .unwrap();
        let mut pull = SyncPullResponse::default();
        pull.next_cursors.memos = core_rs::SyncCursor {
            server_updated_at: Some("2026-12-14T11:00:00.000Z".into()),
            last_id: Some(m.id.clone()),
        };
        store.apply_pull_response(&pull).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE schema_meta SET value = '4' WHERE key = 'version'",
            [],
        )
        .unwrap();
    }

    // Reopen when all active non-empty memos ALREADY have embeddings -> memos cursor MUST be preserved!
    {
        let store = CoolDogStore::open(dir.path()).unwrap();
        let cursors = store.get_sync_cursors(0).unwrap();
        assert_eq!(
            cursors.memos.server_updated_at.as_deref(),
            Some("2026-12-14T11:00:00.000Z")
        );
    }
}
