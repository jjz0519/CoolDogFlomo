# CoolDogFlomo 功能清单与高阶架构设计文档

> **项目定位**：面向个人自用的轻量级卡片式速记软件（对标 Flomo PRO），坚持 **Local-First（本地优先）**、**数据自主可控**、**低内存独立客户端**、**双端纯本地向量检索与本地 AI CLI 生态**，并充分复用个人已有的 **Google Drive（2TB）** 与 **GCP 每月 \$10 赠金**。

---

## 1. 核心设计原则与约束

| 维度 | 决策与约束 |
| :--- | :--- |
| **使用范围** | 单人自用，不做多租户/注册登录/复杂权限体系；保证传输与存储安全即可 |
| **离线与响应** | 本地优先（Local-First）：Windows / Android 均内置本地 SQLite，断网秒开秒记，有网后台静默增量同步；依赖云端向量的语义类功能在断网时降级（见 2.6、2.7） |
| **桌面端形态** | 独立原生窗口 App（非浏览器标签页），Rust 掌控核心引擎，低内存占用 |
| **移动端形态** | 极简定位：MVP 聚焦极速离线速记 + 拍照/选图附件 + 卡片流/标签浏览 + 后台静默同步，完整侧滑抽屉功能按阶段补齐（见 2.8、8.2）；始终不做小组件/推送/分享菜单/语音输入 |
| **附件边界** | 仅支持图片附件，独立展示在卡片底部缩略图网格，点击查看大图；不侵入 Markdown 正文，不做图片编辑 |
| **云端成本** | 严格控制在 GCP 免费额度 + \$10/月赠金内（预计日常实际消耗 **< \$1/月**） |
| **Google 生态友好** | 在 Google Drive 中按月聚合输出纯 `.md` 镜像，避免几万个小文件，方便 Gemini / NotebookLM 直接检索 |
| **时间与时区** | 不提供时区设置；所有按天/按月的分桶与归档（热力图、每日回顾、附件归档目录、Drive 月度镜像、每周备份等）以及服务端全部统一固化为 **`Pacific/Auckland`** 时区；前端展示卡片时间时自动按当前设备本地时区调整显示 |

---

## 2. 功能清单（Feature List）

### 2.1 速记与编辑器（Capture & Editor）
- **打开即记**：首页顶部常驻速记输入框，无文档层级负担，支持快捷键（如 `Ctrl+Enter`）快速发送生成卡片。
- **即时渲染 Markdown**：输入语法即时呈现视觉样式（无左右分屏预览），支持轻量级子集：
  - 加粗 `**text**`、斜体 `*text*`、删除线 `~~text~~`、高亮 `==text==`（高亮不是 GFM 语法，属于自定义扩展，在 Drive 镜像与 NotebookLM 中显示为原始的 `==`）
  - 无序列表 `- item`、有序列表 `1. item`、行内代码 `` `code` ``、代码块 ```` ``` ````、链接 `[text](url)` 与自动识别裸 URL
  - **往返保底策略**：若某张卡片通过 Android 纯文本、Webhook 或 `cooldog` CLI 写入了桌面端编辑器暂未支持的 Markdown 语法（如多级标题、引用块等），桌面端 Tiptap 打开编辑并序列化回 Markdown 时应按原样文本保留而不得静默丢弃，同时提供纯文本源码查看/编辑模式作为兜底。
- **极简交互式表格**：
  - 点击编辑器工具栏「表格」按钮一键插入默认极简表格（如 3×2，含表头自动加粗与轻量底色/边框样式，无需手敲 `|---|---|` 语法）。
  - 光标落入表格时自动显示轻量行列操作浮标，支持**一键在当前位置上方/下方新增行、左侧/右侧新增列、删除当前行/列或整表**，支持 `Tab` 键顺序切换单元格并在末格自动续行。
  - 底层序列化为标准 GFM Markdown 表格存储于 SQLite / Firestore 并同步至 Google Drive `.md` 镜像，兼顾所见即所得与纯文本可读性。GFM 表格单元格只能容纳单行行内内容，因此编辑器中的单元格限制为单行（允许加粗、行内代码等行内格式，不允许换行、列表或多段落），以保证序列化无损。
- **标签实时补全**：输入 `#` 时在光标旁弹出多级标签联想菜单，支持键盘上下选择或直接继续输入自动新建标签。
- **图片附件**：支持选择文件、拖拽、粘贴剪贴板截图（桌面端）以及拍照/相册选择（Android）；以缩略图网格挂载在卡片底部，点击可全屏缩放预览。

### 2.2 多级标签系统（Hierarchical Tags）
- **无限层级语法**：采用 `#layer1/layer2/layer3` 语法，发送卡片时自动解析并注册各级标签。
- **标签语法边界**（以 `core-rs` 为唯一权威解析实现，桌面编辑器的高亮与补全与之共用同一组测试用例）：
  - `#` 后紧跟的非空白字符构成标签，`/` 分隔层级；遇到空白或中英文标点（`/`、`_`、`-` 除外）即结束；`#` 后紧跟空格不构成标签。
  - **规范化规则**：标签按原样区分大小写存储（保留 `#AI`、`#iOS` 等写法），自动去除末尾多余的 `/` 并忽略连续空段（如 `#a//b` 规范为 `a/b`）。
  - 代码块、行内代码、URL（如 `https://x.com/#anchor`）中的 `#` 不解析为标签。
- **树状侧边栏导航**：左侧栏折叠/展开展示标签树与各标签下卡片计数。
- **层级聚合筛选**：点击父级标签（如 `#工作`）默认聚合展示该标签及所有子标签（如 `#工作/项目A`）下的卡片；支持同时按多个标签组合筛选。
- **标签管理**：支持标签重命名（分批批量更新关联卡片正文中的 `#tag`，并同步迁移 `tags` 表的置顶属性以及 `settings` 中每日回顾的标签黑白名单）、置顶常用标签、清理无卡片的空标签。置顶等标签属性存于 `tags` 表并双端同步（见 4.3）。

### 2.3 卡片流、连接与管理（Cards & Connections）
- **时间线卡片流**：默认按创建时间倒序展示，支持编辑、删除、复制纯文本。
- **置顶与星标收藏**：可将重要参考卡片（如订阅清单、常用备忘）置顶或加入收藏夹。
- **卡片批注与双向引用**：
  - 在编辑器中输入 `@` 搜索并引用历史卡片，或直接在某张历史卡片上点击「添加批注」生成关联新卡片。批注卡片通过 `annotation_of` 字段指向原卡片，与正文中普通的 `@` 引用区分（见 4.1）。
  - **引用语法边界**（由 `core-rs` 统一解析）：正文中以 `@memo:<26位ULID>` 作为精确纯文本引用语法（避免与邮箱 `a@b.com` 或普通 `@username` 混淆，同样跳过代码块与 URL）；编辑器内渲染为带日期/正文摘要的可点击芯片，在 Drive `.md` 镜像中保留原语法（渲染时可附带摘要注释以增强可读性）。
  - 每张卡片下方展示「批注」「引用了哪些卡片」与「被哪些卡片引用（反向链接）」，形成非线性的思考脉络。处于回收站中的卡片不计入活跃反向链接；若原卡片被删除或彻底清空，引用/批注处展示「原卡片已删除」占位。
