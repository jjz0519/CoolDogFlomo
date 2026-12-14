# CoolDogFlomo 阶段三详细实施计划

> **文档用途**：供后续实施 Session 直接按步骤落地阶段三功能。本文档基于当前仓库已完成状态（Phase 1、Phase 2、Phase 4a、Phase 4b 及每日回顾主体均已完成）以及最新架构拍板结论编写。

---

## 1. 架构决策与范围拍板（相对原 DESIGN.md 的务实演进）

经调研与容量/成本测算，阶段三最终确定采用 **云端轻量生成 256 维 int8 量化向量 + 双端纯本地向量计算 + 本地 CLI 替代远程 MCP** 的方案：

1. **云端零 Firestore 向量索引、零检索读费**：
   - 使用 Vertex AI `gemini-embedding-001`（`outputDimensionality = 256`），服务端立即对每条向量做 L2 归一化并按自身最大绝对值量化为 256 字节 `int8`（每条固定 256 B）。
   - Firestore 仅以 `bytesValue` 存储该 256 字节字段，并**显式关闭单字段索引，不建任何 Firestore 向量索引**；通过现有增量同步随卡片下发给 Windows 与 Android 本地 SQLite。
   - 收益：5 万条规模下向量仅占约 14 MB，云端日常运行费约 \$0.02/月；即便 100 万条规模，向量仅占约 270 MB，漫步与检索在 Firestore 端读费始终为 **\$0**。
2. **双端本地混合语义检索（桌面端 + Android 端一起升级）**：
   - 服务端仅新增一个极简端点 `POST /api/v1/embed/query`（不查询 Firestore，仅单次调用 Vertex AI 将搜索词转为 256 维向量）。
   - 双端输入框保持本地 FTS5 瞬时出结果，非空查询防抖 400ms 后请求搜索词向量，在本地 Rust 中对 `memo_embeddings` 算余弦相似度并与 FTS5 结果做 **RRF 融合重排**；断网或未启用同步时静默降级为纯本地 FTS5。
3. **完全离线语义「随机漫步」（桌面端 + Android 端一起升级）**：
   - 100% 本地 Rust 流式计算 256 字节整数点积，**断网可用、Android 5 万条耗时约 5~15ms、内存恒定可控**。
   - 交互升级为：当前卡片下方实时推荐 **2~3 张跨日期、跨标签、语义相关的候选卡**供点选跳转，同时保留「换一批 / 随机跳一张」按钮与结算明信片；若当前卡片暂未生成向量，自动平滑回退为跨日跨标签随机候选。
4. **本地 `cooldog-cli` 替代远程 Cloud Run MCP**：
   - 鉴于外部 AI（Claude Code / Antigravity）均运行在本地电脑，新增 `crates/cooldog-cli` 直接复用 `core-rs` 读写桌面端同一份 SQLite（WAL 并发安全），0 云端成本、原生全库 FTS5 + 混合语义检索、默认只开放只读 + `add` / `comment`（追加批注，不改原卡、不提供删除），并在写入后自动唤醒桌面端刷新与同步。
   - 暂不实现服务端 `/mcp` 路由，保留未来按需扩展空间。
