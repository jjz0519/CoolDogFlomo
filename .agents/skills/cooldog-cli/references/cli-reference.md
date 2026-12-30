# CoolDogFlomo CLI (`cooldog`) — Detailed Reference

## Global Options & Configuration Precedence

All global flags can appear before or after the subcommand:

| Flag | Env Var | Fallback / Default |
| :--- | :--- | :--- |
| `--data-dir <PATH>` | `COOLDOG_DATA_DIR` | Windows: `%APPDATA%\com.cooldog.flomo`<br>macOS: `~/Library/Application Support/com.cooldog.flomo`<br>Linux: `$XDG_DATA_HOME/com.cooldog.flomo` or `~/.local/share/com.cooldog.flomo` |
| `--json` | — | Human-readable text if omitted |
| `--server-url <URL>` | `COOLDOG_SERVER_URL` | `server_url` in `<data-dir>/desktop_prefs.json` |
| `--token <TOKEN>` | `COOLDOG_MASTER_TOKEN` | OS keyring (`CoolDogFlomo` / `master_api_token`) on Windows/macOS |

Notes:
- Non-loopback `--server-url` must use `https://` (`http://` is only permitted for `localhost`, `127.0.0.1`, `[::1]`).
- For `search`, semantic embedding queries are skipped (falling back to local FTS5) unless `sync_enabled: true` in `desktop_prefs.json` or explicit `--server-url`/`--token` overrides are provided.
- For `sync` and `--sync`, explicit sync runs even if `desktop_prefs.json` has `sync_enabled: false`, provided `server_url` and `token` can be resolved.

## Subcommand Flags

### `cooldog stats`
No subcommand flags.

### `cooldog tags`
- `--flat`: Return flat `[full_path, count, is_pinned]` tuples instead of nested tree nodes.

### `cooldog list`
- `--tag <TAG>` (repeatable): Multi-tag AND filter (matches memos containing all specified tags; ancestor tags are auto-expanded on write).
- `--date <YYYY-MM-DD>`: Exact local calendar date in `Pacific/Auckland`.
- `--from <YYYY-MM-DD>`: Inclusive start local date (`Pacific/Auckland`).
- `--to <YYYY-MM-DD>`: Inclusive end local date (`Pacific/Auckland`).
- `--starred`: Only starred memos.
- `--pinned`: Only pinned memos.
- `--source <manual|ai|api|excerpt>`: Filter by memo origin.
- `--limit <N>`: Default `20`, clamped to `1..=500`.
- `--offset <N>`: Default `0`.

### `cooldog search <QUERY>`
- `--tag <TAG>` (repeatable): Multi-tag AND filter.
- `--from <YYYY-MM-DD>`, `--to <YYYY-MM-DD>`: Inclusive local date range (`Pacific/Auckland`).
- `--starred`: Only starred memos.
- `--images`: Only memos with image attachments.
- `--no-semantic`: Disable Cloud Run query embedding and force pure local FTS5.
- `--limit <N>`: Default `20`, clamped to `1..=200`.

### `cooldog show <ID>`
- `<ID>`: 26-character ULID of the memo.

### `cooldog add [CONTENT]`
- `--stdin`: Read UTF-8 content from standard input (also triggered automatically when `CONTENT` is omitted and stdin is piped).
- `--source <ai|manual|api|excerpt>`: Default `ai`.
- `--pin`: Pin the new memo.
- `--star`: Star the new memo.
- `--sync`: Immediately run incremental sync after writing locally.

### `cooldog comment <TARGET_ID> [CONTENT]`
- `<TARGET_ID>`: 26-character ULID of an active (non-deleted, non-purged) memo.
- `--stdin`: Read UTF-8 content from standard input.
- `--source <ai|manual|api|excerpt>`: Default `ai`.
- `--sync`: Immediately run incremental sync after writing locally.

### `cooldog sync`
- `--pull-only`: Pull remote updates without pushing the local outbox.

## JSON Output Schemas

### Error Format (stderr, exit code 1 when `--json` is passed)
```json
{ "error": "human-readable error message" }
```

### `stats --json`
```json
{
  "total_memos": 120,
  "total_tags": 24,
  "total_days": 45,
  "trash_count": 2,
  "embedded_active_memos": 118,
  "embedding_coverage_pct": 98.3,
  "pending_outbox": 0
}
```

### `tags --json` vs `tags --flat --json`
Nested (`tags --json`):
```json
[
  {
    "name": "工作",
    "full_path": "工作",
    "count": 15,
    "is_pinned": false,
    "children": [
      { "name": "AI", "full_path": "工作/AI", "count": 7, "is_pinned": false, "children": [] }
    ]
  }
]
```
Flat (`tags --flat --json`):
```json
[
  ["工作", 15, false],
  ["工作/AI", 7, false]
]
```

