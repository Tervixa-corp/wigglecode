//! Structured Markdown, diff classification, and follow-up suggestion helpers
//! for rendering assistant output inside Wiggle's transcript components.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Plain(String),
    Bold(String),
    Code(String),
    Link { text: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageSegment {
    Heading { level: u8, text: String },
    Bullet { indent: u8, lead_code: String, text: String },
    Prose(String),
    CodeBlock { lang: String, code: String },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
}

fn is_table_divider(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') || !t.contains('-') {
        return false;
    }
    t.trim_matches('|')
        .split('|')
        .all(|cell| {
            let c = cell.trim();
            !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
        })
}

fn split_table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_matches('|');
    trimmed
        .split('|')
        .map(|c| strip_bold_markers(c.trim()))
        .collect()
}

fn parse_fence_open(trimmed: &str) -> Option<(char, usize, &str)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let rest = &trimmed[count..];
    if first == '`' && rest.contains('`') {
        return None;
    }
    Some((first, count, rest.trim()))
}

fn is_fence_close(trimmed: &str, fence_ch: char, fence_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_ch).count();
    count >= fence_len && trimmed[count..].trim().is_empty()
}

fn parse_heading(line: &str) -> Option<(u8, String)> {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &t[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((hashes.min(4) as u8, strip_bold_markers(rest.trim())));
        }
    }
    None
}

fn parse_bullet_lead_code(line: &str) -> Option<(u8, String, String)> {
    let spaces = line.chars().take_while(|&c| c == ' ').count();
    let trimmed = &line[spaces..];
    let rest = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* "))?;
    let after_open = rest.strip_prefix('`')?;
    let end_tick = after_open.find('`')?;
    let code = &after_open[..end_tick];
    if code.is_empty() || code.len() > 60 {
        return None;
    }
    let tail = after_open[end_tick + 1..]
        .trim_start_matches([':', '—', '-', ' '])
        .trim();
    let cleaned_tail = strip_bold_markers(tail);
    let indent = if spaces >= 2 { 1 } else { 0 };
    Some((indent, code.to_string(), cleaned_tail))
}

/// Extract the first `http://` or `https://` URL present in a text segment.
pub fn extract_first_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| "()[]<>,.;\"'".contains(c));
        if cleaned.starts_with("https://") || cleaned.starts_with("http://") {
            return Some(cleaned.to_string());
        }
    }
    None
}

/// Split an assistant Markdown message into clean prose paragraphs, structured
/// headings, bulleted symbol pills, fenced code blocks, and GFM tables.
#[cfg_attr(not(test), allow(dead_code))]
pub fn split_markdown(raw: &str) -> Vec<MessageSegment> {
    split_markdown_rich(raw)
        .into_iter()
        .map(|(seg, _)| seg)
        .collect()
}