5. **修复「每日回顾」`effective_review_ts` 跨端微漂移 + 顺手消除大库隐患**：
   - 修复当前 [store.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/store.rs#L2390-L2395) 中已看过卡片今日再次被标已看后回退为 `1970-01-01` 导致另一端沉睡池排序漂移的问题。
   - 替换 `load_active_review_candidates` 的全表正文加载逻辑，并为活跃卡片主时间线补充局部复合索引。

---

## 2. 总体数据流架构

```mermaid
flowchart TB
    subgraph Clients["双端本地客户端 + 本地 CLI（共享 core-rs）"]
        Win["Windows 桌面端\n(Tauri v2 + Svelte 5)"]
        CLI["cooldog-cli\n(供 Claude Code / Antigravity 调用)"]
        And["Android 移动端\n(Compose + UniFFI)"]
        WinDB["Windows SQLite\n(memos + FTS5 + memo_embeddings)"]
        AndDB["Android SQLite\n(同构 schema + memo_embeddings)"]
        Win --> WinDB
        CLI -->|"WAL 并发读写 + Named Event 唤醒"| WinDB
        And --> AndDB
    end

    subgraph GCP["GCP 云端（Cloud Run + Firestore + Vertex AI）"]
        API["Cloud Run (cooldog-server)\n/sync/* · /webhook/memo · /embed/query · /internal/flush"]
        FS["Firestore Native\n(memos 含 256B embedding_i8，无向量索引)"]
        VAI["Vertex AI gemini-embedding-001\n(outputDimensionality=256)"]
        CS["Cloud Scheduler (每 10 分钟)"]
        API <--> FS
        API -->|"内联(<=5条) / flush 回填 / query 向量"| VAI
        CS --> API
    end

    Win <-->|"增量同步(含 256B 向量) + /embed/query"| API
    And <-->|"增量同步(含 256B 向量) + /embed/query"| API
    CLI -.->|"可选 --sync 或由桌面端自动推送"| API
```

---

## 3. 分模块详细设计

### 模块一：共享内核 `core-rs`（数据模型、向量引擎、检索、漫步与回顾修复）

#### 1.1 SQLite Schema 升级（`SCHEMA_VERSION`: 3 → 4）
涉及文件：[crates/core-rs/src/schema.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/schema.rs)

1. **新增独立向量表 `memo_embeddings`**（不侵入 `memos` 主表，日常卡片流查询完全不读取）：
   - `memo_id TEXT PRIMARY KEY REFERENCES memos(id) ON DELETE CASCADE`
   - `content_hash TEXT NOT NULL`（与当前正文哈希比对，正文修改后旧向量自动失效）
   - `dim INTEGER NOT NULL`（当前固定 256）
   - `vec BLOB NOT NULL`（256 字节 `i8` 原始字节流）
   - `updated_at TEXT NOT NULL`
2. **`memos` 表新增列 `prev_reviewed_at TEXT`**（用于修复每日回顾跨端漂移，见 1.5）。
   - 迁移逻辑：检测列不存在时 `ALTER TABLE memos ADD COLUMN prev_reviewed_at TEXT`。
3. **新增主列表局部复合索引**（避免百万级全表排序）：
   - `CREATE INDEX IF NOT EXISTS idx_memos_active_feed ON memos(is_pinned DESC, created_at DESC, id DESC) WHERE deleted_at IS NULL AND purged_at IS NULL`
4. **更新/彻底删除联动**：
   - `update_memo` 修改正文时删除该卡片在 `memo_embeddings` 中的旧记录（等待服务端生成新向量后回流）。
   - `purge_memo` 与远端墓碑落地时删除对应 `memo_embeddings` 记录。

#### 1.2 量化向量与余弦相似度模块（新增 `crates/core-rs/src/embedding.rs`）
- 常量：`pub const EMBEDDING_DIM: usize = 256;`
- **量化函数** `quantize_f32_to_i8(raw: &[f32]) -> CoreResult<Vec<u8>>`：
  - 校验长度等于 256 且无 NaN/Inf。
  - 计算 `max_abs = raw.iter().map(|v| v.abs()).fold(0.0f32, f32::max)`；若 `max_abs <= 1e-12` 返回错误（全零向量无效）。
  - 逐维计算 `(v / max_abs * 127.0).round().clamp(-127.0, 127.0) as i8`，转成 `u8` 字节流（256 字节）。
- **Base64 编解码**：`encode_embedding_b64(bytes: &[u8]) -> String` / `decode_embedding_b64(s: &str) -> CoreResult<Vec<u8>>`（校验解码后长度为 256）。
- **极速整数余弦相似度** `cosine_similarity_i8(a: &[u8], b: &[u8]) -> f32`：
  - 按 `i8 as i32` 累加 `dot`、`norm_a_sq`、`norm_b_sq`（256 维最大平方和 `256 * 127 * 127 = 4,129,024`，远小于 `i32::MAX`，零溢出且编译器可自动 SIMD/NEON 向量化）。
  - 返回 `dot as f32 / ((norm_a_sq as f32).sqrt() * (norm_b_sq as f32).sqrt())`。
- **查询向量兼容**：同时提供 `cosine_similarity_f32_i8(query: &[f32], doc_i8: &[u8]) -> f32` 或统一将 query 也量化为 `i8` 后使用整数点积（误差 < 0.002，速度最快）。

#### 1.3 同步协议与本地同步状态机扩展
涉及文件：[crates/core-rs/src/sync.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/sync.rs)、[crates/core-rs/src/sync_store.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/sync_store.rs)、[crates/core-rs/src/sync_client.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/sync_client.rs)

1. **`RemoteMemo` 新增向后兼容可选字段（全部 `#[serde(default)]`）**：
   - `pub prev_reviewed_at: Option<String>`
   - `pub embedding_i8: Option<String>`（Base64 编码的 256 字节）
   - `pub embedding_content_hash: Option<String>`
2. **`SyncPushResponse` 新增可选回传列表**：
   - `pub inline_embeddings: Vec<InlineEmbeddingAck>`（含 `memo_id`、`content_hash`、`embedding_i8`）
   - 这样客户端推送一条新卡片后，若服务端在请求内已同步算出向量，客户端在 `ack_push_response` 时**当场落库 `memo_embeddings`**，无需多等一次 pull。
3. **`apply_pull_response` 与 `ack_push_response` 更新**：
   - 落地 `RemoteMemo` 时同步更新 `prev_reviewed_at`。
   - 若 `memo.purged_at.is_some()` 或 `memo.embedding_i8.is_none()`，按需清理旧向量；若 `embedding_i8` 存在且 `embedding_content_hash == Some(memo.content_hash)`，写入 `memo_embeddings`。
   - 在 `prepare_full_resync` 时携带 `prev_reviewed_at`，同时清理本地无归属向量。
4. **`SyncClient` 新增方法**：
   - `pub async fn embed_query(&self, query: &str) -> CoreResult<Vec<u8>>`：调用 `POST /api/v1/embed/query`（设置短超时如 **3.5 秒**，防止网络抖动拖慢搜索体验），返回 256 字节量化后的查询向量。

#### 1.4 本地混合语义检索（`CoolDogStore::hybrid_search`）
涉及文件：[crates/core-rs/src/models.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/models.rs)、[crates/core-rs/src/store.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/store.rs)

- 新增类型：
  - `HybridSearchMatchKind`：`Keyword` | `Semantic` | `Both`
  - `HybridSearchHit`：`memo: MemoDetail`、`match_kind: HybridSearchMatchKind`、`semantic_score: Option<f32>`、`rrf_score: f32`
  - `HybridSearchResponse`：`hits: Vec<HybridSearchHit>`、`semantic_used: bool`、`semantic_fallback_reason: Option<String>`、`embedded_memo_count: u32`
- 执行逻辑 `CoolDogStore::hybrid_search(&self, query: &ListMemosQuery, query_embedding: Option<&[u8]>) -> CoreResult<HybridSearchResponse>`：
  1. **关键词轨道**：调用现有 `list_memos_light`（保留全部结构化筛选：标签、日期、星标、含图、来源；取 top 60 形成排序列表 `kw_ids`）。
  2. **语义轨道**（仅当 `query_embedding` 存在且 `query.search` 非空、且视图非回收站时执行）：
     - SQL 先按相同结构化条件（`deleted_at IS NULL AND purged_at IS NULL`、标签、日期、星标、含图）连接 `memo_embeddings` 流式读取 `(m.id, e.vec)`（要求 `e.content_hash = m.content_hash`）。
     - 计算余弦相似度，维护一个小顶堆只保留 top 60（相似度阈值下限例如 `>= 0.42`，过滤完全无关噪声，阈值可在测试中微调）。
  3. **RRF 融合**：
     - 对合并后的候选集按 `score = kw_rank.map(|r| 1.0 / (60.0 + r as f32)) + sem_rank.map(|r| 1.0 / (60.0 + r as f32))` 排序（可选给关键词精确命中略微加权如 `1.15` 保证精确搜词稳居前列）。
     - 截取 `query.limit`（默认 40）后一次性批量水合 `hydrate_memo_details`。
  4. **纯离线降级**：当 `query_embedding` 为 `None` 时直接返回关键词轨道结果，并保留 `semantic_used = false`。

#### 1.5 完全离线语义「随机漫步」（`CoolDogStore::random_walk_candidates`）
涉及文件：[crates/core-rs/src/models.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/models.rs)、[crates/core-rs/src/store.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/store.rs)

- 新增类型：
  - `WalkCandidateSource`：`Semantic` | `Random`
  - `WalkCandidate`：`memo: MemoDetail`、`source: WalkCandidateSource`、`similarity: Option<f32>`
  - `RandomWalkCandidatesResult`：`candidates: Vec<WalkCandidate>`、`used_semantic: bool`、`exhausted: bool`
- 执行逻辑 `CoolDogStore::random_walk_candidates(&self, visited_ids: &[String], current_id: Option<&str>, count: u32) -> CoreResult<RandomWalkCandidatesResult>`（`count` 默认 3，范围 `1..=5`）：
  1. **首站（`current_id` 为 `None`）**：不加载正文，仅查活跃卡片轻元数据（`id`），用随机索引挑选 1 张起点卡返回（或直接返回 `count` 张随机起点供挑；为保持点击「开始漫步」立即看到第一张卡片，首站继续单跳 1 张，进入卡片后随即展示 2~3 张下一站语义候选卡）。
  2. **后续站（已有 `current_id`）**：
     - 读取当前卡片的本地日期（`Pacific/Auckland`）、标签集合以及 `memo_embeddings` 中的 256 字节向量。
     - **语义路径（当前卡片有有效向量时）**：
       - 流式扫描 `memo_embeddings JOIN memos`（仅取 `id, created_at, vec`，不读 `content`！），跳过 `visited_ids` 与自身。
       - 维护两个小顶堆（各保留 top 30 候选 ID）：
         - **严格池**：不同日期 **且** 非完全相同标签集合（先基于 `id` 与 `created_at` 快速过滤同日，只对 top 40 再查 `memo_tags` 判同标签，避免全表查标签）。
         - **放宽池**：未访问过即可（用于严格池不足 `count` 张时兜底）。
       - 从严格池 top 6 中带轻微随机扰动（或按相似度取前 `count` 张，并在「换一批」时允许传入 `exclude_ids` 排除当前已展示的候选），返回 2~3 张 `source = Semantic` 候选。
     - **离线无向量 / 放宽兜底路径**：
       - 若当前卡片尚无向量、或向量候选不足 `count` 张，用轻量 SQL（仅查 `id, created_at`，绝不加载 `content`）按跨日跨标签优先补齐至 `count` 张，标记 `source = Random`。
     - 仅对最终选出的 2~3 个 ID 调用 `hydrate_memo_details`。
  3. 保留原有 `random_walk_next` 方法作为兼容封装（内部可直接走轻量逻辑随机取 1 张，供「随机跳一张」按钮与旧测试使用）。

#### 1.6 修复「每日回顾」`effective_review_ts` 跨端漂移 + 去掉全表正文加载
涉及文件：[crates/core-rs/src/store.rs](file:///e:/projects/CoolDogFlomo/crates/core-rs/src/store.rs)、[crates/server/src/repository/mod.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/repository/mod.rs)

- **根因**：原 `effective_review_ts` 在 `last_reviewed_at >= today_start` 时退回 `1970-01-01`，导致之前某天已看过的卡片在今天被 A 端标为已看并同步后，B 端误以为它「从未看过」从而排到沉睡池最前。
- **修复方案**：
  1. 在 `memos` 与 `RemoteMemo` 新增 `prev_reviewed_at: Option<String>`。
  2. `mark_reviewed(id)` 触发时：若旧的 `last_reviewed_at` 存在且 `< today_start_utc(BUCKET_TIMEZONE)`，将其保存到 `prev_reviewed_at`；若旧的 `last_reviewed_at` 已经是今天，保持原有 `prev_reviewed_at` 不动；随后将 `last_reviewed_at` 更新为 `now`，两者一并写入 `sync_outbox`。
  3. 服务端合并规则（[repository/mod.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/repository/mod.rs)）：`last_reviewed_at` 仍取较大值；`prev_reviewed_at` 取小于当前最新 `last_reviewed_at`（按 `Pacific/Auckland` 自然日早于其所在日）的较大时间戳。
  4. 计算沉睡池排序时：
     - 若 `last_reviewed_at < today_start` → 使用 `last_reviewed_at`；
     - 若 `last_reviewed_at >= today_start` → 使用 `prev_reviewed_at`（若为 `None` 说明今日之前确实从未看过，才用 `1970-01-01`）。
  5. **性能顺手优化**：`get_daily_review` 不再调用 `load_active_review_candidates` 读全表 `content`，改为仅查轻量候选列 `(id, created_at, last_reviewed_at, prev_reviewed_at, review_excluded)` + 按需标签过滤，最终只对选出的 `daily_count`（默认 6 条）执行 `hydrate_memo_details`。

---

### 模块二：云端服务端 `crates/server` 与 `infra/cloudrun`

#### 2.1 Vertex AI Embedding 客户端（新增 `crates/server/src/embedding/`）
- 文件规划：
  - `crates/server/src/embedding/mod.rs`：定义 `EmbeddingTaskType`（`RetrievalDocument` / `RetrievalQuery`）与 `#[async_trait] pub trait EmbeddingClient: Send + Sync`（`embed_one(&self, text: &str, task: EmbeddingTaskType) -> ServerResult<Vec<u8>>` 返回量化后的 256 字节）。
  - `crates/server/src/embedding/vertex.rs`：实现 `VertexAiEmbeddingClient`，复用 [gcp_auth.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/gcp_auth.rs) 的 `GcpAccessTokenProvider`。
    - 请求地址：`https://{location}-aiplatform.googleapis.com/v1/projects/{project}/locations/{location}/publishers/google/models/gemini-embedding-001:predict`
    - 请求体：`instances` 为单元素数组（因 `gemini-embedding-001` 单次在线请求仅允许 1 条输入），含 `content` 与 `task_type`；`parameters` 含 `outputDimensionality: 256`、`autoTruncate: true`。
    - 响应解析：提取 `predictions[0].embeddings.values`，调用 `core_rs::embedding::quantize_f32_to_i8` 得到 256 字节。
    - 401 刷新 token 重试 1 次；429/503 短退避重试最多 2 次；超时 6 秒。
  - `crates/server/src/embedding/mock.rs`：测试用确定性模拟实现（基于文本 token 特征哈希生成可预测的 256 维向量，使相似文本余弦距离相近，便于完整集成测试）。
- 配置项（[crates/server/src/config.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/config.rs)）：
  - `VERTEX_AI_LOCATION`（默认 `us-central1`，可覆盖）
  - `VERTEX_AI_EMBEDDING_MODEL`（默认 `gemini-embedding-001`）
  - `DAILY_EMBEDDING_LIMIT`（默认 `2000`，存量首次回填期间可临时调高）
  - `EMBEDDING_BACKEND`（`vertex` / `mock` / `disabled`，Firestore 模式默认 `vertex`，Memory 模式默认 `mock`）

#### 2.2 Firestore 存储、单日熔断与索引调整
涉及文件：[crates/server/src/repository/firestore_value.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/repository/firestore_value.rs)、[crates/server/src/repository/firestore.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/repository/firestore.rs)、[crates/server/src/repository/memory.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/repository/memory.rs)、[infra/cloudrun/firestore.indexes.json](file:///e:/projects/CoolDogFlomo/infra/cloudrun/firestore.indexes.json)

1. **`firestore_value.rs`**：
   - 增加 `fs_bytes(b64: &str)` → `bytesValue`，并在 `fs_value_to_json` 中支持解码 `bytesValue` 返回 Base64 字符串。
2. **`firestore.rs`**：
   - `MEMO_PULL_FIELDS`、`MEMO_DOC_READ_FIELDS`、`MEMO_WRITE_MASK_FIELDS` 加入 `prev_reviewed_at`、`embedding_i8`、`embedding_content_hash`。
   - 彻底删除（`purged_at.is_some()`）或正文变为空白时，显式清空 `embedding_i8 = null`、`embedding_content_hash = null`、`embedding_pending = false`（兼容清理历史可能残留的旧字段）。
   - `CloudRepository` 新增 3 个方法：
     - `list_embedding_pending_memos(&self, limit: u32) -> ServerResult<Vec<CloudMemo>>`（按 `is_active == true && embedding_pending == true` 分页读取）。
     - `save_memo_embedding_if_hash_matches(&self, memo_id: &str, expected_hash: &str, embedding_i8_b64: &str) -> ServerResult<bool>`（事务内校验文档仍活跃且 `content_hash == expected_hash`，写入 `embedding_i8`、`embedding_content_hash`、`embedding_pending = false` 并用 `REQUEST_TIME` 更新 `server_updated_at`，确保双端自动增量拉取到新向量）。
     - `try_consume_embedding_quota(&self, today_nz: &str, count: u64, daily_limit: u64) -> ServerResult<bool>`（事务更新 `system_state` 的 `daily_embedding_date` / `daily_embedding_count`，跨日自动归零，超限熔断返回 `false`）。
3. **`infra/cloudrun/firestore.indexes.json` 更新**：
   - **新增 1 条复合索引**：`memos` 集合 `(is_active ASC, embedding_pending ASC)`。
   - **不建任何向量索引**。
   - **`fieldOverrides` 关闭冗余单字段索引**：为 `memos.content`、`memos.embedding_i8`、`memos.flag_updated_at` 配置空 `indexes: []`，显著节省 Firestore 存储费。

#### 2.3 路由与 `/internal/flush` 集成
涉及文件：[crates/server/src/routes.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/routes.rs)、[crates/server/src/service/flush.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/service/flush.rs)

1. **`POST /api/v1/sync/push` 内联生成**：
   - 正常批量推送完成后，筛出本批次 `is_active && embedding_pending && !content.trim().is_empty()` 的卡片（最多取前 **5 条**，总时间预算 **4 秒**，并发度最多 **3**）。
   - 先消耗每日配额，调用 `EmbeddingClient::embed_one(..., RetrievalDocument)`，成功后调用 `save_memo_embedding_if_hash_matches` 落库，并将结果放进 `SyncPushResponse::inline_embeddings` 直接返回给发起推送的客户端。
   - 超预算、配额触顶或超时失败不阻塞推送响应，卡片保持 `embedding_pending = true` 留给定时任务补齐。
2. **`POST /api/v1/webhook/memo` 内联生成**：
   - 幂等重放跳过；新创建的非空卡片同样按 3 秒预算尝试内联生成向量，失败静默留给 `/internal/flush`。
3. **`POST /api/v1/embed/query`（新增，`MasterAuth`）**：
   - 入参：`query: String`（去空白后 1~500 字符）。
   - 校验并消耗 1 次 `try_consume_embedding_quota`，调用 `EmbeddingClient::embed_one(&query, RetrievalQuery)`。
   - 返回：`{ dim: 256, embedding_i8: <base64> }`（完全不查 Firestore）。
4. **`/internal/flush` 增加向量回填子任务**：
   - 每次最多拉取 `MAX_EMBEDDINGS_PER_FLUSH = 40` 条 `embedding_pending == true && is_active == true` 的卡片，按并发度 4 批量调用 Vertex AI（带总时间预算如 35 秒，避免挤压镜像和备份任务），受 `DAILY_EMBEDDING_LIMIT` 熔断保护。
   - 在 `FlushSummary` 新增 `embeddings_generated: u32` 与 `embedding_quota_reached: bool` 字段。
   - 注意：配额触顶属于保护性跳过而非系统故障，**不记入 `summary.errors`**（避免触发无意义的 500 告警）；Vertex AI 认证或连续 5xx 异常才记入 `errors`。
5. **`verify-gcp` 扩展**（[crates/server/src/bin/verify_gcp.rs](file:///e:/projects/CoolDogFlomo/crates/server/src/bin/verify_gcp.rs)）：
   - 增加 `[3/3]` 步骤：实测 `VertexAiEmbeddingClient` 生成 256 维向量并完成 `int8` 量化，同时确认当前 `VERTEX_AI_LOCATION` 可用。

---

### 模块三：本地 CLI 工具 `crates/cooldog-cli`（替代远程 MCP）

#### 3.1 Crate 结构与定位
- 在根 [Cargo.toml](file:///e:/projects/CoolDogFlomo/Cargo.toml) workspace `members` 新增 `crates/cooldog-cli`，产出二进制名称 `cooldog`（Windows 为 `cooldog.exe`）。
- 依赖：`core-rs`（开启 `sync-http` 特性）、`clap`（derive）、`serde_json`、`tokio`、`keyring`（复用与桌面端完全一致的服务名 `CoolDogFlomo` 与账号 `master_api_token`）。
- **数据目录自动发现优先级**：
  1. 命令行 `--data-dir <PATH>`
  2. 环境变量 `COOLDOG_DATA_DIR`
  3. 默认桌面端目录：Windows 为 `%APPDATA%\com.cooldog.flomo`（与 [tauri.conf.json](file:///e:/projects/CoolDogFlomo/apps/desktop/src-tauri/tauri.conf.json#L5) 中 `identifier = com.cooldog.flomo` 完全一致）；macOS/Linux 按对应标准目录解析。

#### 3.2 子命令规范（所有命令均支持全局 `--json` 开关，方便 AI Agent 解析）
严格遵守「读 + 追加」安全边界，**不暴露覆盖编辑或删除子命令**：

| 命令 | 参数与行为 | 说明 |
| :--- | :--- | :--- |
| `cooldog tags` | `[--flat]` `[--json]` | 输出多级标签树与计数 |
| `cooldog list` | `[--tag <T>]...` `[--date <YYYY-MM-DD>]` `[--from <D>]` `[--to <D>]` `[--starred]` `[--pinned]` `[--source <S>]` `[--limit 20]` `[--offset 0]` `[--json]` | 结构化筛选与分页列表 |
| `cooldog search <QUERY>` | `[--tag <T>]...` `[--from <D>]` `[--to <D>]` `[--starred]` `[--images]` `[--no-semantic]` `[--limit 20]` `[--json]` | 默认本地 FTS5 + 联网混合语义 RRF（无配置或断网自动降级 FTS5，并在 JSON 中注明 `semantic_used`） |
| `cooldog show <ID>` | `[--json]` | 输出完整卡片详情 + `annotation_parent` + `annotations` + `references` + `backlinks` |
| `cooldog add [CONTENT]` | `[--stdin]` `[--source ai]` `[--pin]` `[--star]` `[--sync]` `[--json]` | 创建新卡片（默认 `source = ai`），自动唤醒桌面端；传 `--sync` 时同时立刻推送一次 |
| `cooldog comment <TARGET_ID> [CONTENT]` | `[--stdin]` `[--source ai]` `[--sync]` `[--json]` | 校验目标卡片存在且未删除，创建 `annotation_of = target_id` 批注卡，绝不改原卡 |
| `cooldog sync` | `[--pull-only]` `[--json]` | 读取 `desktop_prefs.json` 与 Windows Credential Manager 的 `MASTER_API_TOKEN` 执行一次增量同步 |
| `cooldog stats` | `[--json]` | 输出总卡片/标签/天数/回收站数，以及本地向量覆盖率（已向量化活跃卡片数 / 总活跃卡片数） |

#### 3.3 与桌面端的实时联动（无需重启、不丢同步）
涉及文件：[apps/desktop/src-tauri/src/single_instance.rs](file:///e:/projects/CoolDogFlomo/apps/desktop/src-tauri/src/single_instance.rs)、[apps/desktop/src-tauri/src/lib.rs](file:///e:/projects/CoolDogFlomo/apps/desktop/src-tauri/src/lib.rs)

- 复刻 `single_instance.rs` 中现有的 Windows Named Event 机制，新增第二个命名事件（如基于 `data_dir` 哈希命名的 `Local\CoolDogFlomoExternalWrite-<hash>`）。
- 桌面端启动时同时监听该事件；一旦触发，主进程立即：
  1. 向前端 emit `cooldog://external-write` 事件，前端静默刷新当前视图、统计、标签树；
  2. 调用 `state.sync.notify_local_write()` 触发 2 秒防抖自动上云同步。
- `cooldog add` / `cooldog comment` 写入本地 SQLite 成功后，调用 `OpenEventW` + `SetEvent` 通知运行中的桌面端；若桌面端未运行则静默忽略（用户可传 `--sync` 直接由 CLI 推送，或等下次打开桌面端自动推送）。
- 配套交付一份精简的 [docs/CLI_AGENT_GUIDE.md](file:///e:/projects/CoolDogFlomo/docs/CLI_AGENT_GUIDE.md)（说明如何将 `cooldog.exe` 加入 PATH 以及供 Claude Code / Antigravity 调用的命令范式）。

---

### 模块四：Windows 桌面端升级（Tauri + Svelte 5）

涉及文件：
- [apps/desktop/src-tauri/src/lib.rs](file:///e:/projects/CoolDogFlomo/apps/desktop/src-tauri/src/lib.rs)
- [apps/desktop/src-tauri/src/sync_manager.rs](file:///e:/projects/CoolDogFlomo/apps/desktop/src-tauri/src/sync_manager.rs)
- [apps/desktop/src/lib/api.ts](file:///e:/projects/CoolDogFlomo/apps/desktop/src/lib/api.ts)
- [apps/desktop/src/App.svelte](file:///e:/projects/CoolDogFlomo/apps/desktop/src/App.svelte)
- [apps/desktop/src/components/SearchModal.svelte](file:///e:/projects/CoolDogFlomo/apps/desktop/src/components/SearchModal.svelte)
- [apps/desktop/src/components/RandomWalkView.svelte](file:///e:/projects/CoolDogFlomo/apps/desktop/src/components/RandomWalkView.svelte)

1. **Tauri 后端新增命令**：
   - `hybrid_search(query: ListMemosQuery, enable_semantic: bool) -> HybridSearchResponse`：
     - 若 `enable_semantic == true` 且搜索词非空且同步已启用且配置了凭据，通过 `SyncManager` 暴露的共享 `SyncClient` 调用 `embed_query`（带 3.5 秒超时，失败捕获为降级原因而不报错），随后进入 `spawn_blocking` 调用 `store.hybrid_search(&query, query_vec.as_deref())`。
   - `random_walk_candidates(visited_ids: Vec<String>, exclude_ids: Vec<String>, current_id: Option<String>, count: Option<u32>) -> RandomWalkCandidatesResult`：纯本地 `spawn_blocking` 调用，不依赖网络。
2. **混合搜索 UI（`SearchModal.svelte`）**：
   - **双轨防抖防浪费**：
     - 轨道 A（100ms 防抖）：先调用 `hybridSearch(..., false)` 毫秒级展示本地 FTS5 结果。
     - 轨道 B（400ms 防抖，仅当 `keyword.trim().length > 0`）：异步调用 `hybridSearch(..., true)`，使用递增 `searchSeq` 丢弃过期响应，返回后平滑更新排序。
   - 每条结果右侧增加轻量匹配徽标（「混合」「语义」「关键词」），顶部/底栏明确展示当前状态（「混合检索 · FTS5 + 语义」或「离线/未配置 · 已降级为本地 FTS5」）。
3. **语义随机漫步 UI（`RandomWalkView.svelte`）**：
   - 保留顶部「开始漫步」「结束并结算」与结算明信片流程。
   - 在当前卡片下方新增「下一站灵感推荐」区域，以紧凑圆角白卡列出 **2~3 张候选卡**（日期、前 2 个标签、两行正文摘要、徽标「语义关联 · 78%」或「跨界偶遇」）。
   - 点击任意候选卡立即跳往该站并自动加载新一轮 2~3 张推荐；右侧保留「换一批」（把当前展示的候选 ID 传给 `exclude_ids`）与「随机跳一张」按钮。
   - 更新顶部副标题文案（移除旧的「Phase 3 联网后将升级」占位语）。
4. **外部 CLI 刷新监听（`App.svelte`）**：监听 `cooldog://external-write` 事件并静默刷新主列表/统计/标签树。

---

### 模块五：Android 端升级（`core-uniffi` + Kotlin Compose）

涉及文件：
- [crates/core-uniffi/src/lib.rs](file:///e:/projects/CoolDogFlomo/crates/core-uniffi/src/lib.rs)
- [apps/android/app/src/main/java/com/cooldog/flomo/data/CoolDogRepository.kt](file:///e:/projects/CoolDogFlomo/apps/android/app/src/main/java/com/cooldog/flomo/data/CoolDogRepository.kt)
- [apps/android/app/src/main/java/com/cooldog/flomo/ui/state/MainViewModel.kt](file:///e:/projects/CoolDogFlomo/apps/android/app/src/main/java/com/cooldog/flomo/ui/state/MainViewModel.kt)
- [apps/android/app/src/main/java/com/cooldog/flomo/ui/components/SearchSheet.kt](file:///e:/projects/CoolDogFlomo/apps/android/app/src/main/java/com/cooldog/flomo/ui/components/SearchSheet.kt)
- [apps/android/app/src/main/java/com/cooldog/flomo/ui/components/RandomWalkScreen.kt](file:///e:/projects/CoolDogFlomo/apps/android/app/src/main/java/com/cooldog/flomo/ui/components/RandomWalkScreen.kt)

1. **`core-uniffi` 新增导出**：
   - Record：`FfiHybridSearchHit`、`FfiHybridSearchResponse`、`FfiWalkCandidate`、`FfiRandomWalkCandidatesResult`。
   - `CoolDogClient` 新增方法：
     - `hybrid_search(query: FfiListMemosQuery, server_url: Option<String>, master_token: Option<String>, device_name: Option<String>, enable_semantic: bool) -> Result<FfiHybridSearchResponse, FfiError>`
     - `random_walk_candidates(visited_ids: Vec<String>, exclude_ids: Vec<String>, current_id: Option<String>, count: u32) -> Result<FfiRandomWalkCandidatesResult, FfiError>`
   - 运行 `pwsh -File scripts/build-android-uniffi.ps1 -InstallAppLibs` 重新交叉编译 `aarch64-linux-android` 的 `libcore_uniffi.so` 并生成最新 `core_uniffi.kt`。
2. **`CoolDogRepository.kt` & `MainViewModel.kt`**：
   - 封装 `hybridSearch`（自动从 `AppPrefs` + `KeystoreTokenStore` 读取同步凭据，仅在同步已启用时尝试联网获取 query 向量，失败自动降级本地 FTS5）。
   - `MainUiState` 扩展 `walkCandidates: List<FfiWalkCandidate>`、`walkCandidatesLoading: Boolean`、`walkUsedSemantic: Boolean`，支持点选候选卡跳转、`refreshWalkCandidates()`（换一批）与 `randomHop()`（随机跳）。
3. **`SearchSheet.kt`**：
   - 与桌面端完全一致的双轨检索（120ms 本地 FTS5 瞬时展示 + 400ms 非空防抖混合语义融合），卡片顶部展示匹配徽标，底栏替换为真实状态提示（删除「待阶段 3」占位文案）。
4. **`RandomWalkScreen.kt`**：
   - 当前卡片下方展示 2~3 张候选推荐卡片（标签、日期、摘要、语义/随机来源徽标），点击直接跳往下一站，提供「换一批」与「随机跳」操作按钮；删除旧的「待阶段 3」提示语。

---

## 4. 建议实施顺序（按里程碑递进，每步可独立编译验证）

| 里程碑 | 内容 | 验证标准 |
| :--- | :--- | :--- |
| **M1：共享内核 `core-rs`** | Schema v4 迁移、`embedding.rs`、`RemoteMemo` 同步扩展、`hybrid_search`、`random_walk_candidates`、每日回顾 `prev_reviewed_at` 漂移修复与轻量化查询 | `cargo test -p core-rs` 全通过；新增单测覆盖量化精度、余弦排序、RRF 融合、离线漫步去重与放宽策略、跨端回顾稳定性 |
| **M2：云端服务端 `crates/server`** | `VertexAiEmbeddingClient` + mock、`bytesValue`、内联与 `/internal/flush` 向量生成与熔断、`POST /api/v1/embed/query`、`firestore.indexes.json`、`verify-gcp` 扩展 | `cargo test -p cooldog-server` 全通过（含模拟 Vertex AI 的端到端推送/拉取/回填/熔断/query 向量测试） |
| **M3：本地 `crates/cooldog-cli`** | CLI 全套子命令、`--json` 输出、凭据与数据目录复用、Windows Named Event 唤醒桌面端、`docs/CLI_AGENT_GUIDE.md` | `cargo test -p cooldog-cli` 全通过；端到端验证 CLI 写入后本地库立即可查、且安全边界不允许删改原卡 |
| **M4：Windows 桌面端** | Tauri 新命令 + Named Event 监听、`SearchModal` 双轨混合检索、`RandomWalkView` 2~3 张候选卡 UI | `pnpm --dir apps/desktop check`、`test`、`build` 通过；遵循仓库规则提交后执行 `pnpm --dir apps/desktop tauri build` 验证成品包 |
| **M5：Android 端** | `core-uniffi` 导出与交叉编译、`SearchSheet` 双轨混合检索、`RandomWalkScreen` 候选卡 UI | `cargo test -p core-uniffi`、Android `testDebugUnitTest`、`assembleDebug`、`assembleRelease` 全通过 |
| **M6：文档同步与 GCP 上线回填** | 更新 [docs/DESIGN.md](file:///e:/projects/CoolDogFlomo/docs/DESIGN.md) 与 [infra/cloudrun/README.md](file:///e:/projects/CoolDogFlomo/infra/cloudrun/README.md)；协助用户启用 `aiplatform.googleapis.com`、授予 `roles/aiplatform.user`、部署新索引与 Cloud Run、跑 `verify-gcp` 并触发 `/internal/flush` 完成存量向量回填 | 线上健康检查、实测新写卡片内联出向量、双端拉取后离线语义漫步与混合搜索生效、`cooldog` CLI 与桌面端协同验证通过 |

---

## 5. GCP 线上变更与运维清单（M6 上线时核对）

1. **启用 API**：`gcloud services enable aiplatform.googleapis.com --project <PROJECT_ID>`
2. **补充运行时服务账号 IAM**：给 Cloud Run 运行时服务账号授予 `roles/aiplatform.user`（原有 `roles/secretmanager.secretAccessor` 与 `roles/datastore.user` 保持不变）。
3. **部署 Firestore 索引与字段排除**：应用更新后的 [infra/cloudrun/firestore.indexes.json](file:///e:/projects/CoolDogFlomo/infra/cloudrun/firestore.indexes.json)（新增 `(is_active, embedding_pending)` 复合索引 + 排除 `content`、`embedding_i8`、`flag_updated_at` 单字段索引）。
4. **验证与部署**：
   - 运行 `cargo run -p cooldog-server --bin verify-gcp` 验证 Firestore、Google Drive 与 Vertex AI `gemini-embedding-001`（256 维）全部畅通。
   - 执行 [infra/cloudrun/deploy.ps1](file:///e:/projects/CoolDogFlomo/infra/cloudrun/deploy.ps1)（确认 `VERTEX_AI_LOCATION` 与 `DAILY_EMBEDDING_LIMIT` 环境变量配置到位）。
5. **存量卡片向量回填**：
   - 既有活跃卡片在 Phase 2 写入时均已自带 `embedding_pending = true`，新版本上线后每 10 分钟 `/internal/flush` 会自动每轮回填最多 40 条（受每日上限保护），双端在后续同步时自动增量拉取 256 字节向量到本地。

---

## 6. 实施 Session 注意事项

- 遵循仓库根 [AGENTS.md](file:///e:/projects/CoolDogFlomo/AGENTS.md)：每个阶段验证通过后自动 `git add` + `git commit`（Conventional Commits），绝不提交 `secrets.json`、`.env*`、token 或本地 `.db`；桌面端代码提交后自动执行 `pnpm --dir apps/desktop tauri build` 并给出产物路径。
- `crates/core-rs` 是唯一权威业务逻辑层，桌面端、Android 端与 `cooldog-cli` 禁止各自复制一份量化、余弦相似度或 RRF 算法。
- 所有按天/按月分桶（包括每日配额切日 `daily_embedding_date`、随机漫步同日去重、每日回顾 `today_start`）继续严格固化使用 `BUCKET_TIMEZONE`（`Pacific/Auckland`）。