- **回收站（软删除）**：删除的卡片移入回收站保留 30 天，支持一键恢复或手动彻底清空。彻底删除（手动清空或 30 天到期）时清除正文、向量与附件（含 Drive 文件），但保留一条墓碑记录，用于把删除同步到其他设备（见第 5 节）。

### 2.4 热力图与统计（Heatmap & Stats）
- **顶部概览统计**：实时展示「总笔记数」「总标签数」「累计记录天数」。
- **可视化热力图**：类似 Flomo / GitHub 风格的日历格子热力图，颜色深浅对应当日记录条数（0 / 1-2 / 3-5 / 6+）。
- **按日钻取**：点击任意日期格子，右侧主视图立即筛选并展示当天记录的所有卡片。

### 2.5 每日回顾（Daily Review）
- **智能混排算法**：每日自动在 App 内生成一组回顾卡片（默认 6 条），以「用户时区下的当天日期」作为确定性随机种子，并把当日首次生成的结果缓存在本机（`daily_review_cache`，不同步），当天内不会因标记已看而重排。双端同一天**通常**看到相同的回顾集合；若两端当日首次生成之间候选池发生变化（如删除、排除回顾、跨端尚未同步的改动），两端结果可能略有差异（尽力一致，而非强保证）；由以下池子按权重混排：
  1. **历史上的今天**（如 1 年前、2 年前同日）
  2. **间隔记忆节点**（7 天前、30 天前、90 天前、180 天前）
  3. **久未回看池**（长时间未被回顾或编辑的沉睡卡片）
  - **同日稳定约束**：浏览回顾卡片会更新 `last_reviewed_at`，同时保留早于当日 0 点（`Pacific/Auckland`）的上一次回顾时间戳 `prev_reviewed_at` 并双端同步（服务端按早于最新 `last_reviewed_at` 自然日的最大值合并）。计算当日沉睡池排序时，若 `last_reviewed_at >= today_start` 则回退参考 `prev_reviewed_at`（而非一律视作从未看过），从而彻底消除跨端标已看后的排序漂移。
- **自定义回顾规则**：可设置每日条数、时间范围（全部 / 近 1 年 / 近半年等）、标签白名单与黑名单（例如排除 `#订阅` 或 `#临时`）。规则存于 `settings` 并双端同步（见 4.4）。
- **熵减与延展操作**：浏览每张回顾卡片时提供三个高频快捷动作：
  - **写批注**：基于当下视角补充新思考并自动关联原卡片
  - **不再回顾**：标记 `review_excluded = true`，降低后续噪音
  - **移入回收站**：顺手清理过时信息，保持知识库高信噪比

### 2.6 随机漫步（Random Walk — 完全离线语义驱动）
- **完全离线本地语义近邻**：云端通过 Vertex AI `gemini-embedding-001`（`outputDimensionality = 256`）生成并量化为 256 字节 `int8` 向量，随增量同步下发至 Windows 与 Android 本地 SQLite（独立表 `memo_embeddings`）。随机漫步 100% 在本地 Rust 流式计算 256 字节整数余弦相似度（5 万条耗时约 5~15ms，断网可用、云端读费 \$0），在当前卡片下方实时推荐 **2~3 张跨日期、跨标签、语义相关的候选卡** 供点选跳转，同时提供「换一批」与「随机跳一张」。
- **防回环与多样性**：单次漫步记录 `visited_ids`，并在同一站内累计记录已展示过的候选作为 `exclude_ids`（连续点「换一批」不会在两批之间来回切换，候选耗尽时才回退到已展示过的卡片），优先筛选不同自然日（`Pacific/Auckland`）且非完全同标签集合的语义近邻；若当前卡片暂未生成向量或严格池不足，平滑回退/补齐为轻量跨日跨标签随机候选。
- **漫步结算明信片**：结束本次漫步时，展示本次漫步路径摘要（走过卡片数、跨越标签数、关联跳步轨迹），可选择一键将感悟保存为带 `@memo:<ULID>` 双向引用的新卡片。

### 2.7 混合检索、本地 CLI 与开放 API（AI & Integration）
- **双端本地混合语义检索（桌面端 `Ctrl+K` + Android 搜索页）**：
  - **轨道 A（本地瞬时关键词）**：基于 SQLite FTS5（`trigram`）与短词 `LIKE`，100~120ms 防抖瞬时出结果。
  - **轨道 B（混合语义 RRF 重排）**：非空查询防抖 400ms 后调用极简云端端点 `POST /api/v1/embed/query`（仅将搜索词转为 256 字节量化向量，**不读取任何卡片文档**；唯一的 Firestore 开销是对 `system_state` 做一次事务累加每日配额计数，即 1 读 1 写），随后在本地 Rust 对 `memo_embeddings` 算余弦相似度，并与按 FTS5 `bm25` 相关度排序的关键词结果（不足 3 字符的词项无相关度信号，按时间排序）做 **RRF 融合重排**；断网、未启用同步或本地暂无向量时静默降级为纯本地 FTS5 并明确提示状态。
  - 支持按标签、日期区间、是否含图片、是否星标进行结构化过滤（关键词与语义双轨道共用同一套过滤条件）。
- **本地 `cooldog` CLI（替代远程 Cloud Run MCP）**：
  - 提供独立 Rust CLI `crates/cooldog-cli`（产出 `cooldog.exe`），直接复用 `core-rs` 通过 WAL 并发读写桌面端同一份 SQLite，自动发现数据目录与 Windows Credential Manager 凭据，0 云端检索成本且原生支持全库 FTS5 + 混合语义检索（全命令支持 `--json` 输出，供 Claude Code / Antigravity 直接调用；详见 [docs/CLI_AGENT_GUIDE.md](CLI_AGENT_GUIDE.md)）。
  - **严格只读 + 追加安全边界**：仅开放 `tags` / `list` / `search` / `show` / `stats` / `sync` 与 `add`（默认 `source=ai`）/ `comment`（追加 `annotation_of` 批注卡，绝不改原卡），**不暴露修改或删除命令**；写入后通过 Windows Named Event 实时唤醒桌面端刷新与 2 秒防抖同步。
  - **跨进程并发保护**：`core-rs` 的 SQLite 写事务统一使用 `BEGIN IMMEDIATE`（先取写锁，再由 `busy_timeout` 排队，避免「先读后写」事务在另一进程提交后立即报 `SQLITE_BUSY`）；`SyncClient` 在整个推送/上传/拉取周期内持有数据目录下的 `.cooldog-sync.lock` 文件锁（最多等待 30 秒），桌面端与 CLI 不会同时同步，避免重复推送与重复上传附件。