/// Same as `split_markdown`, while also returning the unstripped inline-markdown
/// source text for `Prose` and `Bullet` segments so renderers can style `**bold**`,
/// `` `inline code` `` pills, and `[label](url)` links without breaking plain fallbacks.
pub fn split_markdown_rich(raw: &str) -> Vec<(MessageSegment, String)> {
    let mut segments = Vec::new();
    let mut prose_lines: Vec<String> = Vec::new();
    let mut raw_prose_lines: Vec<String> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut code_lang = String::new();
    let mut code_lines: Vec<&str> = Vec::new();
    let all_lines: Vec<&str> = raw.lines().collect();

    let flush_prose = |lines: &mut Vec<String>,
                       raw_lines: &mut Vec<String>,
                       out: &mut Vec<(MessageSegment, String)>| {
        let joined = lines.join("\n").trim().to_string();
        let raw_joined = raw_lines.join("\n").trim().to_string();
        lines.clear();
        raw_lines.clear();
        if !joined.is_empty() {
            out.push((MessageSegment::Prose(joined), raw_joined));
        }
    };

    let mut i = 0usize;
    while i < all_lines.len() {
        let line = all_lines[i];
        let trimmed = line.trim_start();
        if let Some((fch, flen)) = fence {
            if is_fence_close(trimmed, fch, flen) {
                let code = code_lines.join("\n");
                code_lines.clear();
                segments.push((
                    MessageSegment::CodeBlock {
                        lang: std::mem::take(&mut code_lang),
                        code,
                    },
                    String::new(),
                ));
                fence = None;
            } else {
                code_lines.push(line);
            }
            i += 1;
            continue;
        }
        if let Some((fch, flen, lang)) = parse_fence_open(trimmed) {
            flush_prose(&mut prose_lines, &mut raw_prose_lines, &mut segments);
            fence = Some((fch, flen));
            code_lang = lang.to_string();
            i += 1;
            continue;
        }
        if let Some((level, text)) = parse_heading(line) {
            flush_prose(&mut prose_lines, &mut raw_prose_lines, &mut segments);
            if !text.is_empty() {
                segments.push((MessageSegment::Heading { level, text }, String::new()));
            }
            i += 1;
            continue;
        }
        if let Some((indent, lead_code, text)) = parse_bullet_lead_code(line) {
            flush_prose(&mut prose_lines, &mut raw_prose_lines, &mut segments);
            let raw_tail = raw_bullet_lead_tail(line).unwrap_or_else(|| text.clone());
            segments.push((
                MessageSegment::Bullet {
                    indent,
                    lead_code,
                    text,
                },
                raw_tail,
            ));
            i += 1;
            continue;
        }
        if line.contains('|') && i + 1 < all_lines.len() && is_table_divider(all_lines[i + 1]) {
            flush_prose(&mut prose_lines, &mut raw_prose_lines, &mut segments);
            let headers = split_table_cells(line);
            let mut rows = Vec::new();
            i += 2;
            while i < all_lines.len() && all_lines[i].contains('|') && !all_lines[i].trim().is_empty() {
                rows.push(split_table_cells(all_lines[i]));
                i += 1;
            }
            segments.push((MessageSegment::Table { headers, rows }, String::new()));
            continue;
        }
        let formatted = format_prose_line(line);
        let raw_formatted = format_raw_prose_line(line);
        prose_lines.push(formatted);
        raw_prose_lines.push(raw_formatted);
        i += 1;
    }

    if fence.is_some() {
        let code = code_lines.join("\n");
        if !code.is_empty() {
            segments.push((
                MessageSegment::CodeBlock {
                    lang: code_lang,
                    code,
                },
                String::new(),
            ));
        }
    } else {
        flush_prose(&mut prose_lines, &mut raw_prose_lines, &mut segments);
    }

    if segments.is_empty() && !raw.trim().is_empty() {
        let t = raw.trim().to_string();
        segments.push((MessageSegment::Prose(t.clone()), t));
    }
    segments
}

fn raw_bullet_lead_tail(line: &str) -> Option<String> {
    let spaces = line.chars().take_while(|&c| c == ' ').count();
    let rest = line[spaces..].strip_prefix("- ").or_else(|| line[spaces..].strip_prefix("* "))?;
    let after_open = rest.strip_prefix('`')?;
    let end_tick = after_open.find('`')?;
    let code = &after_open[..end_tick];
    if code.is_empty() || code.len() > 60 {
        return None;
    }
    Some(
        after_open[end_tick + 1..]
            .trim_start_matches([':', '—', '-', ' '])
            .trim()
            .to_string(),
    )
}

fn format_raw_prose_line(line: &str) -> String {
    let t_raw = line.trim();
    if t_raw.len() >= 3
        && (t_raw.chars().all(|c| c == '-' || c == ' ') && t_raw.matches('-').count() >= 3
            || t_raw.chars().all(|c| c == '*' || c == ' ') && t_raw.matches('*').count() >= 3
            || t_raw.chars().all(|c| c == '_' || c == ' ') && t_raw.matches('_').count() >= 3)
    {
        return "────────────────────────".to_string();
    }
    let t = line.trim_start();
    let indent = " ".repeat(line.len().saturating_sub(t.len()));
    if let Some(rest) = t.strip_prefix("> ") {
        return format!("{indent}│ {rest}");
    }
    if let Some(rest) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("* [ ] ")) {
        return format!("{indent}☐ {rest}");
    }
    if let Some(rest) = t
        .strip_prefix("- [x] ")
        .or_else(|| t.strip_prefix("- [X] "))
        .or_else(|| t.strip_prefix("* [x] "))
        .or_else(|| t.strip_prefix("* [X] "))
    {
        return format!("{indent}☑ {rest}");
    }
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return format!("{indent}• {rest}");
    }
    line.to_string()
}

