pub mod notify;

use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use clap::{Args, Parser, Subcommand};
use core_rs::time::{format_local_datetime, BUCKET_TIMEZONE};
use core_rs::{
    CoolDogStore, CreateMemoInput, HybridSearchMatchKind, ListMemosQuery, MemoDetail, MemoSource,
    OverviewStats, SyncClient, SyncClientConfig, SyncReport, TagTreeNode,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

const APP_IDENTIFIER: &str = "com.cooldog.flomo";
const PREFS_FILENAME: &str = "desktop_prefs.json";
#[cfg(any(target_os = "windows", target_os = "macos"))]
const CREDENTIAL_SERVICE: &str = "CoolDogFlomo";
#[cfg(any(target_os = "windows", target_os = "macos"))]
const MASTER_TOKEN_ACCOUNT: &str = "master_api_token";

#[derive(Debug, Parser)]
#[command(
    name = "cooldog",
    version,
    about = "CoolDogFlomo local CLI — read, hybrid search, and append memos/annotations safely"
)]
pub struct Cli {
    /// Override CoolDogFlomo data directory (defaults to COOLDOG_DATA_DIR or desktop AppData dir)
    #[arg(long, global = true, value_name = "PATH")]
    pub data_dir: Option<PathBuf>,

    /// Output machine-readable JSON (recommended for AI agents)
    #[arg(long, global = true)]
    pub json: bool,

    /// Optional sync server URL override (otherwise read from COOLDOG_SERVER_URL or desktop_prefs.json)
    #[arg(long, global = true)]
    pub server_url: Option<String>,

    /// Optional master API token override (otherwise read from COOLDOG_MASTER_TOKEN or OS credential manager)
    #[arg(long, global = true)]
    pub token: Option<String>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// List hierarchical tag tree with active memo counts
    Tags(TagsArgs),
    /// List memos with structured filters
    List(ListArgs),
    /// Hybrid FTS5 + semantic search (gracefully falls back to local FTS5 when offline)
    Search(SearchArgs),
    /// Show full memo detail including annotations, references, and backlinks
    Show(ShowArgs),
    /// Append a new memo card (defaults to source=ai)
    Add(AddArgs),
    /// Append an annotation card linked to an existing active memo (never modifies original card)
    Comment(CommentArgs),
    /// Run incremental sync with Cloud Run using desktop preferences and OS keyring
    Sync(SyncArgs),
    /// Show library overview statistics and local embedding coverage
    Stats,
}

#[derive(Debug, Args)]
pub struct TagsArgs {
    /// Print flat tag paths instead of indented tree
    #[arg(long)]
    pub flat: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Filter by tag (repeatable; multiple tags use AND semantics)
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
    /// Filter by local calendar date YYYY-MM-DD (Pacific/Auckland)
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub date: Option<String>,
    /// Start local date YYYY-MM-DD (inclusive)
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub from: Option<String>,
    /// End local date YYYY-MM-DD (inclusive)
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub to: Option<String>,
    /// Only starred memos
    #[arg(long)]
    pub starred: bool,
    /// Only pinned memos
    #[arg(long)]
    pub pinned: bool,
    /// Filter by source: manual | ai | api | excerpt
    #[arg(long, value_name = "SOURCE")]
    pub source: Option<String>,
    /// Maximum number of memos to return
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
    /// Pagination offset
    #[arg(long, default_value_t = 0)]
    pub offset: u32,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Search query text
    pub query: String,
    /// Filter by tag (repeatable; AND semantics)
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
    /// Start local date YYYY-MM-DD (inclusive)
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub from: Option<String>,
    /// End local date YYYY-MM-DD (inclusive)
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub to: Option<String>,
    /// Only starred memos
    #[arg(long)]
    pub starred: bool,
    /// Only memos with image attachments
    #[arg(long)]
    pub images: bool,
    /// Disable semantic query embedding and force pure local FTS5
    #[arg(long)]
    pub no_semantic: bool,
    /// Maximum number of hits to return
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// Target memo ID (26-char ULID)
    pub id: String,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Memo content (omit or pass --stdin to read from standard input)
    pub content: Option<String>,
    /// Explicitly read content from stdin
    #[arg(long)]
    pub stdin: bool,
    /// Memo source label: ai | manual | api | excerpt
    #[arg(long, default_value = "ai")]
    pub source: String,
    /// Pin the new memo
    #[arg(long)]
    pub pin: bool,
    /// Star the new memo
    #[arg(long)]
    pub star: bool,
    /// Push to Cloud Run immediately after writing locally
    #[arg(long)]
    pub sync: bool,
}