- **Webhook 写入 API**：提供单人专用的 HTTP `POST /api/v1/webhook/memo` 接口，方便接入手机快捷指令、脚本或阅读软件自动导入。支持 `Idempotency-Key` 请求头防重放，并对新创建非空卡片尝试 3 秒预算内联生成向量。

### 2.8 双端 UI 布局规范（参考 Flomo）

整体视觉保持 Flomo 标志性的**浅灰画布 + 纯白圆角卡片 + 翠绿强调色 + 克制留白**风格，确保双端心智一致、打开即记：

#### Windows 桌面端（经典左右两栏布局）
```text
+-----------------------+-------------------------------------------------------+
| CoolDogFlomo     [同步]| 全部笔记 v                          [ Q Ctrl+K | 筛选 ]|
|                       +-------------------------------------------------------+
|  128    24     96     |  +-------------------------------------------------+  |
|  笔记   标签    天     |  | 现在的想法是...                                  |  |
|                       |  |                                                 |  |
|  [■ □ ■ ■ □ ■ ■]      |  | #  图片 | Aa  列表  有序  表格 | @       [发送] |  |
|  [□ ■ □ □ ■ ■ □]      |  +-------------------------------------------------+  |
|  十月   十一月  十二月 |                                                       |
|                       |  +-------------------------------------------------+  |
| [■ 全部笔记         ] |  | 2026-12-12 11:09                            ... |  |
|   ★ 置顶与星标        |  | #订阅                                           |  |
|   ✦ 每日回顾          |  | • Google AI Pro - $20/month                     |  |
|   ◎ 随机漫步          |  | • Claude Pro - $20/month                        |  |
|                       |  | [轻量自动样式表格区域]                           |  |
| 全部标签              |  | [缩略图1] [缩略图2]                              |  |
| ▸ # 订阅              |  +-------------------------------------------------+  |
| ▾ # 工具              |                                                       |
|     # 工具/笔记       |  +-------------------------------------------------+  |
|                       |  | 2026-12-12 10:57                            ... |  |
|   🗑 回收站           |  | ...卡片正文...  #工具                           |  |
+-----------------------+-------------------------------------------------------+
```
- **左侧边栏（固定约 240px）**：顶部应用名与静默同步状态点 → 3 项核心统计（笔记/标签/天数）→ 近 3 个月热力图（点击日期格即按日筛选）→ 核心视图入口（全部笔记 / 置顶与星标 / 每日回顾 / 随机漫步）→ 可折叠多级标签树 → 底部回收站与设置入口。
- **右侧主工作区**：
  - 顶部栏：当前视图/已选筛选条件面包屑 + `Ctrl+K` 混合搜索框与条件筛选按钮。
  - 速记输入卡：固定于时间流顶部，底栏工具依次为 `#` 标签、图片附件、`Aa` 格式（加粗/斜体/删除线/高亮）、无序列表、有序列表、**极简表格插入**、`@` 引用卡片、右侧发送按钮。
  - 卡片流：纵向滚动圆角白卡，依次呈现时间戳与操作菜单、正文与自动样式表格、独立图片缩略图条、以及折叠态的双向引用/批注入口。

#### Android 移动端（经典单栏卡片流 + 侧滑抽屉 + 悬浮速记）
- **主界面（Phase 4a MVP）**：顶部栏（左上角抽屉菜单图标 + 中间当前视图标题 + 右上角搜索图标）+ 全宽圆角卡片流；右下角常驻悬浮速记按钮（FAB）。
- **极速输入面板（Phase 4a MVP）**：点击悬浮按钮（或配置为启动直达速记）后立即弹出输入面板并拉起键盘，键盘上方紧贴单行可滑动工具栏（`#` 标签、拍照/选图、列表、插入表格模板、基础格式、发送按钮），断网秒存本地并立即关闭回到卡片流。输入框为**纯文本 Markdown**：工具栏按钮只负责插入对应语法（如 `**`、`- `、表格模板），不做所见即所得；卡片流中以只读方式渲染 Markdown 与表格（取舍见 3.2.3）。
- **左侧滑出抽屉（Navigation Drawer）**：MVP 阶段提供多级标签树、回收站与同步状态指示；Phase 4b 补齐与 Windows 左侧边栏完全一致的统计数字、热力图、每日回顾、随机漫步与完整搜索，实现零学习成本。

---

## 3. 高阶系统架构设计

### 3.1 总体架构图

```mermaid
flowchart TB
    subgraph Clients["双端本地优先客户端 + 本地 CLI（共享 Rust 内核 core-rs）"]
        Win["Windows 桌面端\n(Tauri v2 + Svelte + Tiptap + core-rs)"]
        CLI["cooldog-cli\n(供 Claude Code / Antigravity 本地调用)"]
        And["Android 移动端\n(Kotlin Compose + UniFFI + core-rs)"]
        WinDB["Windows 本地 SQLite\n(主表 + FTS5 + memo_embeddings + 同步队列)"]
        AndDB["Android 本地 SQLite\n(同构 schema + memo_embeddings)"]
        Win --> WinDB
        CLI -->|"WAL 并发读写 + Named Event 唤醒"| WinDB
        And --> AndDB
    end

    subgraph GCP["GCP 云端服务（Cloud Run + Firestore + Vertex AI）"]
        API["Cloud Run 统一 Rust 服务 (axum)\nSync API / Embed Query / Webhook / 定时 flush"]
        FS["Firestore Native Mode\n(文档主库含 256B embedding_i8，零向量索引)"]
        VAI["Vertex AI gemini-embedding-001\n(outputDimensionality=256，服务端 int8 量化)"]
        SM["GCP Secret Manager\n(单个 JSON Secret 存放各 Token / Drive 凭据)"]
        CS["Cloud Scheduler\n(每 10 分钟触发 /internal/flush)"]
        API <--> FS
        API --> VAI
        API --> SM
        CS -->|"定时触发"| API
    end

    subgraph GoogleDrive["Google Drive (个人 2TB 空间)"]
        MD["月度 Markdown 只读镜像\nCoolDogFlomo/Memos/2026/2026-12.md"]
        IMG["图片附件库（原图 + 缩略图）\nCoolDogFlomo/Attachments/2026/12/*.webp"]
        BAK["每周全量备份\nCoolDogFlomo/Backups/*.jsonl.gz"]
    end

    subgraph ExternalAI["外部 AI 与自动化生态"]
        Gemini["Google Gemini / NotebookLM\n(直接读取 Drive 月度 .md)"]
        WebhookSrc["快捷指令 / 自动化脚本\n(通过 Webhook 写入)"]
    end

    Win <-->|"HTTPS 增量同步(含 256B 向量) + /embed/query"| API
    And <-->|"HTTPS 增量同步(含 256B 向量) + /embed/query"| API
    CLI -.->|"可选 --sync 或由桌面端推送"| API
    API -->|"定时重写 dirty 月份"| MD
    API <-->|"图片上传/代理拉取"| IMG
    API -->|"每周全量导出(不含向量)"| BAK
    WebhookSrc -->|"POST Webhook"| API
    Gemini -.->|"原生读取"| MD
```