/// Parse inline Markdown spans (`code`, **bold**, [label](url)) outside backticks.
pub fn parse_inline_spans(text: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let mut plain_buf = String::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;

    let flush_plain = |buf: &mut String, spans: &mut Vec<InlineSpan>| {
        if !buf.is_empty() {
            spans.push(InlineSpan::Plain(std::mem::take(buf)));
        }
    };

    while i < bytes.len() {
        // Inline `code`
        if bytes[i] == b'`' {
            if let Some(rel_end) = text[i + 1..].find('`') {
                let inner = &text[i + 1..i + 1 + rel_end];
                if !inner.is_empty() {
                    flush_plain(&mut plain_buf, &mut out);
                    out.push(InlineSpan::Code(inner.to_string()));
                    i = i + 1 + rel_end + 1;
                    continue;
                }
            }
        }
        // Inline **bold**
        if bytes[i..].starts_with(b"**") {
            let after = &text[i + 2..];
            if !after.starts_with(char::is_whitespace) {
                if let Some(rel_end) = after.find("**") {
                    if rel_end > 0 {
                        flush_plain(&mut plain_buf, &mut out);
                        out.push(InlineSpan::Bold(after[..rel_end].to_string()));
                        i = i + 2 + rel_end + 2;
                        continue;
                    }
                }
            }
        }
        // Inline [label](url)
        if bytes[i] == b'[' {
            if let Some(close_bracket) = text[i + 1..].find("](") {
                let label = &text[i + 1..i + 1 + close_bracket];
                let url_start = i + 1 + close_bracket + 2;
                if let Some(close_paren) = text[url_start..].find(')') {
                    let url = &text[url_start..url_start + close_paren];
                    if !label.is_empty() && (url.starts_with("http://") || url.starts_with("https://")) {
                        flush_plain(&mut plain_buf, &mut out);
                        out.push(InlineSpan::Link {
                            text: label.to_string(),
                            url: url.to_string(),
                        });
                        i = url_start + close_paren + 1;
                        continue;
                    }
                }
            }
        }

        if let Some(ch) = text[i..].chars().next() {
            plain_buf.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    flush_plain(&mut plain_buf, &mut out);
    out
}

/// Tokenize inline spans into word/pill pieces (`kind: 0 plain, 1 bold, 2 code, 3 link`)
/// suitable for Slint `FlexboxLayout` wrapping. Returns empty when there is no
/// rich formatting (bold/code/link) so plain paragraphs use native fast `Text` wrapping.
pub fn tokenize_inline_for_flow(raw_text: &str) -> Vec<(i32, String, String)> {
    if raw_text.len() > 1600 || raw_text.contains('\n') {
        return Vec::new();
    }
    let spans = parse_inline_spans(raw_text);
    let has_rich = spans
        .iter()
        .any(|s| !matches!(s, InlineSpan::Plain(_)));
    if !has_rich {
        return Vec::new();
    }

    let push_words = |kind: i32, s: &str, url: &str, out: &mut Vec<(i32, String, String)>| {
        let chars: Vec<char> = s.chars().collect();
        let mut idx = 0usize;
        while idx < chars.len() {
            let mut token = String::new();
            while idx < chars.len() && !chars[idx].is_whitespace() {
                token.push(chars[idx]);
                idx += 1;
            }
            while idx < chars.len() && chars[idx].is_whitespace() {
                token.push(' ');
                idx += 1;
            }
            if !token.is_empty() {
                out.push((kind, token, url.to_string()));
            }
        }
    };

    let mut tokens = Vec::new();
    for (idx, span) in spans.iter().enumerate() {
        match span {
            InlineSpan::Plain(p) => push_words(0, p, "", &mut tokens),
            InlineSpan::Bold(b) => push_words(1, b, "", &mut tokens),
            InlineSpan::Code(c) => {
                // Attach tiny spacer before or after code pills cleanly inside FlexboxLayout.
                tokens.push((2, c.clone(), String::new()));
                let next_starts_with_punct = match spans.get(idx + 1) {
                    Some(InlineSpan::Plain(nx)) => nx
                        .chars()
                        .next()
                        .map(|ch| matches!(ch, '.' | ',' | ':' | ';' | ')' | ']' | '!' | '?'))
                        .unwrap_or(false),
                    _ => false,
                };
                if !next_starts_with_punct && idx + 1 < spans.len() {
                    if let Some(InlineSpan::Plain(nx)) = spans.get(idx + 1) {
                        if nx.starts_with(char::is_whitespace) {
                            tokens.push((0, " ".to_string(), String::new()));
                        }
                    } else {
                        tokens.push((0, " ".to_string(), String::new()));
                    }
                }
            }
            InlineSpan::Link { text, url } => push_words(3, text, url, &mut tokens),
        }
    }
    tokens
}

/// Normalize markdown lines into clean readable prose while keeping structure
/// (task checkboxes, bullet/ordered lists, blockquotes, horizontal rules, inline code).
fn format_prose_line(line: &str) -> String {
    let t_raw = line.trim();
    if t_raw.len() >= 3
        && (t_raw.chars().all(|c| c == '-' || c == ' ') && t_raw.matches('-').count() >= 3
            || t_raw.chars().all(|c| c == '*' || c == ' ') && t_raw.matches('*').count() >= 3
            || t_raw.chars().all(|c| c == '_' || c == ' ') && t_raw.matches('_').count() >= 3)
    {
        return "────────────────────────".to_string();
    }
    let stripped = strip_bold_markers(line);
    let t = stripped.trim_start();
    let indent = " ".repeat(stripped.len().saturating_sub(t.len()));
    if let Some(rest) = t.strip_prefix("> ") {
        return format!("{indent}│ {rest}");
    }
    if let Some(rest) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("* [ ] ")) {
        return format!("{indent}☐ {rest}");
    }
    if let Some(rest) = t
        .strip_prefix("- [x] ")
        .or_else(|| t.strip_prefix("- [X] "))
        .or_else(|| t.strip_prefix("* [x] "))
        .or_else(|| t.strip_prefix("* [X] "))
    {
        return format!("{indent}☑ {rest}");
    }
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return format!("{indent}• {rest}");
    }
    stripped
}