### `list --json` / `show --json` (`MemoDetail`)
`list --json` returns `MemoDetail[]`; `show --json` returns a single `MemoDetail`:
```json
{
  "id": "01JF8K9M2N3P4Q5R6S7T8V9W0X",
  "content": "正文 #工作/AI @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV",
  "content_hash": "...",
  "tags": ["工作", "工作/AI"],
  "referenced_ids": ["01ARZ3NDEKTSV4RRFFQ69G5FAV"],
  "annotation_of": null,
  "attachment_ids": [],
  "is_pinned": false,
  "is_starred": false,
  "review_excluded": false,
  "flag_updated_at": {},
  "last_reviewed_at": null,
  "prev_reviewed_at": null,
  "created_at": "2026-12-15T03:12:00Z",
  "updated_at": "2026-12-15T03:12:00Z",
  "server_updated_at": "2026-12-15T03:12:02Z",
  "deleted_at": null,
  "purged_at": null,
  "source": "ai",
  "attachments": [],
  "annotation_parent": null,
  "annotations": [
    {
      "id": "01JF...",
      "content_preview": "批注摘要…",
      "created_at": "2026-12-15T03:15:00Z",
      "is_deleted": false,
      "is_purged": false
    }
  ],
  "references": [],
  "backlinks": []
}
```

### `search --json` (`HybridSearchResponse`)
```json
{
  "hits": [
    {
      "memo": { "...MemoDetail..." },
      "match_kind": "both",
      "semantic_score": 0.84,
      "rrf_score": 0.032
    }
  ],
  "semantic_used": true,
  "semantic_fallback_reason": null,
  "embedded_memo_count": 118
}
```
`match_kind` values: `"keyword"`, `"semantic"`, `"both"`.

### `add --json` / `comment --json` (`WriteResultOutput`)
```json
{
  "memo": { "...MemoDetail..." },
  "desktop_notified": true,
  "sync_report": {
    "pushed_mutations": 1,
    "uploaded_attachments": 0,
    "failed_uploads": 0,
    "upload_error": null,
    "pulled_memos": 0,
    "pulled_attachments": 0,
    "pulled_tags": 0,
    "pulled_settings": 0,
    "conflict_copies_created": 0,
    "server_records_applied": 0,
    "incomplete": false
  }
}
```
`sync_report` is omitted unless `--sync` was passed.

### `sync --json`
```json
{
  "report": { "...SyncReport..." },
  "desktop_notified": false
}
```

## Tag & Reference Syntax Rules

- **Tags**: `#tag` or `#parent/child/leaf`
  - Case-sensitive (`#AI` and `#ai` are distinct).
  - Trailing/duplicate slashes normalize (`#a//b/` → `a/b`), and ancestors expand automatically (`#工作/项目A/里程碑1` indexes `工作`, `工作/项目A`, `工作/项目A/里程碑1`).
  - Allowed characters include Unicode letters/CJK, digits, `_`, `-`, `/`. Terminates on whitespace or ASCII/CJK punctuation.
  - Ignored after ASCII word chars (`C#`, `issue#123`), when followed by space (`# Heading`), inside inline code (`` `#tag` ``), inside fenced code blocks, or inside URLs/Markdown links.
- **Memo references**: `@memo:<26-CHAR-ULID>`
  - Normalized to uppercase ULID.
  - Ignored inside inline code, fenced code blocks, and URLs.

## Common Errors & Fixes

| Error | Cause & Resolution |
| :--- | :--- |
| `io error: Access is denied. (os error 5)` | Running inside a sandbox without access to `%APPDATA%\com.cooldog.flomo`. Re-run outside the sandbox (`BypassSandbox: true`). |
| `另一个进程正在同步` | Desktop app held `.cooldog-sync.lock` longer than 30s. Wait a moment and retry `cooldog sync --json`. |
| `cannot comment on deleted or purged memo` | Target memo is in trash or purged. Only active memos accept `comment`. |
| `未在系统凭据管理器中找到 MASTER_API_TOKEN` | Sync token not configured in Desktop Settings (Windows Credential Manager) and not passed via `COOLDOG_MASTER_TOKEN` / `--token`. |
| `semantic_used: false` in search | Either `--no-semantic` was passed, no local embeddings exist yet, sync is disabled in `desktop_prefs.json`, or Cloud Run was unreachable. Local FTS5 hits are still returned. |