#[derive(Debug, Args)]
pub struct CommentArgs {
    /// Target memo ID to annotate
    pub target_id: String,
    /// Annotation content (omit or pass --stdin to read from standard input)
    pub content: Option<String>,
    /// Explicitly read content from stdin
    #[arg(long)]
    pub stdin: bool,
    /// Memo source label: ai | manual | api | excerpt
    #[arg(long, default_value = "ai")]
    pub source: String,
    /// Push to Cloud Run immediately after writing locally
    #[arg(long)]
    pub sync: bool,
}

#[derive(Debug, Args)]
pub struct SyncArgs {
    /// Pull remote updates only without pushing local outbox
    #[arg(long)]
    pub pull_only: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct DesktopPrefsFile {
    #[serde(default)]
    sync_enabled: bool,
    #[serde(default)]
    server_url: String,
    #[serde(default)]
    device_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsOutput {
    #[serde(flatten)]
    pub overview: OverviewStats,
    pub embedded_active_memos: u32,
    pub embedding_coverage_pct: f32,
    pub pending_outbox: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WriteResultOutput {
    pub memo: MemoDetail,
    pub desktop_notified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_report: Option<SyncReport>,
}

/// Resolve CoolDogFlomo data directory following priority:
/// 1. `--data-dir <PATH>`
/// 2. `COOLDOG_DATA_DIR` env var
/// 3. OS standard Tauri app data directory (`%APPDATA%\com.cooldog.flomo` on Windows)
pub fn resolve_data_dir(cli_override: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = cli_override {
        return Ok(p.to_path_buf());
    }
    if let Ok(env_dir) = std::env::var("COOLDOG_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    default_desktop_data_dir()
}

fn default_desktop_data_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return Ok(PathBuf::from(appdata).join(APP_IDENTIFIER));
        }
        Err("cannot determine %APPDATA%; pass --data-dir or set COOLDOG_DATA_DIR".into())
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(APP_IDENTIFIER));
        }
        Err("cannot determine $HOME; pass --data-dir or set COOLDOG_DATA_DIR".into())
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(APP_IDENTIFIER));
        }
        Err("cannot determine XDG_DATA_HOME/HOME; pass --data-dir or set COOLDOG_DATA_DIR".into())
    }
}