---

### 3.2 客户端技术选型与权衡

#### 3.2.1 共享核心层：`core-rs`（纯 Rust Crate）
将全部不依赖 UI 的核心能力下沉到独立的 Rust 库 `core-rs`，Windows 与 Android 100% 复用，彻底避免双端逻辑漂移：
- **本地持久化**：SQLite（`rusqlite`，启用 `bundled` 特性，保证双端 SQLite 版本一致且自带 FTS5）+ FTS5 中文全文检索：先使用 SQLite 内置的 `trigram` 分词器；多词查询按空格拆词后**逐词判断长度**：`< 3` 字符的词项退回 `LIKE`（转义 `%` 和 `_`），`≥ 3` 字符的词项走 FTS5 `trigram` 取交集（5 万条规模下均为毫秒级），确有需要再接入 jieba 分词。
- **语法与标签引擎**：解析轻量 Markdown、自动提取 `#a/b/c` 多级标签与 `@memo:<ULID>` 引用关系、构建标签树；作为标签与引用解析的唯一权威实现（语法边界见 2.2、2.3）。
- **增量同步状态机**：管理本地 `outbox` 待同步队列（按字段记录变更与递增 `local_seq`）、携带 `base_content_hash` 推送、按集合独立维护 `(server_updated_at, id)` 复合游标分页拉取、落地冲突副本与墓碑、图片压缩（转 WebP + 生成缩略图）与断点上传队列（详见第 5 节）。
- **本地计算**：热力图统计聚合（按用户时区分桶）、每日回顾本地兜底选卡逻辑。

#### 3.2.2 Windows 桌面端：Tauri v2 + 极简前端（Svelte 5 + Tiptap）
> **关于「Tauri v2」vs「纯 Rust 原生 GUI（GPUI / Slint / iced）」的透明权衡**：
> - **为何选择 Tauri v2 + 轻量前端**：它打包为**独立原生 `.exe` 桌面应用**（非浏览器，不捆绑 Chromium，直接调用 Windows 系统内置 WebView2，安装包仅 ~6~10MB，采用无虚拟 DOM 的 Svelte 5；WebView2 是多进程架构，计入全部进程后常驻内存通常在 **100MB 以上**（以实测为准），仍远低于 Electron 的 300~600MB）。最关键的是，你需要**即时渲染 Markdown 编辑器 + 极简交互式表格（一键插入/自动样式/快捷增删行列）+ 中文输入法（IME）候选框精准跟随 + `#` 标签浮层补全 + 跨行选区复制**，这些基于 **Tiptap（ProseMirror）** + GFM Markdown 双向序列化可原生丝滑实现、零踩坑（其交互范式与 Flomo 自身编辑器高度一致）；而纯 Rust 原生 GUI 目前在富文本表格与中文 IME 生态上仍需手写大量底层排版代码，研发成本高出一个数量级。
> - **解耦保障**：由于所有核心数据与业务都在 `core-rs` 中，UI 层仅是极薄的渲染壳，未来若纯 Rust GUI 的编辑器生态完全成熟，可无痛替换壳层。

#### 3.2.3 Android 移动端：Kotlin + Jetpack Compose + `core-rs`（通过 UniFFI 绑定）
- **为何选原生 Compose 而非跨端 WebView**：Android 端你的核心诉求是「极速离线速记 + 拍照/选图 + 后台静默同步」。原生 Jetpack Compose 冷启动极快（<300ms）、内存占用极低、原生相机/相册权限与体验最好，且能直接利用 Android `WorkManager` 在网络恢复或充电时静默同步；通过 Mozilla `UniFFI` 直接调用 `core-rs`，Android 端只需写简洁的 UI 与系统适配层。
- **编辑器取舍**：Compose 生态没有 ProseMirror 级别的富文本编辑器，原生实现即时渲染 + 交互表格的成本与 3.2.2 中论证的一样高。因此移动端输入面板采用纯文本 Markdown + 语法插入工具栏（见 2.8），卡片流只读渲染；若后续确需所见即所得，可仅在输入面板内嵌 WebView 复用桌面端 Tiptap 编辑器。
- **尽早验证**：在 Phase 1 就完成一次 `core-rs` 到 Android 的交叉编译与 UniFFI 冒烟测试，避免到 Phase 4 才发现内核 API（异步、回调、错误类型）不适合 FFI。

---

### 3.3 云端后端与 Google Drive 协同架构

#### 3.3.1 Cloud Run（Rust `axum` 单体微服务）
- 与客户端统一使用 Rust，直接复用 `core-rs` 中的 DTO 与 Markdown 序列化模块。
- **按需缩容到 0（Scale-to-Zero）**：无请求时不计费；冷启动包括实例调度、读取密钥、建立 Firestore 连接，预计在 1 秒左右（可开启 Startup CPU Boost，以实测为准）。客户端本地优先、同步在后台进行，对体验影响很小。
- **不依赖进程内后台任务**：Cloud Run 默认按请求分配 CPU，响应返回后 CPU 被限流、实例可能随时回收，进程内的防抖定时器和后台协程都不可靠。因此：
  - 需要即时完成的工作（小批量推送的 embedding 生成）在请求内同步完成（`gemini-embedding-001` 在线接口每次只接受 1 条输入，因此按单条 `:predict` 最多 3 路并发调用，并设置 4 秒总时间预算；**空正文或纯空白卡片跳过调用**；超量/超时/失败均标记 `embedding_pending = true` 降级为异步补齐）；
  - 可以延迟的工作（Drive 镜像重写、embedding 失败重试与存量回填、回收站到期清理、已彻底删除附件的 Drive 文件异步删除、每周备份）统一由 Cloud Scheduler 每 10 分钟调用一次 `/internal/flush`，待办状态全部存在 Firestore，处理过程幂等、可重入。
- 在同一个服务进程内暴露四组路由，减少运维面：
  - `/api/v1/sync/*`：增量拉取（Pull，携带 256B `embedding_i8`）、批量推送（Push，≤5 条内联生成向量并立即回传 `inline_embeddings`）、图片上传/读取代理
  - `/api/v1/embed/query`：将搜索词单次调用 Vertex AI 转为 256 字节量化向量（不读卡片文档，仅事务累加一次每日配额计数；供双端与 CLI 本地混合检索）
  - `/api/v1/webhook/memo`：外部快捷写入接口（含幂等与 3s 内联向量生成）
  - `/internal/flush`：仅供 Cloud Scheduler 定时调用的后台任务入口（含每轮最多 40 条向量回填与单日配额熔断；回填最多只用到每日上限的 **80%**，其余 20% 留给搜索词向量与推送/Webhook 内联生成，存量回填期间语义搜索不会被挤占）
- **直接调用 REST API**：Firestore REST v1、Google Drive REST v3 与 Vertex AI Online Prediction 均直接由 Rust `reqwest` + GCP 访问令牌调用，零重型 SDK 依赖。

