# CoolDogFlomo CLI (`cooldog`) — AI Agent 使用指南

`cooldog` 是 CoolDogFlomo 的本地命令行工具，直接复用 `core-rs` 读写桌面端同一份 SQLite 数据库（WAL 并发安全），为本地 AI Agent（如 Claude Code、Antigravity）提供 **0 云端检索成本、毫秒级 FTS5 + 混合语义检索** 与 **安全的只读 + 追加写入** 能力。

---

## 1. 安全边界

为防止外部 Agent 误改或误删个人笔记，`cooldog` **严格只开放读 + 追加能力**：

- ✅ 支持读取：标签树（`tags`）、结构化列表（`list`）、混合语义搜索（`search`）、单卡详情与关联网络（`show`）、库统计与向量覆盖率（`stats`）
- ✅ 支持安全写入：追加新卡片（`add`，默认 `source=ai`）、给已有活跃卡片追加批注卡（`comment`，写入 `annotation_of`，**绝不修改原卡正文**）
- ✅ 支持同步：执行增量同步（`sync`）
- ❌ **绝不提供**覆盖编辑（`edit`/`update`）、软删除（`delete`）或彻底清除（`purge`）命令

---

## 2. 构建与加入 PATH（Windows）

在仓库根目录执行：

```powershell
cargo build -p cooldog-cli --release
```

编译产物位于：`target\release\cooldog.exe`。

推荐复制到用户工具目录并加入系统 `PATH`（例如 `C:\Users\<你>\bin\cooldog.exe`）：

```powershell
New-Item -ItemType Directory -Force "$HOME\bin" | Out-Null
Copy-Item .\target\release\cooldog.exe "$HOME\bin\cooldog.exe" -Force
```

然后确认在任意终端可执行：

```powershell
cooldog stats
```

---

## 3. 数据目录与同步凭据自动发现

无需额外配置文件，`cooldog` 会自动与 Windows 桌面端共享数据与凭据：

1. **数据目录优先级**：
   1. `--data-dir <PATH>`
   2. 环境变量 `COOLDOG_DATA_DIR`
   3. 默认桌面端目录：`%APPDATA%\com.cooldog.flomo`
2. **同步配置与密钥**：
   - 自动读取数据目录下的 `desktop_prefs.json`（`sync_enabled`、`server_url`、`device_name`）
   - 自动读取 Windows Credential Manager 中 `CoolDogFlomo` / `master_api_token`
   - 也可按需用 `--server-url` / `--token`（或环境变量 `COOLDOG_SERVER_URL` / `COOLDOG_MASTER_TOKEN`）覆盖
3. **与运行中的桌面端实时联动**：
   - 执行 `cooldog add`、`cooldog comment` 或 `cooldog sync` 后，会自动通过 Windows Named Event 唤醒运行中的桌面端，前端静默刷新列表/标签树并触发 2 秒防抖自动上云同步。
   - 若桌面端未打开，可附加 `--sync` 立即由 CLI 推送至云端，或等下次启动桌面端自动推送。
   - CLI 与桌面端共用数据目录下的 `.cooldog-sync.lock` 同步锁：若桌面端正在同步，`sync` / `--sync` 会最多等待 30 秒，仍未轮到则报错「另一个进程正在同步」，稍后重试即可。

---

## 4. 命令速查（推荐 Agent 统一附带 `--json`）

| 命令 | 示例 | 说明 |
| :--- | :--- | :--- |
| `stats` | `cooldog stats --json` | 查看卡片总数、标签数、活跃天数、回收站数、向量覆盖率与待同步数 |
| `tags` | `cooldog tags --json` / `cooldog tags --flat` | 获取多级标签树（或扁平路径）与活跃卡片数 |
| `list` | `cooldog list --tag 工作/AI --from 2026-12-01 --limit 20 --json` | 按标签（可多次 `--tag` 取 AND）、日期（`Pacific/Auckland`）、星标、置顶、来源筛选 |
| `search` | `cooldog search "手冲咖啡萃取" --limit 10 --json` | 本地 FTS5 + 联网混合语义 RRF 重排；断网或未启用同步时自动降级为纯本地 FTS5（JSON 内含 `semantic_used` 与 `semantic_fallback_reason`）；加 `--no-semantic` 强制离线 |
| `show` | `cooldog show 01JF... --json` | 查看完整正文、附件、父卡摘要、全部批注、正向引用与反向链接 |
| `add` | `cooldog add "今天读完一章 #阅读" --json` | 创建新卡片（默认 `source=ai`，支持 `--stdin`、`--pin`、`--star`、`--sync`、`--source`） |
| `comment` | `cooldog comment 01JF... "AI 延伸参考..." --json` | 给目标活跃卡片追加一条批注卡（支持 `--stdin`、`--sync`），绝不修改原卡 |
| `sync` | `cooldog sync --json` / `cooldog sync --pull-only --json` | 执行一次完整增量同步或仅拉取 |

---

## 5. 给 Claude Code / Antigravity 的系统提示词片段

可将以下内容写入你的个人规则或项目提示词，让本地 AI Agent 随时检索或批注你的笔记库：

```markdown
你可以通过本地 `cooldog` CLI 读取或安全追加我的 CoolDogFlomo 笔记（始终加 `--json` 便于解析）：
- 检索相关笔记：`cooldog search "<关键词或语义描述>" --limit 10 --json`
- 浏览标签与筛选：`cooldog tags --flat --json`、`cooldog list --tag "<标签>" --limit 20 --json`
- 查看某条笔记及其关联：`cooldog show <MEMO_ID> --json`
- 记录总结/摘录：`cooldog add "<内容 #标签>" --json`（多行内容请用管道 + `--stdin`）
- 给某条笔记补充批注（不改原卡）：`cooldog comment <TARGET_ID> "<批注内容>" --json`
```
