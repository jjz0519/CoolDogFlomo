use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTagSpan {
    /// Byte offset of `#` in the input string.
    pub start: usize,
    /// Byte offset immediately after the last character of the tag in the input string.
    pub end: usize,
    /// Raw text after `#` before normalization (e.g. `a//b/`).
    pub raw: String,
    /// Normalized tag path (e.g. `a/b`).
    pub normalized: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRefSpan {
    /// Byte offset of `@` in the input string.
    pub start: usize,
    /// Byte offset immediately after the 26-char ULID.
    pub end: usize,
    /// Canonical uppercase 26-char ULID.
    pub target_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParseResult {
    /// Expanded tags including all ancestor paths, deduplicated in order of first appearance.
    pub tags: Vec<String>,
    /// Explicit leaf tags (normalized), deduplicated in order of first appearance.
    pub explicit_tags: Vec<String>,
    /// Exact spans of every tag occurrence in the content.
    pub tag_spans: Vec<ParsedTagSpan>,
    /// Referenced memo ULIDs (uppercase), deduplicated in order of first appearance.
    pub referenced_ids: Vec<String>,
    /// Exact spans of every `@memo:<ULID>` occurrence in the content.
    pub ref_spans: Vec<ParsedRefSpan>,
}

/// Normalize a raw tag body (without leading `#`).
/// - Preserves case (`AI`, `iOS`)
/// - Splits on `/`, drops empty segments (removing trailing `/` and collapsing `//`)
/// - Returns `None` if empty, contains invalid characters outside `is_tag_char`, or has no alphanumeric character.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('#');
    let segments: Vec<&str> = trimmed
        .split('/')
        .filter(|seg| !seg.is_empty())
        .collect();
    if segments.is_empty() {
        return None;
    }
    let normalized = segments.join("/");
    if !normalized.chars().all(is_tag_char) {
        return None;
    }
    if !normalized.chars().any(|c| c.is_alphanumeric()) {
        return None;
    }
    Some(normalized)
}

/// Expand a normalized tag path into all ancestor paths + itself.
/// E.g., `"a/b/c"` -> `["a", "a/b", "a/b/c"]`.
pub fn expand_tag_ancestors(normalized: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for (idx, part) in normalized.split('/').enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx > 0 {
            current.push('/');
        }
        current.push_str(part);
        out.push(current.clone());
    }
    out
}

/// Characters allowed inside a tag body (after `#`).
/// Matches Unicode letters & numbers (including CJK), plus `/`, `_`, `-`.
#[inline]
pub fn is_tag_char(ch: char) -> bool {
    ch == '/' || ch == '_' || ch == '-' || ch.is_alphanumeric()
}

/// Whether `prev` (the character immediately before `#`) allows starting a tag.
#[inline]
fn allows_tag_start(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '#'),
    }
}

/// Whether `ch` is a valid Crockford Base32 character for a 26-char ULID.
#[inline]
fn is_ulid_char(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9'
            | b'A'..=b'H'
            | b'J'..=b'K'
            | b'M'..=b'N'
            | b'P'..=b'T'
            | b'V'..=b'Z'
            | b'a'..=b'h'
            | b'j'..=b'k'
            | b'm'..=b'n'
            | b'p'..=b't'
            | b'v'..=b'z'
    )
}