/// Strip balanced Markdown `**bold**` markers outside backtick code spans while
/// preserving `__init__`, `snake__case`, and literal identifiers intact.
fn strip_bold_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'`' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            out.push_str(&text[start..i]);
            continue;
        }
        if bytes[i..].starts_with(b"**") {
            let after_open = &text[i + 2..];
            if !after_open.starts_with(char::is_whitespace) {
                if let Some(close_rel) = after_open.find("**") {
                    if close_rel > 0 {
                        let inner = &after_open[..close_rel];
                        out.push_str(inner);
                        i = i + 2 + close_rel + 2;
                        continue;
                    }
                }
            }
        }
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Count `+` additions and `-` deletions from a unified diff preview string.
pub fn count_diff_lines(diff: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// Classify unified diff lines along with their real target file line numbers
/// (parsed from `@@ -a,b +c,d @@` hunks), returning `(kind, line_num, text)`.
pub fn diff_lines_with_numbers(diff: &str) -> Vec<(i32, i32, String)> {
    let mut out = Vec::new();
    let mut next_new_line: i32 = 1;
    let mut next_old_line: i32 = 1;
    for line in diff.lines() {
        let kind = classify_diff_line(line);
        if kind == 3 && line.starts_with("@@") {
            // Format: @@ -old_start[,len] +new_start[,len] @@
            if let Some(plus_part) = line.split('+').nth(1) {
                let num_str: String = plus_part.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = num_str.parse::<i32>() {
                    next_new_line = n.max(1);
                }
            }
            if let Some(minus_part) = line.split('-').nth(1) {
                let num_str: String = minus_part.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = num_str.parse::<i32>() {
                    next_old_line = n.max(1);
                }
            }
            out.push((kind, 0, line.to_string()));
        } else if kind == 1 {
            out.push((kind, next_new_line, line.to_string()));
            next_new_line += 1;
        } else if kind == 2 {
            out.push((kind, next_old_line, line.to_string()));
            next_old_line += 1;
        } else {
            let ln = if line.starts_with("+++") || line.starts_with("---") {
                0
            } else {
                let cur = next_new_line;
                next_new_line += 1;
                next_old_line += 1;
                cur
            };
            out.push((kind, ln, line.to_string()));
        }
    }
    out
}

/// Classify one line of unified diff: 0 context/meta, 1 added (+), 2 removed (-), 3 hunk header (@@).
pub fn classify_diff_line(line: &str) -> i32 {
    if line.starts_with("@@") || line.starts_with("diff ") || line.starts_with("index ") {
        3
    } else if line.starts_with('+') && !line.starts_with("+++") {
        1
    } else if line.starts_with('-') && !line.starts_with("---") {
        2
    } else {
        0
    }
}

/// Context-aware follow-up suggestion pills shown beneath finished assistant responses.
pub fn suggested_followups(has_changes: bool, had_errors: bool) -> Vec<(&'static str, &'static str)> {
    let mut pills = Vec::new();
    if had_errors {
        pills.push((
            "Diagnose & fix errors",
            "Diagnose the failing output above and propose a clean fix.",
        ));
    }
    if has_changes {
        pills.push((
            "Review changes",
            "Review all uncommitted git changes carefully for bugs, edge cases, and regressions.",
        ));
        pills.push((
            "Run tests",
            "Run the relevant project test suite and verify everything passes cleanly.",
        ));
    } else {
        pills.push((
            "Explain next steps",
            "Give me the clearest next concrete implementation steps for this task.",
        ));
        pills.push((
            "Check architecture",
            "Verify edge cases and suggest any cleanup or tests we should add.",
        ));
    }
    pills.push((
        "Brainstorm follow-ups",
        "Brainstorm high-value follow-up improvements and polish opportunities.",
    ));
    pills
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_prose_and_code_blocks() {
        let md = "## Result\nUpdated **handler**.\n\n```rust\nfn main() {}\n```\nDone!";
        let segs = split_markdown(md);
        assert_eq!(segs.len(), 4);
        assert_eq!(
            segs[0],
            MessageSegment::Heading {
                level: 2,
                text: "Result".to_string(),
            }
        );
        assert_eq!(
            segs[1],
            MessageSegment::Prose("Updated handler.".to_string())
        );
        assert_eq!(
            segs[2],
            MessageSegment::CodeBlock {
                lang: "rust".to_string(),
                code: "fn main() {}".to_string()
            }
        );
        assert_eq!(segs[3], MessageSegment::Prose("Done!".to_string()));
    }

    #[test]
    fn preserves_dunder_and_inline_code() {
        let md = "Call `__init__` and `**raw**` in my__var.\n~~~py\ndef __init__(self):\n    pass\n~~~";
        let segs = split_markdown(md);
        assert_eq!(
            segs[0],
            MessageSegment::Prose("Call `__init__` and `**raw**` in my__var.".to_string())
        );
        assert_eq!(
            segs[1],
            MessageSegment::CodeBlock {
                lang: "py".to_string(),
                code: "def __init__(self):\n    pass".to_string()
            }
        );
    }

    #[test]
    fn parses_markdown_pipe_table() {
        let md = "Summary:\n| Name | Status |\n| --- | --- |\n| ui | **ok** |\n| acp | ready |";
        let segs = split_markdown(md);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0], MessageSegment::Prose("Summary:".to_string()));
        assert_eq!(
            segs[1],
            MessageSegment::Table {
                headers: vec!["Name".into(), "Status".into()],
                rows: vec![
                    vec!["ui".into(), "ok".into()],
                    vec!["acp".into(), "ready".into()],
                ],
            }
        );
    }

    #[test]
    fn counts_and_classifies_diffs() {
        let diff = "@@ -1,2 +1,2 @@\n-old line\n+new line\n+second line\n context";
        assert_eq!(count_diff_lines(diff), (2, 1));
        assert_eq!(classify_diff_line("@@ -1,2 +1,2 @@"), 3);
        assert_eq!(classify_diff_line("+new line"), 1);
        assert_eq!(classify_diff_line("-old line"), 2);
        assert_eq!(classify_diff_line(" context"), 0);
    }

    #[test]
    fn parses_bullet_lead_code_and_real_diff_line_numbers() {
        let segs = split_markdown("- `skills/mod.rs`: sorted cleanly via https://example.com/docs");
        assert_eq!(
            segs[0],
            MessageSegment::Bullet {
                indent: 0,
                lead_code: "skills/mod.rs".into(),
                text: "sorted cleanly via https://example.com/docs".into(),
            }
        );
        assert_eq!(
            extract_first_url("visit https://example.com/docs."),
            Some("https://example.com/docs".into())
        );

        let numbered = diff_lines_with_numbers("@@ -10,2 +42,3 @@\n ctx\n-old\n+new\n+two");
        assert_eq!(numbered[0], (3, 0, "@@ -10,2 +42,3 @@".into()));
        assert_eq!(numbered[1], (0, 42, " ctx".into()));
        assert_eq!(numbered[2], (2, 11, "-old".into()));
        assert_eq!(numbered[3], (1, 43, "+new".into()));
        assert_eq!(numbered[4], (1, 44, "+two".into()));
    }

    #[test]
    fn parses_inline_bold_code_pills_and_flow_tokens() {
        let tokens = tokenize_inline_for_flow("**AgentRunRequest** refactor — `too_many_arguments`, removed.");
        assert!(tokens.iter().any(|(k, t, _)| *k == 1 && t == "AgentRunRequest"));
        assert!(tokens.iter().any(|(k, t, _)| *k == 2 && t == "too_many_arguments"));
    }
}