fn load_desktop_prefs(data_dir: &Path) -> DesktopPrefsFile {
    let path = data_dir.join(PREFS_FILENAME);
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => DesktopPrefsFile::default(),
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn load_keyring_master_token() -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(CREDENTIAL_SERVICE, MASTER_TOKEN_ACCOUNT)
        .map_err(|e| format!("failed to initialize OS keyring: {e}"))?;
    match entry.get_password() {
        Ok(pw) => {
            let trimmed = pw.trim().to_string();
            Ok((!trimmed.is_empty()).then_some(trimmed))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("failed to read MASTER_API_TOKEN from OS keyring: {e}")),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn load_keyring_master_token() -> Result<Option<String>, String> {
    Ok(None)
}

fn build_sync_client(
    data_dir: &Path,
    cli_url: Option<&str>,
    cli_token: Option<&str>,
    require_enabled: bool,
) -> Result<SyncClient, String> {
    let prefs = load_desktop_prefs(data_dir);
    let env_url = std::env::var("COOLDOG_SERVER_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_token = std::env::var("COOLDOG_MASTER_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let effective_url_override = cli_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or(env_url);
    let effective_token_override = cli_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or(env_token);
    let has_explicit_override =
        effective_url_override.is_some() || effective_token_override.is_some();

    if require_enabled && !has_explicit_override && !prefs.sync_enabled {
        return Err("同步未启用（可在桌面端设置中启用，或通过 --server-url / --token 指定）".into());
    }

    let server_url = effective_url_override.unwrap_or_else(|| prefs.server_url.trim().to_string());
    if server_url.is_empty() {
        return Err("未配置同步服务器地址（desktop_prefs.json 中 server_url 为空）".into());
    }

    let token = match effective_token_override {
        Some(t) => t,
        None => load_keyring_master_token()?
            .ok_or_else(|| "未在系统凭据管理器中找到 MASTER_API_TOKEN".to_string())?,
    };

    let device_name = if prefs.device_name.trim().is_empty() {
        "CoolDog-CLI".to_string()
    } else {
        format!("{}-CLI", prefs.device_name.trim())
    };

    SyncClient::new(SyncClientConfig {
        server_url,
        master_token: token,
        device_name,
    })
    .map_err(|e| e.to_string())
}

fn parse_source(s: &str) -> Result<MemoSource, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "manual" => Ok(MemoSource::Manual),
        "ai" => Ok(MemoSource::Ai),
        "api" => Ok(MemoSource::Api),
        "excerpt" => Ok(MemoSource::Excerpt),
        other => Err(format!(
            "invalid source '{other}'; expected one of: manual, ai, api, excerpt"
        )),
    }
}

fn resolve_content(arg: Option<String>, use_stdin: bool) -> Result<String, String> {
    if use_stdin || (arg.is_none() && !io::stdin().is_terminal()) {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed reading stdin: {e}"))?;
        let trimmed = buf.trim_end_matches(&['\r', '\n'][..]).to_string();
        if trimmed.trim().is_empty() {
            return Err("memo content from stdin cannot be empty".into());
        }
        return Ok(trimmed);
    }
    match arg {
        Some(c) if !c.trim().is_empty() => Ok(c),
        _ => Err("memo content is required (pass as argument or use --stdin)".into()),
    }
}

pub async fn run_cli(cli: Cli) -> Result<String, String> {
    let data_dir = resolve_data_dir(cli.data_dir.as_deref())?;
    let store = CoolDogStore::open(&data_dir).map_err(|e| e.to_string())?;

    match cli.command {
        Commands::Tags(args) => {
            let tree = store.get_tag_tree().map_err(|e| e.to_string())?;
            if cli.json {
                if args.flat {
                    let mut flat = Vec::new();
                    flatten_tags(&tree, &mut flat);
                    serde_json::to_string_pretty(&flat).map_err(|e| e.to_string())
                } else {
                    serde_json::to_string_pretty(&tree).map_err(|e| e.to_string())
                }
            } else if tree.is_empty() {
                Ok("(no tags)".to_string())
            } else if args.flat {
                let mut flat = Vec::new();
                flatten_tags(&tree, &mut flat);
                let lines: Vec<String> = flat
                    .into_iter()
                    .map(|(path, count, pinned)| {
                        let pin = if pinned { " [pinned]" } else { "" };
                        format!("#{path} ({count}){pin}")
                    })
                    .collect();
                Ok(lines.join("\n"))
            } else {
                let mut lines = Vec::new();
                render_tag_tree(&tree, 0, &mut lines);
                Ok(lines.join("\n"))
            }
        }

        Commands::List(args) => {
            let source = match args.source.as_deref() {
                Some(s) => Some(parse_source(s)?),
                None => None,
            };
            let query = ListMemosQuery {
                tags: args.tags,
                date: args.date,
                date_from: args.from,
                date_to: args.to,
                is_starred: args.starred.then_some(true),
                is_pinned: args.pinned.then_some(true),
                source,
                limit: Some(args.limit.clamp(1, 500)),
                offset: Some(args.offset),
                ..Default::default()
            };
            let memos = store.list_memos(&query).map_err(|e| e.to_string())?;
            if cli.json {
                serde_json::to_string_pretty(&memos).map_err(|e| e.to_string())
            } else {
                Ok(format_memo_list(&memos))
            }
        }

        Commands::Search(args) => {
            let query = ListMemosQuery {
                search: Some(args.query.clone()),
                tags: args.tags,
                date_from: args.from,
                date_to: args.to,
                is_starred: args.starred.then_some(true),
                has_attachments: args.images.then_some(true),
                limit: Some(args.limit.clamp(1, 200)),
                ..Default::default()
            };

            let mut fallback_reason: Option<String> = None;
            let query_vec: Option<Vec<u8>> = if args.no_semantic {
                fallback_reason = Some("已指定 --no-semantic，仅使用本地 FTS5".to_string());
                None
            } else if store.count_embedded_active_memos().unwrap_or(0) == 0 {
                fallback_reason = Some("本地暂无卡片向量，等待同步回填".to_string());
                None
            } else {
                match build_sync_client(
                    &data_dir,
                    cli.server_url.as_deref(),
                    cli.token.as_deref(),
                    true,
                ) {
                    Ok(client) => match client.embed_query(&args.query).await {
                        Ok(v) => Some(v),
                        Err(e) => {
                            fallback_reason = Some(format!("语义向量请求失败，已降级为本地 FTS5: {e}"));
                            None
                        }
                    },
                    Err(reason) => {
                        fallback_reason = Some(format!("{reason}，已降级为本地 FTS5"));
                        None
                    }
                }
            };

            let mut resp = store
                .hybrid_search(&query, query_vec.as_deref())
                .map_err(|e| e.to_string())?;
            if !resp.semantic_used && resp.semantic_fallback_reason.is_none() {
                resp.semantic_fallback_reason = fallback_reason;
            }

            if cli.json {
                serde_json::to_string_pretty(&resp).map_err(|e| e.to_string())
            } else {
                let mut out = Vec::new();
                if resp.semantic_used {
                    out.push(format!(
                        "[Hybrid Search: FTS5 + Semantic | {} embedded cards | {} hits]",
                        resp.embedded_memo_count,
                        resp.hits.len()
                    ));
                } else {
                    let reason = resp
                        .semantic_fallback_reason
                        .as_deref()
                        .unwrap_or("local FTS5 only");
                    out.push(format!(
                        "[Local FTS5 Search ({reason}) | {} hits]",
                        resp.hits.len()
                    ));
                }
                for hit in &resp.hits {
                    let badge = match hit.match_kind {
                        HybridSearchMatchKind::Both => "HYBRID",
                        HybridSearchMatchKind::Semantic => "SEMANTIC",
                        HybridSearchMatchKind::Keyword => "KEYWORD",
                    };
                    let score_str = hit
                        .semantic_score
                        .map(|s| format!(" sim={:.0}%", (s * 100.0).clamp(0.0, 100.0)))
                        .unwrap_or_default();
                    let local_ts =
                        format_local_datetime(&hit.memo.memo.created_at, BUCKET_TIMEZONE)
                            .unwrap_or_else(|_| hit.memo.memo.created_at.clone());
                    out.push(format!(
                        "\n{}  {}  [{}{}]\n{}",
                        hit.memo.memo.id, local_ts, badge, score_str, hit.memo.memo.content
                    ));
                }
                Ok(out.join("\n"))
            }
        }

        Commands::Show(args) => {
            let detail = store.get_memo(&args.id).map_err(|e| e.to_string())?;
            if cli.json {
                serde_json::to_string_pretty(&detail).map_err(|e| e.to_string())
            } else {
                Ok(format_memo_detail(&detail))
            }
        }

        Commands::Add(args) => {
            let content = resolve_content(args.content, args.stdin)?;
            let source = parse_source(&args.source)?;
            let created = store
                .create_memo(CreateMemoInput {
                    content,
                    annotation_of: None,
                    attachment_ids: Vec::new(),
                    is_pinned: args.pin,
                    is_starred: args.star,
                    source,
                    created_at: None,
                })
                .map_err(|e| e.to_string())?;

            let sync_report = if args.sync {
                let client = build_sync_client(
                    &data_dir,
                    cli.server_url.as_deref(),
                    cli.token.as_deref(),
                    false,
                )?;
                let store_mutex = Mutex::new(store);
                Some(client.sync_once(&store_mutex).await.map_err(|e| e.to_string())?)
            } else {
                None
            };

            let desktop_notified = notify::notify_desktop_external_write(&data_dir);
            let output = WriteResultOutput {
                memo: created,
                desktop_notified,
                sync_report,
            };
            if cli.json {
                serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
            } else {
                let mut msg = format!(
                    "Created memo {} (source={}, desktop_notified={})",
                    output.memo.memo.id,
                    output.memo.memo.source.as_str(),
                    output.desktop_notified
                );
                if let Some(ref rep) = output.sync_report {
                    msg.push_str(&format!(
                        " | synced: pushed={}, pulled={}",
                        rep.pushed_mutations, rep.pulled_memos
                    ));
                }
                Ok(msg)
            }
        }

        Commands::Comment(args) => {
            let target = store
                .get_memo(&args.target_id)
                .map_err(|e| format!("target memo {} not found: {e}", args.target_id))?;
            if target.memo.deleted_at.is_some() || target.memo.purged_at.is_some() {
                return Err(format!(
                    "cannot comment on deleted or purged memo {}",
                    args.target_id
                ));
            }
            let content = resolve_content(args.content, args.stdin)?;
            let source = parse_source(&args.source)?;
            let created = store
                .create_memo(CreateMemoInput {
                    content,
                    annotation_of: Some(args.target_id),
                    attachment_ids: Vec::new(),
                    is_pinned: false,
                    is_starred: false,
                    source,
                    created_at: None,
                })
                .map_err(|e| e.to_string())?;

            let sync_report = if args.sync {
                let client = build_sync_client(
                    &data_dir,
                    cli.server_url.as_deref(),
                    cli.token.as_deref(),
                    false,
                )?;
                let store_mutex = Mutex::new(store);
                Some(client.sync_once(&store_mutex).await.map_err(|e| e.to_string())?)
            } else {
                None
            };

            let desktop_notified = notify::notify_desktop_external_write(&data_dir);
            let output = WriteResultOutput {
                memo: created,
                desktop_notified,
                sync_report,
            };
            if cli.json {
                serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
            } else {
                Ok(format!(
                    "Added annotation {} on {} (desktop_notified={})",
                    output.memo.memo.id,
                    output.memo.memo.annotation_of.as_deref().unwrap_or(""),
                    output.desktop_notified
                ))
            }
        }

        Commands::Sync(args) => {
            let client = build_sync_client(
                &data_dir,
                cli.server_url.as_deref(),
                cli.token.as_deref(),
                false,
            )?;
            let store_mutex = Mutex::new(store);
            let report = if args.pull_only {
                client.pull_only(&store_mutex).await
            } else {
                client.sync_once(&store_mutex).await
            }
            .map_err(|e| e.to_string())?;

            let desktop_notified = if report.has_remote_changes() || report.pushed_mutations > 0 {
                notify::notify_desktop_external_write(&data_dir)
            } else {
                false
            };

            if cli.json {
                serde_json::to_string_pretty(&json!({
                    "report": report,
                    "desktop_notified": desktop_notified,
                }))
                .map_err(|e| e.to_string())
            } else {
                Ok(format!(
                    "Sync complete: pushed={}, uploaded_attachments={}, pulled_memos={}, pulled_tags={}, conflicts={}, desktop_notified={}",
                    report.pushed_mutations,
                    report.uploaded_attachments,
                    report.pulled_memos,
                    report.pulled_tags,
                    report.conflict_copies_created,
                    desktop_notified
                ))
            }
        }

        Commands::Stats => {
            let overview = store.get_overview_stats().map_err(|e| e.to_string())?;
            let embedded = store
                .count_embedded_active_memos()
                .map_err(|e| e.to_string())?;
            let pending_outbox = store.count_pending_outbox().map_err(|e| e.to_string())?;
            let coverage_pct = if overview.total_memos == 0 {
                0.0
            } else {
                (embedded as f32 / overview.total_memos as f32) * 100.0
            };
            let stats = StatsOutput {
                overview,
                embedded_active_memos: embedded,
                embedding_coverage_pct: (coverage_pct * 10.0).round() / 10.0,
                pending_outbox,
            };
            if cli.json {
                serde_json::to_string_pretty(&stats).map_err(|e| e.to_string())
            } else {
                Ok(format!(
                    "Memos: {} | Tags: {} | Active Days: {} | Trash: {}\nEmbeddings: {}/{} ({:.1}%) | Pending Outbox: {}",
                    stats.overview.total_memos,
                    stats.overview.total_tags,
                    stats.overview.total_days,
                    stats.overview.trash_count,
                    stats.embedded_active_memos,
                    stats.overview.total_memos,
                    stats.embedding_coverage_pct,
                    stats.pending_outbox
                ))
            }
        }
    }
}

fn flatten_tags(nodes: &[TagTreeNode], out: &mut Vec<(String, u32, bool)>) {
    for n in nodes {
        out.push((n.full_path.clone(), n.count, n.is_pinned));
        flatten_tags(&n.children, out);
    }
}

fn render_tag_tree(nodes: &[TagTreeNode], depth: usize, out: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for n in nodes {
        let pin = if n.is_pinned { " *" } else { "" };
        out.push(format!("{indent}#{} ({}){pin}", n.name, n.count));
        render_tag_tree(&n.children, depth + 1, out);
    }
}

fn format_memo_list(memos: &[MemoDetail]) -> String {
    if memos.is_empty() {
        return "(no memos)".to_string();
    }
    let mut blocks = Vec::with_capacity(memos.len());
    for d in memos {
        let local_ts = format_local_datetime(&d.memo.created_at, BUCKET_TIMEZONE)
            .unwrap_or_else(|_| d.memo.created_at.clone());
        let mut flags = Vec::new();
        if d.memo.is_pinned {
            flags.push("PIN");
        }
        if d.memo.is_starred {
            flags.push("STAR");
        }
        if !d.attachments.is_empty() {
            flags.push("IMG");
        }
        let flag_str = if flags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", flags.join(","))
        };
        blocks.push(format!(
            "{}  {}  ({}){}\n{}",
            d.memo.id,
            local_ts,
            d.memo.source.as_str(),
            flag_str,
            d.memo.content
        ));
    }
    blocks.join("\n---\n")
}