#### 3.3.2 Firestore Native Mode（零向量索引、零检索读费）
- **256 维 int8 量化存储**：每条活跃卡片文档仅以 `bytesValue` 存储 256 字节量化向量 `embedding_i8` 与对应 `embedding_content_hash`，**不建任何 Firestore 向量索引**，并通过 `fieldOverrides` 关闭 `content`、`embedding_i8`、`flag_updated_at` 的单字段索引。
- **极致容量与成本**：5 万条规模下向量仅占约 14 MB；即便 100 万条规模也仅占约 270 MB，且漫步与语义检索全部在客户端本地 SQLite + Rust 完成，Firestore 端检索读费始终为 **\$0**。
- **增量下发与回填**：推送小批量（≤5 条）时服务端内联生成并随 `SyncPushResponse.inline_embeddings` 即时回传；大批量/存量/超时失败由 `/internal/flush` 通过复合索引 `(is_active ASC, embedding_pending ASC)` 每轮回填最多 40 条并推进 `server_updated_at`，双端在后续增量 pull 自动拉取到本地 `memo_embeddings` 表。
- **失败分类与重试上限**：Vertex AI 返回 HTTP 400 或无效向量属于「这条输入永远不会成功」的永久失败，服务端在仅云端字段 `embedding_attempts` 中累加次数，累计 3 次后清除 `embedding_pending`、移出回填队列（正文修改后次数清零并重新排队），单条失败只记日志、不触发告警；超时、429、5xx、认证错误属于暂时性失败，不计次数、下轮重试。同一轮内连续 3 次失败会中止本轮回填并以 HTTP 500 触发告警。

#### 3.3.3 Google Drive 三重职责（零小文件地狱）
- **职责 A：按月聚合的纯 Markdown 镜像**
  - 目录结构：`CoolDogFlomo/Memos/2026/2026-12.md`（10 年仅约 120 个文件）。
  - **更新机制**：当某个月份的卡片发生 **`content`、`attachment_ids`、`deleted_at`、`purged_at` 任一变化**，或**附件上传落库**时，后端在 Firestore 中标记该卡片归属月份为 `dirty`。定时任务（每 10 分钟）重新渲染每个 dirty 月份的**单文件**，并按已记录的 `drive_file_id` 覆盖更新（Drive 按文件 ID 寻址，按名称上传会产生同名副本，见 4.5）。仅修改星标、置顶、回顾时间等不出现在镜像中的字段时不标记 dirty。月份固定按 `Pacific/Auckland` 时区划分。
  - **只读镜像**：镜像由后端单向生成，在 Drive 中直接修改 `.md` 会在下次重写时被覆盖。
  - **文件格式示例**：
    ```markdown
    # 2026-12

    ## 2026-12-12 11:09:00 <!-- id:01JF... -->
    #订阅
    - Google AI Pro - $20/month
    - Claude Pro - $20/month

    ![img](../../Attachments/2026/12/<attachment_id>.webp)

    ---

    ## 2026-12-12 10:57:00 <!-- id:01JF... -->
    最近发现 Obsidian 逐渐退化为写周报和日记的工具... #工具
    ```
  - **AI 友好度与路径规则**：既保留可读性和标准 Markdown 相对路径图片链接，又能直接被 Google Drive 中的 Gemini 检索或按月/按年一键导入 NotebookLM。注意：镜像文件位于 `Memos/YYYY/` 下，渲染图片链接时必须直接拼接附件元数据中的 `../../{attachment.drive_rel_path}`（不要按卡片的 `created_at` 年月硬拼，以防跨月编辑补图时路径错位）；相对路径只在通过 Google 云端硬盘桌面版同步到本地后才有效，Drive 网页端按文件 ID 寻址，不解析相对路径。
- **职责 B：图片附件存储（原图 + 缩略图）**
  - 目录结构：`CoolDogFlomo/Attachments/YYYY/MM/<attachment_id>.webp`，缩略图为同目录下的 `<attachment_id>_thumb.webp`。
  - 客户端拍照/选图后先在本地压缩为高画质 WebP（例如长边上限 2048px，单张通常 100~400KB）并生成 300px 缩略图存入本地缓存，后台通过 Cloud Run 将原图与缩略图一并上传至 Drive，充分利用个人 2TB 空间。其他设备的列表先拉取缩略图，点击看大图时再按需拉取原图。若图片尚未上传完成前卡片就被删除，客户端直接取消上传任务并清理本地临时文件。
  - **目录创建幂等性**：Google Drive 允许同名文件夹，初始化 `Memos/YYYY`、`Attachments/YYYY/MM` 等目录时，先按 `name + parentId` 查询是否已存在并配合 Firestore 锁/串行化落库 `drive_folders`，防止并发创建出同名目录。
- **职责 C：每周全量备份**
  - `.md` 镜像是有损的（不含星标、置顶、回顾状态、批注关系等），而且同步出错时错误会扩散到所有设备和镜像，因此需要另做真正的备份。
  - 定时任务每周（由 `system_state.last_backup_at` 判定）把全部卡片、附件元数据、标签与设置分页流式导出为 `CoolDogFlomo/Backups/YYYY-MM-DD.jsonl.gz`，**导出时排除可重算的 `embedding_i8` / `embedding_content_hash` 向量字段**（向量可由正文重新生成，不必占用备份体积），按保留策略清理旧备份；配套恢复脚本可从任一备份重建 Firestore，并将活跃卡片标记为 `embedding_pending = true` 逐步回填向量。

---

## 4. 核心数据模型设计

本地 SQLite 与云端 Firestore 保持同构的逻辑模型，使用 **ULID**（有序、客户端离线可生成、全局唯一）作为主键。SQLite 没有数组类型，下表中的数组字段在本地以关联表存储，例如 `memo_tags(memo_id, tag)`（带索引，用于标签树计数与组合筛选），引用关系同理：