/// Compute non-overlapping byte intervals `[start, end)` that must be excluded from tag/ref parsing:
/// fenced code blocks, inline code spans, Markdown link destinations, and bare URLs.
fn compute_excluded_ranges(content: &str) -> Vec<(usize, usize)> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;

    while i < len {
        // 1. Check fenced code block at start of line
        let at_line_start = i == 0 || bytes[i - 1] == b'\n';
        if at_line_start {
            let mut j = i;
            let mut spaces = 0;
            while j < len && bytes[j] == b' ' && spaces < 3 {
                j += 1;
                spaces += 1;
            }
            if j < len && (bytes[j] == b'`' || bytes[j] == b'~') {
                let fence_char = bytes[j];
                let mut fence_len = 0;
                while j + fence_len < len && bytes[j + fence_len] == fence_char {
                    fence_len += 1;
                }
                if fence_len >= 3 {
                    // Find end of opening fence line
                    let mut line_end = j + fence_len;
                    let mut valid_info = true;
                    while line_end < len && bytes[line_end] != b'\n' {
                        if fence_char == b'`' && bytes[line_end] == b'`' {
                            valid_info = false;
                        }
                        line_end += 1;
                    }
                    if valid_info {
                        let block_start = i;
                        let mut cursor = if line_end < len { line_end + 1 } else { len };
                        let mut block_end = len;
                        while cursor < len {
                            let mut k = cursor;
                            let mut close_spaces = 0;
                            while k < len && bytes[k] == b' ' && close_spaces < 3 {
                                k += 1;
                                close_spaces += 1;
                            }
                            let mut close_len = 0;
                            while k + close_len < len && bytes[k + close_len] == fence_char {
                                close_len += 1;
                            }
                            let mut end_of_line = k + close_len;
                            let mut only_ws = true;
                            while end_of_line < len && bytes[end_of_line] != b'\n' {
                                if bytes[end_of_line] != b' '
                                    && bytes[end_of_line] != b'\t'
                                    && bytes[end_of_line] != b'\r'
                                {
                                    only_ws = false;
                                }
                                end_of_line += 1;
                            }
                            if close_len >= fence_len && only_ws {
                                block_end = if end_of_line < len {
                                    end_of_line + 1
                                } else {
                                    len
                                };
                                break;
                            }
                            cursor = if end_of_line < len {
                                end_of_line + 1
                            } else {
                                len
                            };
                        }
                        ranges.push((block_start, block_end));
                        i = block_end;
                        continue;
                    }
                }
            }
        }

        // 2. Check inline code span
        if bytes[i] == b'`' {
            let tick_start = i;
            let mut tick_count = 0;
            while i + tick_count < len && bytes[i + tick_count] == b'`' {
                tick_count += 1;
            }
            let mut search = i + tick_count;
            let mut found_end = None;
            while search < len {
                if bytes[search] == b'`' {
                    let mut run = 0;
                    while search + run < len && bytes[search + run] == b'`' {
                        run += 1;
                    }
                    if run == tick_count {
                        found_end = Some(search + run);
                        break;
                    }
                    search += run;
                } else {
                    search += 1;
                }
            }
            if let Some(end) = found_end {
                ranges.push((tick_start, end));
                i = end;
                continue;
            } else {
                i += tick_count;
                continue;
            }
        }

        // 3. Markdown link destination `](...)`
        if bytes[i] == b']' && i + 1 < len && bytes[i + 1] == b'(' {
            let dest_start = i + 1;
            let mut k = i + 2;
            let mut depth = 1usize;
            while k < len && bytes[k] != b'\n' && bytes[k] != b'\r' {
                match bytes[k] {
                    b'\\' if k + 1 < len && bytes[k + 1] != b'\n' && bytes[k + 1] != b'\r' => {
                        k += 2;
                        continue;
                    }
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            ranges.push((dest_start, k + 1));
                            i = k + 1;
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            if depth == 0 {
                continue;
            }
        }

        // 4. Bare URLs (`http://`, `https://`, `ftp://`, `mailto:`)
        if let Some(url_end) = match_bare_url(content, i) {
            ranges.push((i, url_end));
            i = url_end;
            continue;
        }

        // Advance one UTF-8 char
        let ch = content[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    ranges
}

fn match_bare_url(content: &str, start: usize) -> Option<usize> {
    // Must not be preceded by ASCII alphanumeric
    if start > 0 {
        let prev = content[..start].chars().next_back()?;
        if prev.is_ascii_alphanumeric() {
            return None;
        }
    }
    let rest_bytes = &content.as_bytes()[start..];
    let prefix_len = if rest_bytes.len() >= 8 && rest_bytes[..8].eq_ignore_ascii_case(b"https://") {
        8
    } else if rest_bytes.len() >= 7
        && (rest_bytes[..7].eq_ignore_ascii_case(b"http://")
            || rest_bytes[..7].eq_ignore_ascii_case(b"mailto:"))
    {
        7
    } else if rest_bytes.len() >= 6 && rest_bytes[..6].eq_ignore_ascii_case(b"ftp://") {
        6
    } else {
        return None;
    };

    let mut end = start + prefix_len;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for (rel_idx, ch) in content[start + prefix_len..].char_indices() {
        if ch.is_whitespace() {
            break;
        }
        match ch {
            '<' | '>' | '"' | '\'' | '`' => break,
            '，' | '。' | '）' | '】' | '」' | '》' | '；' | '：' | '、' | '！' | '？' => {
                break
            }
            '(' => paren_depth += 1,
            ')' => {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
            }
            '[' => bracket_depth += 1,
            ']' => {
                if bracket_depth == 0 {
                    break;
                }
                bracket_depth -= 1;
            }
            _ => {}
        }
        end = start + prefix_len + rel_idx + ch.len_utf8();
    }

    if end > start + prefix_len {
        Some(end)
    } else {
        None
    }
}

/// Authoritative parser for tags (`#a/b/c`) and memo references (`@memo:<26-char ULID>`).
pub fn parse_content(content: &str) -> ParseResult {
    let excluded = compute_excluded_ranges(content);
    let mut result = ParseResult::default();
    let mut seen_explicit: HashSet<String> = HashSet::new();
    let mut seen_expanded: HashSet<String> = HashSet::new();
    let mut seen_refs: HashSet<String> = HashSet::new();

    let mut excl_idx = 0usize;
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // Skip excluded spans
        while excl_idx < excluded.len() && excluded[excl_idx].1 <= i {
            excl_idx += 1;
        }
        if excl_idx < excluded.len() && i >= excluded[excl_idx].0 && i < excluded[excl_idx].1 {
            i = excluded[excl_idx].1;
            continue;
        }

        // Check tag `#...`
        if bytes[i] == b'#' {
            let prev_char = if i == 0 {
                None
            } else {
                content[..i].chars().next_back()
            };
            if allows_tag_start(prev_char) {
                let body_start = i + 1;
                let mut body_end = body_start;
                for (rel_idx, ch) in content[body_start..].char_indices() {
                    // Stop if we hit the start of an excluded range
                    if excl_idx < excluded.len() && body_start + rel_idx >= excluded[excl_idx].0 {
                        break;
                    }
                    if is_tag_char(ch) {
                        body_end = body_start + rel_idx + ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if body_end > body_start {
                    let raw = &content[body_start..body_end];
                    if let Some(normalized) = normalize_tag(raw) {
                        result.tag_spans.push(ParsedTagSpan {
                            start: i,
                            end: body_end,
                            raw: raw.to_string(),
                            normalized: normalized.clone(),
                        });
                        if seen_explicit.insert(normalized.clone()) {
                            result.explicit_tags.push(normalized.clone());
                        }
                        for anc in expand_tag_ancestors(&normalized) {
                            if seen_expanded.insert(anc.clone()) {
                                result.tags.push(anc);
                            }
                        }
                    }
                    i = body_end;
                    continue;
                }
            }
            i += 1;
            continue;
        }

        // Check memo reference `@memo:<26-char ULID>`
        if bytes[i] == b'@' && i + 6 + 26 <= len && &bytes[i..i + 6] == b"@memo:" {
            let prev_ok = if i == 0 {
                true
            } else {
                let prev = bytes[i - 1];
                !(prev.is_ascii_alphanumeric() || prev == b'_')
            };
            let id_slice = &bytes[i + 6..i + 32];
            let id_ok = id_slice.iter().all(|&b| is_ulid_char(b));
            let next_ok = if i + 32 == len {
                true
            } else {
                let next = bytes[i + 32];
                !(next.is_ascii_alphanumeric() || next == b'_')
            };
            // Ensure reference does not overlap an excluded range
            let overlaps_excl = excl_idx < excluded.len() && excluded[excl_idx].0 < i + 32;

            if prev_ok && id_ok && next_ok && !overlaps_excl {
                let target_id = std::str::from_utf8(id_slice)
                    .unwrap()
                    .to_ascii_uppercase();
                result.ref_spans.push(ParsedRefSpan {
                    start: i,
                    end: i + 32,
                    target_id: target_id.clone(),
                });
                if seen_refs.insert(target_id.clone()) {
                    result.referenced_ids.push(target_id);
                }
                i += 32;
                continue;
            }
        }

        let ch = content[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    result
}

/// Rename a tag (and any of its sub-tags) inside `content` while preserving code blocks, inline code, and URLs.
pub fn rewrite_tag_in_content(content: &str, old_path: &str, new_path: &str) -> (String, bool) {
    let parsed = parse_content(content);
    let prefix = format!("{old_path}/");
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();

    for span in parsed.tag_spans {
        if span.normalized == old_path {
            replacements.push((span.start, span.end, format!("#{new_path}")));
        } else if let Some(rest) = span.normalized.strip_prefix(&prefix) {
            replacements.push((span.start, span.end, format!("#{new_path}/{rest}")));
        }
    }

    if replacements.is_empty() {
        return (content.to_string(), false);
    }

    let mut out = content.to_string();
    for (start, end, replacement) in replacements.into_iter().rev() {
        out.replace_range(start..end, &replacement);
    }
    (out, true)
}