fn format_memo_detail(d: &MemoDetail) -> String {
    let local_ts = format_local_datetime(&d.memo.created_at, BUCKET_TIMEZONE)
        .unwrap_or_else(|_| d.memo.created_at.clone());
    let mut lines = vec![
        format!("ID: {}", d.memo.id),
        format!("Created: {local_ts} (Pacific/Auckland)"),
        format!("Source: {}", d.memo.source.as_str()),
        format!(
            "Flags: pinned={}, starred={}, deleted={}",
            d.memo.is_pinned,
            d.memo.is_starred,
            d.memo.deleted_at.is_some()
        ),
    ];
    if !d.memo.tags.is_empty() {
        lines.push(format!("Tags: {}", d.memo.tags.join(", ")));
    }
    if let Some(ref parent) = d.annotation_parent {
        lines.push(format!(
            "Annotation of: {} ({})",
            parent.id, parent.content_preview
        ));
    }
    lines.push(String::new());
    lines.push(d.memo.content.clone());

    if !d.annotations.is_empty() {
        lines.push(format!("\nAnnotations ({}):", d.annotations.len()));
        for a in &d.annotations {
            lines.push(format!("  - {} | {}", a.id, a.content_preview));
        }
    }
    if !d.references.is_empty() {
        lines.push(format!("\nReferences ({}):", d.references.len()));
        for r in &d.references {
            lines.push(format!("  -> {} | {}", r.id, r.content_preview));
        }
    }
    if !d.backlinks.is_empty() {
        lines.push(format!("\nBacklinks ({}):", d.backlinks.len()));
        for b in &d.backlinks {
            lines.push(format!("  <- {} | {}", b.id, b.content_preview));
        }
    }
    lines.join("\n")
}