### 4.1 笔记卡片 (`memos`)
| 字段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `id` | `TEXT (ULID)` | 全局唯一主键，按时间单调递增 |
| `content` | `TEXT` | 轻量 Markdown 原文（内含 `#tag` 与 `@memo:<ULID>`） |
| `content_hash` | `TEXT` | 正文哈希；用于正文并发冲突基线比对，以及判断是否需要重新生成 embedding |
| `tags` | `TEXT[]` | 解析后的完整标签路径数组，如 `["工具", "工具/笔记"]`（自动展开祖先节点以加速父标签查询） |
| `referenced_ids` | `TEXT[]` | 当前卡片引用的历史卡片 ID 列表（支撑正向引用与反向链接） |
| `annotation_of` | `TEXT?` | 批注所指向的原卡片 ID（非空表示这是一条批注，用于与普通 `@` 引用区分） |
| `attachment_ids` | `TEXT[]` | 挂载的图片附件 ID 列表（有序；附件归属与顺序以此为准，双端并发增删按增量操作合并） |
| `is_pinned` | `BOOL` | 是否置顶 |
| `is_starred` | `BOOL` | 是否星标收藏 |
| `review_excluded` | `BOOL` | 是否在「每日回顾」中排除 |
| `flag_updated_at` | `JSON` | 置顶 / 星标 / 回顾排除 / 软删除与恢复（`deleted_at`）等标记字段各自的最后修改时间，用于字段级 LWW |
| `last_reviewed_at` | `TIMESTAMP?` | 上次在每日回顾中展示的时间（合并时取较大值） |
| `prev_reviewed_at` | `TIMESTAMP?` | 早于 `last_reviewed_at` 所在自然日（`Pacific/Auckland`）的上一次回顾时间，用于防止跨端今日标已看导致沉睡池排序漂移 |
| `created_at` | `TIMESTAMP` | 客户端创建时间（按用户时区决定热力图归属与 Drive 归档月份） |
| `updated_at` | `TIMESTAMP` | 最后修改时间（客户端时钟，仅用于展示与排序，不参与冲突判定） |
| `server_updated_at` | `TIMESTAMP` | 服务端提交时间（取 Firestore 提交时间戳，不用服务实例时钟）；与 `id` 组成增量同步游标（不再用于正文冲突判定） |
| `deleted_at` | `TIMESTAMP?` | 软删除时间（非空表示在回收站，30 天后由定时任务转为墓碑） |
| `purged_at` | `TIMESTAMP?` | 彻底删除时间；非空表示墓碑（正文、向量、附件关联已清除，仅保留 ID，用于把删除同步到其他设备） |
| `embedding_i8` | `BYTES(256)?` | Vertex AI `gemini-embedding-001`（256 维）量化后的 `int8` 向量；Firestore 关闭单字段索引，双端同步后独立存于 SQLite `memo_embeddings` 表 |
| `embedding_content_hash` | `TEXT?` | 对应 `embedding_i8` 的正文哈希，正文变更后本地与云端旧向量自动失效 |
| `is_active` *(仅云端)* | `BOOL` | 派生布尔字段（`deleted_at == null && purged_at == null`），用于月度镜像与待回填向量查询 pre-filter |
| `embedding_pending` *(仅云端)* | `BOOL` | 向量待生成（生成失败、大批量降级或存量回填），由 `/internal/flush` 按 `(is_active, embedding_pending)` 索引处理 |
| `embedding_attempts` *(仅云端)* | `INT` | 当前正文被 Vertex AI 永久拒绝（HTTP 400 / 无效向量）的次数；达到 3 次后清除 `embedding_pending`，正文变更时清零 |

### 4.2 图片附件 (`attachments`)
| 字段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `id` | `TEXT (ULID)` | 附件唯一 ID |
| `memo_id` | `TEXT` | 所属卡片 ID（反向索引；归属与顺序以 `memos.attachment_ids` 为准） |
| `mime_type` | `TEXT` | 如 `image/webp` / `image/jpeg` |
| `width` / `height` | `INT` | 原图宽高（用于卡片底部网格防抖动排版） |
| `size_bytes` | `INT` | 文件字节数 |
| `sha256` | `TEXT` | 内容校验和（防重复上传） |
| `drive_file_id` | `TEXT?` | Google Drive 文件 ID（上传完成后回填） |
| `thumb_drive_file_id` | `TEXT?` | 缩略图的 Google Drive 文件 ID（上传完成后回填） |
| `drive_rel_path` | `TEXT` | 如 `Attachments/2026/12/<id>.webp` |
| `local_thumb_path` *(仅本地)* | `TEXT?` | 本地缩略图缓存路径 |
| `updated_at` / `server_updated_at` / `deleted_at` | `TIMESTAMP` | 与 `memos` 相同的同步字段，使附件元数据可以增量同步；`deleted_at` 非空表示附件已被移除或随卡片彻底删除 |
| `drive_deleted_at` *(仅云端)* | `TIMESTAMP?` | 标记 Drive 原图与缩略图是否已由定时任务异步删除（避免清空回收站时残留孤儿文件） |

### 4.3 标签属性 (`tags`)
标签树本身由 `memos.tags` 实时推导；本表只保存用户设置的标签属性。「清理空标签」或标签重命名时通过 `deleted_at` 同步删除旧条目。

| 字段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `id` *(云端文档 ID)* | `TEXT` | 本地 SQLite 以 `path` 为主键；**Firestore 文档 ID 使用 `path` 的确定性编码（如 `SHA-256 hex` 或 `base64url`）**，因 Firestore 文档 ID 禁止包含 `/` |
| `path` | `TEXT` | 完整标签路径，如 `工具/笔记` |
| `is_pinned` | `BOOL` | 是否置顶 |
| `updated_at` / `server_updated_at` | `TIMESTAMP` | 同步字段（LWW） |
| `deleted_at` | `TIMESTAMP?` | 软删除/墓碑标记，使「清理空标签」或重命名后的删除能可靠同步到另一端 |

### 4.4 设置 (`settings`)
| 字段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `key` | `TEXT` | 设置项，如 `review.daily_count`、`review.range`、`review.tag_whitelist`、`review.tag_blacklist` |
| `value` | `JSON` | 设置值 |
| `updated_at` / `server_updated_at` | `TIMESTAMP` | 同步字段（按项 LWW） |

### 4.5 云端内部状态（仅 Firestore，不同步到客户端）
| 集合 | 主要字段 | 说明 |
| :--- | :--- | :--- |
| `drive_months` | `month`、`drive_file_id`、`dirty`、`dirty_since` | 月度镜像的 Drive 文件 ID 与待重写标记 |
| `drive_folders` | `path`、`drive_file_id` | `CoolDogFlomo/` 下各目录的 Drive 文件 ID（创建前先查再建并串行化） |
| `idempotency_keys` | `key`、`memo_id`、`created_at` | Webhook 幂等键（定期过期） |
| `system_state` | `last_backup_at`、`daily_embedding_date`、`daily_embedding_count` | 记录最近一次每周全量备份时间，以及单日 Vertex AI 调用配额熔断计数 |

---

## 5. 双端增量同步机制

