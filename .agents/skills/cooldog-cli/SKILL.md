---
name: cooldog-cli
description: >-
  Read, search, browse tags, inspect linked memos, sync, and safely append new memos or
  annotations in the user's CoolDogFlomo personal note library using the local `cooldog` CLI.
  Use whenever the user asks to search, look up, summarize, list, check stats for, sync, save,
  record, or annotate their CoolDogFlomo / Flomo notes or personal memos.
---

# CoolDogFlomo CLI (`cooldog`)

Operate the user's local CoolDogFlomo note library directly via the `cooldog` CLI. It shares the desktop app's SQLite database (WAL-safe), supports local FTS5 + hybrid semantic search, and notifies any running desktop instance automatically after writes.

For complete flag tables, JSON schemas, environment overrides, and error troubleshooting, see [CLI & JSON Reference](./references/cli-reference.md).

## Safety Boundary & Conventions

- **Read + Append-Only**: `cooldog` intentionally exposes only read (`stats`, `tags`, `list`, `search`, `show`), append (`add`, `comment`), and `sync`. It never provides `edit`, `update`, `delete`, or `purge`.
- **Always pass `--json`**: Produces structured JSON on stdout (and `{"error": "..."}` on stderr with exit code `1`), making parsing reliable.
- **Never fabricate content or mutate originals**: To add context, commentary, or follow-ups to an existing note, use `cooldog comment <TARGET_ULID>` (creates an annotation card linked via `annotation_of` without altering the original memo).
- **Preserve tag taxonomy**: Before writing memos with tags, inspect existing tags via `cooldog tags --flat --json` so new notes fit the user's hierarchy.

## Execution & Sandbox Notes (Windows)

- `cooldog` reads `%APPDATA%\com.cooldog.flomo` by default (outside any project workspace), reads `MASTER_API_TOKEN` from Windows Credential Manager (`CoolDogFlomo` / `master_api_token`), signals a Windows Named Event to wake the desktop app, and contacts Cloud Run for `sync` and hybrid semantic `search`.
- In a sandboxed shell, running `cooldog` against the default library typically fails with:
  `{"error":"io error: Access is denied. (os error 5)"}`
  When this happens, re-run outside the sandbox (`BypassSandbox: true`) against the user's real library.
- Keep invocations direct and literal (e.g., `cooldog search "topic" --limit 10 --json`) without shell wrappers so command approvals stay reusable.
- If `cooldog` is not found on `PATH`, rebuild/install it from the CoolDogFlomo repository:
  `cargo install --path crates/cooldog-cli`

## Command Quick Reference

| Task | Command | Notes |
| :--- | :--- | :--- |
| Library overview | `cooldog stats --json` | Counts memos, tags, active days, trash, embedding coverage %, pending outbox |
| Tag tree / flat list | `cooldog tags --flat --json` | Omit `--flat` for nested `TagTreeNode[]`; `--flat` returns `[path, count, is_pinned]` |
| Structured filter | `cooldog list --tag "工作/AI" --from 2026-12-01 --limit 20 --json` | Repeatable `--tag` (AND); dates use `Pacific/Auckland`; supports `--date`, `--to`, `--starred`, `--pinned`, `--source`, `--offset` |
| Hybrid search | `cooldog search "关键词或语义描述" --limit 10 --json` | FTS5 + semantic RRF; auto-falls back to local FTS5 when offline (`--no-semantic` forces offline) |
| Full memo & graph | `cooldog show <ULID> --json` | Full content, tags, attachments, `annotation_parent`, `annotations`, `references`, `backlinks` |
| Append new memo | `cooldog add "内容 #标签" --json` | Default `--source ai`; supports `--stdin`, `--pin`, `--star`, `--sync`, `--source manual\|ai\|api\|excerpt` |
| Annotate a memo | `cooldog comment <TARGET_ULID> "批注内容" --json` | Links via `annotation_of`; rejects deleted/purged targets; supports `--stdin`, `--source`, `--sync` |
| Incremental sync | `cooldog sync --json` | Add `--pull-only` to pull without pushing; shares `.cooldog-sync.lock` (waits up to 30s) |

## Standard Workflows

### 1. Search & Research Notes

1. Run `cooldog search "<query>" --limit 10 --json`.
   - Check `semantic_used` in the JSON output. If `false` (see `semantic_fallback_reason`), search used local FTS5 only—try alternative keywords or synonyms if hits are sparse.
2. When browsing by topic or timeframe rather than keywords, run `cooldog tags --flat --json` first, then `cooldog list --tag "<exact-path>" --limit 20 --json`.
3. For relevant memo IDs, run `cooldog show <ULID> --json` to read the full body along with `annotations`, `references`, and `backlinks`.
4. When summarizing findings for the user, cite the memo IDs and local dates clearly.

### 2. Record a New Memo (`add`)

1. Run `cooldog tags --flat --json` if tagging the note so you reuse existing tag paths (tags are case-sensitive, e.g., `#AI` vs `#ai`).
2. Format content using CoolDogFlomo syntax:
   - Multi-level tags: `#parent/child` (do not put a space after `#`; tags inside inline code, fenced code blocks, or URLs are ignored).
   - Link to existing memos inline: `@memo:<26-CHAR-ULID>` (automatically indexed into `references` and target `backlinks`).
3. Create the memo:
   - Single-line: `cooldog add "总结内容 #工作/AI" --json`
   - Multi-line or complex punctuation (Windows PowerShell): avoid broken quoting by piping UTF-8 text into `--stdin`:
     ```powershell
     [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
     @'
     第一行总结
     关联 @memo:01JF8K9M2N3P4Q5R6S7T8V9W0X #工作/AI
     '@ | cooldog add --stdin --json
     ```
4. **Verify**: Confirm the JSON response contains `memo.id` and expected `memo.tags`.
   - Check `desktop_notified`: if `true`, the running desktop app refreshes and auto-syncs within ~2 seconds.
   - If `desktop_notified` is `false` and the user wants immediate cloud sync, pass `--sync` or run `cooldog sync --json`.

### 3. Annotate an Existing Memo (`comment`)

1. Confirm the target `<ULID>` exists and is active (`deleted_at` is `null`) via `cooldog show <ULID> --json` or a recent `search`/`list` result.
2. Append the annotation:
   `cooldog comment <TARGET_ULID> "补充说明..." --json` (or pipe multi-line text with `--stdin`).
3. **Verify**: Confirm `memo.id` is returned and `memo.annotation_of` matches `<TARGET_ULID>`.

### 4. Sync Status & Manual Sync

1. Check `pending_outbox` and `embedding_coverage_pct` with `cooldog stats --json`.
2. Run `cooldog sync --json` (or `cooldog sync --pull-only --json` to fetch remote changes without pushing).
3. **Verify**: Inspect `report.pushed_mutations`, `report.pulled_memos`, `report.conflict_copies_created`, and `report.incomplete` (if `incomplete: true`, run `cooldog sync --json` again to drain remaining pages).
