use std::collections::HashMap;

use chrono_tz::Tz;

use crate::models::make_preview;
use crate::parser::parse_content;
use crate::sync::{RemoteAttachment, RemoteMemo};
use crate::time::format_local_datetime;

/// Render a single monthly read-only Markdown mirror (`CoolDogFlomo/Memos/YYYY/YYYY-MM.md`).
///
/// Follows DESIGN.md sections 2.3 and 3.3.3:
/// - Header: `# YYYY-MM`
/// - Memos sorted descending by `created_at` (then `id` descending)
/// - Section header: `## YYYY-MM-DD HH:MM:SS <!-- id:<ULID> -->` (timestamp in the bucket timezone `tz`)
/// - Raw Markdown content preserved verbatim; optional HTML comment summaries appended for `@memo:<ULID>` refs
/// - Attachment links use `../../{attachment.drive_rel_path}` from attachment metadata (never hardcoded from memo date)
/// - Memos separated by `---`
pub fn render_monthly_markdown(
    year_month: &str,
    memos: &[RemoteMemo],
    attachments: &HashMap<String, RemoteAttachment>,
    ref_previews: &HashMap<String, String>,
    tz: Tz,
) -> String {
    let mut sorted: Vec<&RemoteMemo> = memos
        .iter()
        .filter(|m| m.deleted_at.is_none() && m.purged_at.is_none())
        .collect();
    sorted.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });

    let mut out = String::new();
    out.push_str(&format!("# {year_month}\n"));

    if sorted.is_empty() {
        return out;
    }

    for (idx, memo) in sorted.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n---\n");
        }
        out.push('\n');

        let local_ts = format_local_datetime(&memo.created_at, tz)
            .unwrap_or_else(|_| memo.created_at.clone());
        out.push_str(&format!("## {local_ts} <!-- id:{} -->\n", memo.id));

        if let Some(ref parent_id) = memo.annotation_of {
            if let Some(preview) = ref_previews.get(parent_id) {
                let clean = sanitize_html_comment(preview);
                out.push_str(&format!(
                    "<!-- annotation_of:{parent_id} ({clean}) -->\n"
                ));
            } else {
                out.push_str(&format!("<!-- annotation_of:{parent_id} -->\n"));
            }
        }

        let trimmed = memo.content.trim_end_matches('\n');
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push('\n');
        }

        // Append non-intrusive summary comments for @memo:<ULID> references if previews are known
        let parsed = parse_content(&memo.content);
        let mut ref_notes = Vec::new();
        for ref_id in &parsed.referenced_ids {
            if let Some(preview) = ref_previews.get(ref_id) {
                let clean = sanitize_html_comment(&make_preview(preview, 60));
                if !clean.is_empty() {
                    ref_notes.push(format!("<!-- ref:{ref_id} {clean} -->"));
                }
            }
        }
        if !ref_notes.is_empty() {
            for note in ref_notes {
                out.push_str(&note);
                out.push('\n');
            }
        }

        // Attachment links using `../../{attachment.drive_rel_path}`
        let mut att_lines = Vec::new();
        for att_id in &memo.attachment_ids {
            if let Some(att) = attachments.get(att_id) {
                if att.deleted_at.is_none() && !att.drive_rel_path.is_empty() {
                    let rel = att.drive_rel_path.trim_start_matches('/');
                    att_lines.push(format!("![img](../../{rel})"));
                }
            }
        }
        if !att_lines.is_empty() {
            if !trimmed.is_empty() {
                out.push('\n');
            }
            for line in att_lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }

    out
}

fn sanitize_html_comment(s: &str) -> String {
    s.replace("--", "—").replace('\n', " ").replace('\r', "")
}