```mermaid
sequenceDiagram
    participant C as 客户端 (Windows / Android)
    participant DB as 本地 SQLite
    participant S as Cloud Run Sync API
    participant FS as Firestore
    participant VAI as Vertex AI
    participant CS as Cloud Scheduler
    participant GD as Google Drive

    Note over C,DB: 1. 离线/在线即时写入
    C->>DB: 写入 memo + 加入 sync_outbox (按字段记录变更与递增 local_seq，毫秒级完成 UI 更新)

    Note over C,VAI: 2. 后台分批推送 (启动时 / 编辑防抖 2s 后 / 网络恢复时)
    C->>S: POST /sync/push (分批变更列表，正文修改携带 base_content_hash)
    opt 正文非空且 content_hash 发生变化 (未超批量/超时预算)
        S->>VAI: 批量同步生成 embedding (失败或超预算则标记 embedding_pending)
    end
    S->>FS: 事务内按 base_content_hash 校验正文并合并字段，server_updated_at 取提交时间，按需标 dirty
    S-->>C: 返回每条变更确认结果 (含冲突副本) 与新的 server_updated_at
    C->>DB: 仅清理 seq <= pushed_seq 的 outbox 字段变更 (防止推送期间新编辑丢失)

    Note over C,FS: 3. 分集合增量拉取 (推送后 / 窗口获得焦点或回到前台时 / 前台每 5 分钟)
    C->>S: POST /sync/pull (携带 memos / attachments / tags / settings 各自游标)
    S->>FS: 各集合按 (server_updated_at, 文档 ID) 从游标分页读取，memos 携带 256B embedding_i8（不读取旧版 embedding 字段）
    S-->>C: 返回各集合增量记录 (含墓碑) + 新游标组 + has_more
    C->>DB: 优先落地 attachments 再落地 memos/tags/settings + 更新 FTS5 + 保存新游标

    Note over CS,GD: 4. 定时任务 (每 10 分钟)
    CS->>S: POST /internal/flush (OIDC 身份令牌)
    S->>FS: 读取 dirty 月份 / embedding_pending / 到期回收站 / 待删 Drive 附件 / 备份状态
    S->>GD: 重写 dirty 月份 .md、清理已彻底删除附件的 Drive 文件 (每周流式导出无向量备份)
    S->>FS: 清除 dirty，回填 embedding，到期卡片转墓碑，更新 drive_deleted_at / last_backup_at
```

- **冲突处理（确保不丢字）**：
  - **正文**：推送正文修改时携带修改前的 **`base_content_hash`**（不再用整条文档的 `server_updated_at` 判正文冲突）。服务端在事务内比较：若 `client.base_content_hash == server.content_hash` 则直接写入新正文；若不一致且新旧正文不同，则保留服务端版本，并把客户端版本另存为一张「冲突副本」卡片（正文开头注明来源设备与时间），两端都会同步到。判定完全不依赖客户端时钟，且彻底避免「一端改星标/置顶推进了 `server_updated_at`，另一端改正文却被误判正文冲突」的 bug。
  - **标记字段与软删除**（`is_pinned` / `is_starred` / `review_excluded` / `deleted_at`）：字段级 LWW，按 `flag_updated_at` 中各字段的最后修改时间取较新者；`last_reviewed_at` 取较大值。
  - **附件列表（`attachment_ids`）**：outbox 记录附件的增量增删操作（`add_attachment_ids` / `remove_attachment_ids`）并在服务端合并去重，避免双端离线各加一张图时互相覆盖丢图。
  - **墓碑保护（`purged_at != null`）**：若服务端文档已彻底删除成为墓碑，忽略客户端发来的纯元数据更新（星标/置顶/回顾）；若客户端发来新的正文修改，则保留墓碑不动、把客户端正文另存为一条独立新卡片（冲突副本），既不丢字也不复活半残文档。
  - outbox 按字段记录变更与递增 `local_seq`，推送返回后**只清除 `seq <= pushed_seq` 的变更**，避免在 push 请求飞行期间用户继续编辑同一张卡片时新修改被误删。
- **多表独立游标与拉取顺序**：
  - `memos`、`attachments`、`tags`、`settings` 在 Firestore 属于 4 个独立集合，客户端按集合分别维护 `(server_updated_at, id)` 复合游标，服务端分别按 `orderBy(server_updated_at, __name__)` + `startAfter` 分页（每页如 500 条）。
  - `server_updated_at` 一律取 Firestore 的提交时间（`serverTimestamp`），不用 Cloud Run 实例时钟；每次拉取可将游标时间戳回拨 5 秒（配合本地幂等 upsert），彻底规避 Firestore 并发提交的极短可见性乱序窗口。
  - 客户端落地增量数据时优先写入 `attachments` 再写入 `memos`，且 UI 对暂未拉取到元数据的 `attachment_id` 做占位容错。
- **批量变更限流（如标签重命名）**：客户端推送自动分批（如每批 ≤ 50 条，避开 Firestore 单事务 500 次写上限）；若单批需重算 embedding 的卡片数超过请求预算或超时，服务端直接标记 `embedding_pending = true` 交由 `/internal/flush` 分批补齐，保证推送本身快速返回。
- **删除传播与 Drive 附件清理**：软删除通过 `deleted_at` 同步；彻底删除（手动清空或 30 天到期）时不物理删除文档，而是清除正文、向量与附件关联，写入 `purged_at`（同时置 `is_active = false`）作为墓碑永久保留，并将对应 `attachments` 标记 `deleted_at`；Drive 上的原图与缩略图由 `/internal/flush` 异步物理删除并回填 `drive_deleted_at`，避免客户端清空回收站时卡顿或残留孤儿文件。
- **只在需要时重算向量与镜像**：服务端比较 `content_hash`，仅在正文非空且变化时重新生成 256B `embedding_i8`（定时任务回写向量时会通过 `REQUEST_TIME` 推进 `server_updated_at`，确保双端自动增量拉取最新向量到本地 `memo_embeddings`）；`content`、`attachment_ids`、`deleted_at`、`purged_at` 变化或附件上传落库时标记对应月份 `dirty`。
- **图片异步流**：卡片文本先同步（毫秒级），图片附件走独立的上传队列，原图与缩略图一并上传；若某端暂未下载原图，列表先显示占位或拉取缩略图，点击看大图时按需从后端流式拉取并缓存到本地。

---

## 6. 极简安全模型（单人自用）

无需账号注册、OAuth 登录页面或 RBAC，保持最小可用且牢不可破的安全防线：

1. **传输加密**：Cloud Run 默认强制全链路 HTTPS（TLS 1.3）。
2. **多 Token 隔离**（各自独立、泄露后可单独吊销；服务端使用常量时间比较校验 Bearer Token，且全部密钥与 Drive 凭据打包存入 **1 个 JSON Secret** 以减少 Secret Manager 冷启动访问次数）：
   - `MASTER_API_TOKEN`（256-bit 随机密钥）：仅用于 Windows / Android 客户端同步；桌面端存于 Windows Credential Manager，Android 端存于 Android Keystore。
   - 本地 `cooldog` CLI 不使用独立 Token：它直接读写本机 SQLite，只在 `search`（语义向量）与 `--sync` / `sync` 时复用 Windows Credential Manager 中的 `MASTER_API_TOKEN`。阶段三已用本地 CLI 取代远程 MCP Server，原 `MCP_TOKEN` 已移除（Secret JSON 中残留的 `mcp_token` 键会被忽略）。
   - `WEBHOOK_TOKEN`（独立 256-bit 密钥）：仅允许 `POST /api/v1/webhook/memo` 追加写入，无读取与删除权限。
   - `/internal/flush` 不使用以上 Token，只接受 Cloud Scheduler 的 OIDC 身份令牌（服务端校验签发的服务账号）。
3. **Google Drive 最小权限**：使用 OAuth2 的 `drive.file` 作用域（而非全盘读写），应用仅能访问自己创建的 `CoolDogFlomo/` 目录下的文件；Refresh Token 加密存储在 GCP Secret Manager 中。
   - **OAuth 应用必须发布为「正式版」**：个人 Gmail 账号只能创建「外部」类型的 OAuth 应用，若发布状态停留在「测试」，refresh token 7 天后失效，镜像会每周静默中断。`drive.file` 属于非敏感权限，一般无需 Google 审核（首次本人授权若出现未验证应用提示，点「高级 → 继续」即可）。
   - **首次授权与失效告警**：通过一次性的本地授权脚本完成 OAuth 同意并获取 refresh token，写入 Secret Manager；之后不需要任何登录页面。同时为 `/internal/flush` 配置 Cloud Monitoring 错误邮件告警，避免改密或授权意外吊销导致镜像与备份静默中断。
4. **费用防护**：Cloud Run 设置 `--max-instances=2` 防止异常流量拉起大量实例；服务端基于 `system_state` 为 Vertex AI Embedding 设置单日调用次数上限熔断（防止客户端异常死循环刷爆配额；定时回填最多使用上限的 80%，永久失败的卡片 3 次后不再重试）；在 GCP 中为项目设置预算提醒（例如每月 \$2）。

---

## 7. 月度成本估算（基于个人单人高频使用）

假设每天记录 15 条笔记（约 450 条/月、5,400 条/年），每月上传 100 张图片，每天进行 20 次语义检索/随机漫步/CLI 查询，定时任务每 10 分钟运行一次：

| GCP / Google 组件 | 个人月度用量估算 | 计费规则与免费额度 | 预估月费 |
| :--- | :--- | :--- | :--- |
| **Cloud Run** | ~8,000 次请求（含每月约 4,300 次定时任务）/ 极短 CPU 时长 | 每月免费 200 万次请求 + 18 万 vCPU 秒 | **\$0.00** |
| **Firestore Native** | ~10~20 万次读（每次重写月度镜像需读取整月约 450 条）/ ~1 万次写 / 前几年 < 200MB 存储 | 免费 1 GiB + 每日 5 万读 / 2 万写（按日计，日均远低于上限） | **\$0.00** |
| **Vertex AI Embedding** | ~10 万 ~ 50 万 tokens/月（新卡片 + `/embed/query` 搜索词） | `gemini-embedding-001` 256 维按输入 token 计费 | **约 \$0.02** |
| **Secret Manager** | 1 个合并 JSON 密钥版本（每次冷启动访问 1 次，约 4,300~5,000 次/月） | 免费 6 个活跃密钥版本 + 1 万次访问 | **\$0.00** |
| **Cloud Scheduler** | 1 个定时任务 | 每个结算账号免费 3 个任务 | **\$0.00** |
| **Google Drive（已有 2TB）** | 月度 `.md` + WebP 图片（年增 ~500MB） | 复用 Google AI Pro 自带空间 | **\$0.00** |
| **合计** | — | **零 Firestore 向量索引，GCP \$10/月赠金绰绰有余** | **约 \$0.02 ~ \$0.10 / 月** |

- **长期存储**：5 万条规模下 256B `int8` 向量仅占约 14 MB（即便 100 万条也仅约 270 MB），且关闭了 `content` / `embedding_i8` / `flag_updated_at` 单字段索引，彻底远离存储与检索读费压力。
- **新设备首次全量同步**：会一次读取全部文档（5 万条约 5 万次读），当天可能超出免费读额度，费用同样可以忽略。

---

## 8. 推荐仓库结构与分阶段实施路线

### 8.1 Monorepo 目录规划
```text
CoolDogFlomo/
├── docs/
│   └── DESIGN.md               # 本文档
├── crates/
│   ├── core-rs/                # 共享 Rust 内核（SQLite/FTS5、256B int8 向量检索/漫步、Markdown/Tag解析、同步引擎）
│   ├── core-uniffi/            # 暴露给 Android Kotlin 的 UniFFI 绑定层
│   ├── cooldog-cli/            # 本地只读+追加 CLI（供 Claude Code / Antigravity 直接调用）
│   └── server/                 # GCP Cloud Run 后端（Sync API + /embed/query + Webhook + Drive镜像 + flush回填）
├── apps/
│   ├── desktop/                # Windows 桌面端（Tauri v2 + Svelte 5 + Tiptap）
│   └── android/                # Android 移动端（Kotlin + Jetpack Compose）
└── infra/
    └── cloudrun/               # Dockerfile 与一键部署脚本（gcloud run deploy）
```

### 8.2 分阶段里程碑（Roadmap）

| 阶段 | 核心交付物 | 验收标准 |
| :--- | :--- | :--- |
| **Phase 1: 内核与 Windows 离线 MVP** | `core-rs` + Windows 桌面端 + Android 交叉编译冒烟 | 断网可用：Flomo 风格两栏布局、即时渲染速记与极简表格、多级 `#tag` 自动新建与筛选、热力图点击按日查看、图片附件、置顶/星标、批注引用、回收站、本地 FTS5 搜索；标签语法测试集通过（内核与编辑器共用）；`core-rs` 能交叉编译到 Android 并通过 UniFFI 跑通一次增删查 |
| **Phase 2: GCP 云端同步与 Drive 镜像** | `server`（Cloud Run + Firestore + Drive + Cloud Scheduler） | 开工前先验证 Rust 调用 Firestore / Drive API；桌面端在线增量同步（`base_content_hash` 冲突副本、多集合游标、outbox `local_seq` 保护、墓碑删除与 Drive 附件异步清理）、原图与缩略图上传至 Google Drive、定时任务按月重写 `YYYY-MM.md` 镜像、每周流式全量备份（排除向量）且可恢复、Webhook 写入接口可用（幂等） |
| **Phase 3: 本地向量混合检索、离线语义漫步与本地 CLI** | Vertex AI 256B int8 量化向量 + 双端纯本地计算 + `cooldog-cli` | 零 Firestore 向量索引；服务端提供推送/Webhook 内联生成、`/internal/flush` 批量回填与 `/api/v1/embed/query`；Windows 与 Android 双端均升级双轨防抖混合语义检索（断网降级 FTS5）与完全离线语义「随机漫步」（2~3 张跨日跨标签候选卡）；修复每日回顾 `prev_reviewed_at` 跨端漂移；交付本地只读+追加 `cooldog-cli` 并与桌面端实时联动 |
| **Phase 4a: Android 极速速记 MVP** | `core-uniffi` + Kotlin Compose App | 手机端秒开离线速记、拍照/选图附件、卡片流与基础标签筛选、与 Windows 双端静默双向同步 |
| **Phase 4b: Android 完整浏览体验** | 移动端侧滑抽屉与回顾漫步 | 补齐移动端统计数字、热力图、每日回顾、随机漫步与完整搜索，体验与 Windows 左侧边栏完全对齐 |
