//! Transcript and stream mapping: turns ACP updates into the blocks the
//! Slint list renders, and rebuilds that list from the current session state.
//!
//! These are pure view-model functions: they take `App` (or its blocks) and
//! return Slint model rows, which keeps `main` free of transcript layout.

use crate::*;
use crate::{ModelRc, SharedString, VecModel};

pub(crate) fn split_diff_rows(diff: &str) -> Vec<crate::DiffLineRow> {
    core::markdown::diff_lines_with_numbers(diff)
        .into_iter()
        .take(300)
        .map(|(kind, line_num, text)| crate::DiffLineRow {
            kind,
            line_num,
            text: text.into(),
        })
        .collect()
}

pub(crate) fn parse_diff_lines_for_block(raw: &str) -> Vec<crate::DiffLineRow> {
    core::markdown::diff_lines_with_numbers(raw)
        .into_iter()
        .take(100)
        .map(|(kind, line_num, text)| crate::DiffLineRow {
            kind,
            line_num,
            text: text.into(),
        })
        .collect()
}

pub(crate) fn format_prompt_with_diff_comments(trimmed: &str, comments: &[(String, String)]) -> String {
    if comments.is_empty() {
        return trimmed.to_string();
    }
    let mut out = String::from("Inline diff review comments:\n");
    for (target, comment) in comments {
        out.push_str(&format!("- {target}: {comment}\n"));
    }
    out.push('\n');
    out.push_str(trimmed);
    out
}

pub(crate) fn table_segment_rows(headers: &[String], rows: &[Vec<String>]) -> (String, ModelRc<crate::TableRowItem>) {
    let mut table_items = Vec::with_capacity(rows.len() + 1);
    let mut text_fallback = String::new();
    if !headers.is_empty() {
        text_fallback.push_str(&headers.join(" | "));
        let cells: Vec<SharedString> = headers.iter().map(|s| s.clone().into()).collect();
        table_items.push(crate::TableRowItem {
            header: true,
            cells: ModelRc::new(VecModel::from(cells)),
        });
    }
    for row in rows {
        if !text_fallback.is_empty() {
            text_fallback.push('\n');
        }
        text_fallback.push_str(&row.join(" | "));
        let cells: Vec<SharedString> = row.iter().map(|s| s.clone().into()).collect();
        table_items.push(crate::TableRowItem {
            header: false,
            cells: ModelRc::new(VecModel::from(cells)),
        });
    }
    (text_fallback, ModelRc::new(VecModel::from(table_items)))
}

fn inline_span_rows(raw_text: &str) -> ModelRc<crate::InlineSpanItem> {
    let tokens = core::markdown::tokenize_inline_for_flow(raw_text);
    if tokens.is_empty() {
        return ModelRc::default();
    }
    let rows: Vec<crate::InlineSpanItem> = tokens
        .into_iter()
        .map(|(kind, text, url)| crate::InlineSpanItem {
            kind,
            text: text.into(),
            url: url.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

#[cfg(test)]
pub(crate) fn build_transcript_items(app: &App) -> Vec<crate::TranscriptItem> {
    build_transcript_items_rt(app.active_rt())
}

pub(crate) fn build_transcript_items_rt(app: &SessionRuntime) -> Vec<crate::TranscriptItem> {
    let mut turn_diffs: BTreeMap<i32, (i32, i32)> = BTreeMap::new();
    let mut turn_tools: BTreeMap<i32, i32> = BTreeMap::new();
    for b in &app.blocks {
        if b.turn_id > 0 {
            if b.diff_added > 0 || b.diff_removed > 0 {
                let entry = turn_diffs.entry(b.turn_id).or_insert((0, 0));
                entry.0 += b.diff_added;
                entry.1 += b.diff_removed;
            }
            if matches!(b.kind, 4..=6) {
                *turn_tools.entry(b.turn_id).or_insert(0) += 1;
            }
        }
    }

    let mut out = Vec::with_capacity(app.blocks.len() + 8);
    let blocks = &app.blocks;
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        let turn_collapsed = b.turn_id > 0 && app.collapsed_turns.contains(&b.turn_id);
        let hidden = turn_collapsed && matches!(b.kind, 2 | 4 | 5 | 6);

        if matches!(b.kind, 4 | 6) && !b.running && b.subtitle != "compact" {
            let group_kind = b.kind;
            let group_turn = b.turn_id;
            let mut end = i + 1;
            while end < blocks.len() {
                let nb = &blocks[end];
                let nb_hidden = nb.turn_id > 0
                    && app.collapsed_turns.contains(&nb.turn_id)
                    && matches!(nb.kind, 2 | 4 | 5 | 6);
                if nb.kind == group_kind
                    && !nb.running
                    && nb.subtitle != "compact"
                    && nb.turn_id == group_turn
                    && nb_hidden == hidden
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if end - i >= 2 {
                let run = &blocks[i..end];
                let grp_id = format!("grp_{group_kind}_{}", run[0].id);
                let is_expanded = app.expanded_tool_groups.contains(&grp_id);
                let any_failed = run.iter().any(|item| item.failed);
                let title = if group_kind == 4 {
                    format!("Ran {} terminal commands", run.len())
                } else {
                    format!("Explored {} items", run.len())
                };
                let subtitle = if group_kind == 4 {
                    format!("{} finished", run.len())
                } else {
                    format!("{} ops", run.len())
                };
                let body = run
                    .iter()
                    .map(|item| {
                        let snippet: String = item
                            .body
                            .lines()
                            .take(4)
                            .collect::<Vec<_>>()
                            .join("\n");
                        if group_kind == 4 {
                            if snippet.is_empty() {
                                format!("$ {}  [{}]", item.title, item.subtitle)
                            } else {
                                format!("$ {}\n{}", item.title, snippet)
                            }
                        } else if snippet.is_empty() {
                            if item.subtitle.is_empty() {
                                item.title.clone()
                            } else {
                                format!("{} · {}", item.title, item.subtitle)
                            }
                        } else {
                            format!("{} · {}\n{}", item.title, item.subtitle, snippet)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                out.push(crate::TranscriptItem {
                    id: grp_id.into(),
                    kind: group_kind,
                    title: title.into(),
                    subtitle: subtitle.into(),
                    file_path: "".into(),
                    body: body.into(),
                    inline_spans: ModelRc::default(),
                    code_lang: "".into(),
                    code_body: "".into(),
                    table_rows: ModelRc::default(),
                    diff_lines: ModelRc::default(),
                    is_heading: false,
                    heading_level: 0,
                    lead_code: "".into(),
                    link_url: "".into(),
                    expanded: is_expanded,
                    running: false,
                    failed: any_failed,
                    diff_added: 0,
                    diff_removed: 0,
                    group_count: run.len() as i32,
                    feedback: 0,
                    turn_id: group_turn,
                    hidden_by_turn: hidden,
                });
                i = end;
                continue;
            }
        }

        if b.kind == 3 {
            let segs = core::markdown::split_markdown_rich(&b.body);
            if segs.len() <= 1 {
                let (body, raw_inline, code_lang, code_body, table_rows, is_heading, heading_level, lead_code) =
                    match segs.into_iter().next() {
                        Some((core::markdown::MessageSegment::Heading { level, text }, _)) => (
                            text,
                            String::new(),
                            String::new(),
                            String::new(),
                            ModelRc::default(),
                            true,
                            level as i32,
                            String::new(),
                        ),
                        Some((core::markdown::MessageSegment::CodeBlock { lang, code }, _)) => (
                            String::new(),
                            String::new(),
                            lang,
                            code,
                            ModelRc::default(),
                            false,
                            0,
                            String::new(),
                        ),
                        Some((core::markdown::MessageSegment::Table { headers, rows }, _)) => {
                            let (fallback, model) = table_segment_rows(&headers, &rows);
                            (fallback, String::new(), String::new(), String::new(), model, false, 0, String::new())
                        }
                        Some((core::markdown::MessageSegment::Prose(p), raw_p)) => (
                            p,
                            raw_p,
                            String::new(),
                            String::new(),
                            ModelRc::default(),
                            false,
                            0,
                            String::new(),
                        ),
                        Some((core::markdown::MessageSegment::Bullet { indent, lead_code, text }, raw_tail)) => (
                            text,
                            raw_tail,
                            String::new(),
                            String::new(),
                            ModelRc::default(),
                            false,
                            indent as i32,
                            lead_code,
                        ),
                        None => (
                            plain(&b.body),
                            String::new(),
                            String::new(),
                            String::new(),
                            ModelRc::default(),
                            false,
                            0,
                            String::new(),
                        ),
                    };
                let link_url = core::markdown::extract_first_url(&body).unwrap_or_default();
                let seg_id = b.id.clone();
                let fb = app.block_feedback.get(&seg_id).copied().unwrap_or(0);
                // If multi-line prose contains inline formatting, split into per-line
                // items so every line renders its own DM Mono code pills & bold weights.
                if raw_inline.contains('\n') && (raw_inline.contains('`') || raw_inline.contains("**") || raw_inline.contains("](")) {
                    let lines: Vec<&str> = raw_inline.lines().filter(|l| !l.trim().is_empty()).collect();
                    let line_total = lines.len();
                    for (lidx, ln) in lines.into_iter().enumerate() {
                        let sub_id = format!("{seg_id}_l{lidx}");
                        let sub_fb = app.block_feedback.get(&sub_id).copied().unwrap_or(0);
                        out.push(crate::TranscriptItem {
                            id: sub_id.into(),
                            kind: 3,
                            title: if lidx == 0 { b.title.clone() } else { String::new() }.into(),
                            subtitle: if lidx == 0 { b.subtitle.clone() } else { String::new() }.into(),
                            file_path: "".into(),
                            body: ln.into(),
                            inline_spans: inline_span_rows(ln),
                            code_lang: "".into(),
                            code_body: "".into(),
                            table_rows: ModelRc::default(),
                            diff_lines: ModelRc::default(),
                            is_heading: false,
                            heading_level: 0,
                            lead_code: "".into(),
                            link_url: core::markdown::extract_first_url(ln).unwrap_or_default().into(),
                            expanded: true,
                            running: b.running || lidx + 1 < line_total,
                            failed: b.failed,
                            diff_added: 0,
                            diff_removed: 0,
                            group_count: 1,
                            feedback: sub_fb,
                            turn_id: b.turn_id,
                            hidden_by_turn: false,
                        });
                    }
                } else {
                    out.push(crate::TranscriptItem {
                        id: seg_id.into(),
                        kind: 3,
                        title: b.title.clone().into(),
                        subtitle: b.subtitle.clone().into(),
                        file_path: "".into(),
                        body: body.into(),
                        inline_spans: inline_span_rows(&raw_inline),
                        code_lang: code_lang.into(),
                        code_body: code_body.into(),
                        table_rows,
                        diff_lines: ModelRc::default(),
                        is_heading,
                        heading_level,
                        lead_code: lead_code.into(),
                        link_url: link_url.into(),
                        expanded: b.expanded,
                        running: b.running,
                        failed: b.failed,
                        diff_added: 0,
                        diff_removed: 0,
                        group_count: 1,
                        feedback: fb,
                        turn_id: b.turn_id,
                        hidden_by_turn: false,
                    });
                }
            } else {
                let total_segs = segs.len();
                for (idx, (seg, raw_inline)) in segs.into_iter().enumerate() {
                    let (body, code_lang, code_body, table_rows, is_heading, heading_level, lead_code) =
                        match seg {
                            core::markdown::MessageSegment::Heading { level, text } => (
                                text,
                                String::new(),
                                String::new(),
                                ModelRc::default(),
                                true,
                                level as i32,
                                String::new(),
                            ),
                            core::markdown::MessageSegment::CodeBlock { lang, code } => (
                                String::new(),
                                lang,
                                code,
                                ModelRc::default(),
                                false,
                                0,
                                String::new(),
                            ),
                            core::markdown::MessageSegment::Table { headers, rows } => {
                                let (fallback, model) = table_segment_rows(&headers, &rows);
                                (fallback, String::new(), String::new(), model, false, 0, String::new())
                            }
                            core::markdown::MessageSegment::Prose(p) => (
                                p,
                                String::new(),
                                String::new(),
                                ModelRc::default(),
                                false,
                                0,
                                String::new(),
                            ),
                            core::markdown::MessageSegment::Bullet { indent, lead_code, text } => (
                                text,
                                String::new(),
                                String::new(),
                                ModelRc::default(),
                                false,
                                indent as i32,
                                lead_code,
                            ),
                        };
                    let link_url = core::markdown::extract_first_url(&body).unwrap_or_default();
                    let seg_id = format!("{}_{idx}", b.id);
                    let fb = app.block_feedback.get(&seg_id).copied().unwrap_or(0);
                    if raw_inline.contains('\n') && lead_code.is_empty() && !is_heading && (raw_inline.contains('`') || raw_inline.contains("**") || raw_inline.contains("](")) {
                        let lines: Vec<&str> = raw_inline.lines().filter(|l| !l.trim().is_empty()).collect();
                        let line_total = lines.len();
                        for (lidx, ln) in lines.into_iter().enumerate() {
                            let sub_id = format!("{seg_id}_l{lidx}");
                            let sub_fb = app.block_feedback.get(&sub_id).copied().unwrap_or(0);
                            out.push(crate::TranscriptItem {
                                id: sub_id.into(),
                                kind: 3,
                                title: if idx == 0 && lidx == 0 { b.title.clone() } else { String::new() }.into(),
                                subtitle: if idx == 0 && lidx == 0 { b.subtitle.clone() } else { String::new() }.into(),
                                file_path: "".into(),
                                body: ln.into(),
                                inline_spans: inline_span_rows(ln),
                                code_lang: "".into(),
                                code_body: "".into(),
                                table_rows: ModelRc::default(),
                                diff_lines: ModelRc::default(),
                                is_heading: false,
                                heading_level: 0,
                                lead_code: "".into(),
                                link_url: core::markdown::extract_first_url(ln).unwrap_or_default().into(),
                                expanded: true,
                                running: b.running || idx + 1 < total_segs || lidx + 1 < line_total,
                                failed: b.failed,
                                diff_added: 0,
                                diff_removed: 0,
                                group_count: 1,
                                feedback: sub_fb,
                                turn_id: b.turn_id,
                                hidden_by_turn: false,
                            });
                        }
                    } else {
                        out.push(crate::TranscriptItem {
                            id: seg_id.into(),
                            kind: 3,
                            title: if idx == 0 { b.title.clone() } else { String::new() }.into(),
                            subtitle: if idx == 0 { b.subtitle.clone() } else { String::new() }.into(),
                            file_path: "".into(),
                            body: body.into(),
                            inline_spans: inline_span_rows(&raw_inline),
                            code_lang: code_lang.into(),
                            code_body: code_body.into(),
                            table_rows,
                            diff_lines: ModelRc::default(),
                            is_heading,
                            heading_level,
                            lead_code: lead_code.into(),
                            link_url: link_url.into(),
                            expanded: true,
                            running: b.running || idx + 1 < total_segs,
                            failed: b.failed,
                            diff_added: 0,
                            diff_removed: 0,
                            group_count: 1,
                            feedback: fb,
                            turn_id: b.turn_id,
                            hidden_by_turn: false,
                        });
                    }
                }
            }
            i += 1;
            continue;
        }

        let (da, dr, expanded, gcount) = if b.kind == 1 {
            let (ta, td) = turn_diffs.get(&b.turn_id).copied().unwrap_or((0, 0));
            let tc = turn_tools.get(&b.turn_id).copied().unwrap_or(0);
            (ta, td, !turn_collapsed, tc)
        } else {
            (b.diff_added, b.diff_removed, b.expanded, 1)
        };

        let diff_rows: ModelRc<crate::DiffLineRow> = if b.kind == 5 && !b.body.is_empty() {
            ModelRc::new(VecModel::from(parse_diff_lines_for_block(&b.body)))
        } else {
            ModelRc::default()
        };
        let link_url = if b.kind == 7 {
            core::markdown::extract_first_url(&b.body).unwrap_or_default()
        } else {
            String::new()
        };

        out.push(crate::TranscriptItem {
            id: b.id.clone().into(),
            kind: b.kind,
            title: b.title.clone().into(),
            subtitle: b.subtitle.clone().into(),
            file_path: b.file_path.clone().into(),
            body: b.body.clone().into(),
            inline_spans: ModelRc::default(),
            code_lang: "".into(),
            code_body: "".into(),
            table_rows: ModelRc::default(),
            diff_lines: diff_rows,
            is_heading: false,
            heading_level: 0,
            lead_code: "".into(),
            link_url: link_url.into(),
            expanded,
            running: b.running,
            failed: b.failed,
            diff_added: da,
            diff_removed: dr,
            group_count: gcount,
            feedback: 0,
            turn_id: b.turn_id,
            hidden_by_turn: hidden,
        });
        i += 1;
    }
    out
}

pub(crate) fn transcript_fingerprint_rt(app: &SessionRuntime) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    app.session_key.hash(&mut hasher);
    app.blocks.len().hash(&mut hasher);
    for block in &app.blocks {
        block.id.hash(&mut hasher);
        block.kind.hash(&mut hasher);
        block.title.hash(&mut hasher);
        block.subtitle.hash(&mut hasher);
        block.file_path.hash(&mut hasher);
        block.body.hash(&mut hasher);
        block.expanded.hash(&mut hasher);
        block.running.hash(&mut hasher);
        block.failed.hash(&mut hasher);
        block.diff_added.hash(&mut hasher);
        block.diff_removed.hash(&mut hasher);
        block.turn_id.hash(&mut hasher);
    }
    for turn in &app.collapsed_turns {
        turn.hash(&mut hasher);
    }
    for group in &app.expanded_tool_groups {
        group.hash(&mut hasher);
    }
    for (id, vote) in &app.block_feedback {
        id.hash(&mut hasher);
        vote.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
pub(crate) fn apply_stream_update(app: &mut App, upd: StreamUpdate) {
    let mut seq = app.work_seq;
    apply_stream_update_rt(app.active_rt_mut(), &mut seq, upd);
    app.work_seq = seq;
}

pub(crate) fn apply_stream_update_rt(
    state: &mut SessionRuntime,
    work_seq: &mut u64,
    upd: StreamUpdate,
) {
    let root = state.cwd.clone();
    let tid = state.current_turn_id.max(1);
    match upd {
        StreamUpdate::UserMessageChunk(text) => {
            if let Some(last) = state.blocks.last_mut() {
                if last.kind == 0 && state.replaying {
                    last.body.push_str(&text);
                    return;
                }
            }
            *work_seq += 1;
            state.current_turn_id += 1;
            let replay_tid = state.current_turn_id;
            push_block_rt(
                state,
                TranscriptBlock {
                    id: format!("replay_u_{}", *work_seq),
                    kind: 0,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: text,
                    expanded: true,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: replay_tid,
                },
            );
        }
        StreamUpdate::AgentThoughtChunk(text) => {
            if let Some(last) = state.blocks.last_mut() {
                if last.kind == 2 && last.running {
                    last.body.push_str(&text);
                    return;
                }
            }
            *work_seq += 1;
            push_block_rt(
                state,
                TranscriptBlock {
                    id: format!("think_{}", *work_seq),
                    kind: 2,
                    title: "Thinking".to_string(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: text,
                    expanded: false,
                    running: true,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
        }
        StreamUpdate::AgentMessageChunk(text) => {
            for b in &mut state.blocks {
                if b.kind == 2 && b.running {
                    b.running = false;
                }
            }
            if state.compacting_turn {
                if let Some(cmp) = state
                    .blocks
                    .iter_mut()
                    .rev()
                    .find(|b| b.kind == 6 && b.subtitle == "compact")
                {
                    cmp.body.push_str(&text);
                    return;
                }
            }
            if let Some(last) = state.blocks.last_mut() {
                if last.kind == 3 {
                    last.body.push_str(&text);
                    return;
                }
            }
            *work_seq += 1;
            push_block_rt(
                state,
                TranscriptBlock {
                    id: format!("msg_{}", *work_seq),
                    kind: 3,
                    title: String::new(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: text,
                    expanded: true,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
        }
        StreamUpdate::ToolCall {
            id,
            name,
            title,
            kind,
            status,
            command,
            locations,
            child_title,
        } => {
            let is_running = status == "pending" || status == "in_progress";
            let is_exec = kind == "execute"
                || name.eq_ignore_ascii_case("bash")
                || name.eq_ignore_ascii_case("shell");
            let is_edit = kind == "edit"
                || matches!(name.to_lowercase().as_str(), "edit" | "write" | "apply_patch");

            if is_exec {
                let cmd_label = if !command.is_empty() {
                    command.clone()
                } else {
                    title.clone()
                };
                push_block_rt(
                    state,
                    TranscriptBlock {
                        id: id.clone(),
                        kind: 4,
                        title: cmd_label.clone(),
                        subtitle: "running".to_string(),
                        file_path: String::new(),
                        body: String::new(),
                        expanded: false,
                        running: is_running,
                        failed: false,
                        diff_added: 0,
                        diff_removed: 0,
                        turn_id: tid,
                    },
                );
                state.terminal_entries.push(TerminalEntry {
                    id,
                    command: cmd_label,
                    output: String::new(),
                    status: "running".to_string(),
                    running: true,
                    failed: false,
                });
            } else if is_edit {
                for loc in &locations {
                    let rel = short_path(loc, &root);
                    state.snapshots.record_path_for_turn(&root, tid, &rel);
                }
                let target = locations
                    .first()
                    .map(|p| short_path(p, &root))
                    .unwrap_or_else(|| title.clone());
                let action = if name.eq_ignore_ascii_case("write") {
                    "Create"
                } else {
                    "Edit"
                };
                push_block_rt(
                    state,
                    TranscriptBlock {
                        id,
                        kind: 5,
                        title: format!("{action} {target}"),
                        subtitle: "running".to_string(),
                        file_path: target,
                        body: String::new(),
                        expanded: false,
                        running: is_running,
                        failed: false,
                        diff_added: 0,
                        diff_removed: 0,
                        turn_id: tid,
                    },
                );
            } else {
                let header = if let Some(ct) = child_title {
                    format!("Agent · {ct}")
                } else {
                    match kind.as_str() {
                        "read" => "Read".to_string(),
                        "search" => "Search".to_string(),
                        "websearch" => "Web search".to_string(),
                        "fetch" | "webfetch" => "Web fetch".to_string(),
                        "artifact" | "create_artifact" => "Artifact".to_string(),
                        "followups" | "suggest_followups" => "Follow-ups".to_string(),
                        "think" => "Subagent".to_string(),
                        _ => name.clone(),
                    }
                };
                let target = locations
                    .first()
                    .map(|p| short_path(p, &root))
                    .unwrap_or_else(|| title.clone());
                push_block_rt(
                    state,
                    TranscriptBlock {
                        id,
                        kind: 6,
                        title: header,
                        subtitle: target.clone(),
                        file_path: if kind == "read" { target } else { String::new() },
                        body: String::new(),
                        expanded: false,
                        running: is_running,
                        failed: false,
                        diff_added: 0,
                        diff_removed: 0,
                        turn_id: tid,
                    },
                );
            }
        }
        StreamUpdate::ToolCallUpdate {
            id,
            status,
            title,
            kind: _,
            command,
            output,
            error,
            diffs,
            locations,
            child_title,
        } => {
            let is_running = status == "pending" || status == "in_progress";
            let is_failed = status == "failed";
            let snap_turn = state
                .blocks
                .iter()
                .find(|b| b.id == id)
                .map(|b| b.turn_id)
                .unwrap_or(tid);
            for loc in &locations {
                let rel = short_path(loc, &root);
                state.snapshots.record_path_for_turn(&root, snap_turn, &rel);
            }
            for d in &diffs {
                let rel = short_path(&d.path, &root);
                state.snapshots.record_path_for_turn(&root, snap_turn, &rel);
            }

            if let Some(block) = state.blocks.iter_mut().find(|b| b.id == id) {
                block.running = is_running;
                block.failed = is_failed;
                if let Some(cmd) = &command {
                    if block.kind == 4 {
                        block.title = cmd.clone();
                    }
                } else if let Some(t) = &title {
                    if block.kind == 4 && !t.is_empty() {
                        block.title = t.clone();
                    }
                }

                if block.kind == 4 {
                    block.subtitle = if is_running {
                        "running".to_string()
                    } else if is_failed {
                        "failed".to_string()
                    } else {
                        "done".to_string()
                    };
                    if let Some(out) = &output {
                        block.body = out.clone();
                    } else if let Some(err) = &error {
                        block.body = err.clone();
                    }
                    if block.body.lines().count() > 24 {
                        let clipped: Vec<&str> = block.body.lines().take(24).collect();
                        block.body = format!("{}\n… (full output in Terminal tab)", clipped.join("\n"));
                    }
                } else if block.kind == 5 {
                    if let Some(d) = diffs.first() {
                        let rel = short_path(&d.path, &root);
                        if !rel.is_empty() {
                            block.file_path = rel;
                        }
                    } else if let Some(loc) = locations.first() {
                        let rel = short_path(loc, &root);
                        if !rel.is_empty() {
                            block.file_path = rel;
                        }
                    }
                    if !diffs.is_empty() {
                        let added: usize = diffs.iter().map(|d| d.added).sum();
                        let removed: usize = diffs.iter().map(|d| d.removed).sum();
                        block.diff_added = added as i32;
                        block.diff_removed = removed as i32;
                        block.subtitle = format!("+{added} -{removed}");
                        block.body = diffs
                            .iter()
                            .map(|d| d.preview.clone())
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        block.expanded = true;
                    } else if let Some(err) = &error {
                        block.body = err.clone();
                        block.subtitle = "failed".to_string();
                    } else if let Some(out) = &output {
                        let preview = out.lines().take(60).collect::<Vec<_>>().join("\n");
                        if !preview.trim().is_empty() {
                            block.body = preview;
                            block.expanded = true;
                        }
                        if !is_running {
                            block.subtitle = if is_failed { "failed".into() } else { "applied".into() };
                        }
                    } else if !is_running {
                        block.subtitle = if is_failed { "failed".into() } else { "applied".into() };
                    }
                } else {
                    if let Some(ct) = &child_title {
                        if !ct.is_empty() {
                            block.subtitle = ct.clone();
                            let line = format!("· {ct}");
                            if !block.body.lines().any(|l| l == line) {
                                if !block.body.is_empty() {
                                    block.body.push('\n');
                                }
                                block.body.push_str(&line);
                            }
                        }
                    }
                    if let Some(out) = &output {
                        let clipped = out.lines().take(30).collect::<Vec<_>>().join("\n");
                        if !clipped.is_empty() {
                            if !block.body.is_empty() && child_title.as_ref().is_some_and(|c| !c.is_empty()) {
                                block.body.push('\n');
                                block.body.push_str(&clipped);
                            } else {
                                block.body = clipped;
                            }
                        }
                    } else if let Some(err) = &error {
                        if block.body.is_empty() {
                            block.body = err.clone();
                        } else {
                            block.body.push('\n');
                            block.body.push_str(err);
                        }
                    }
                }
            }

            if let Some(term) = state.terminal_entries.iter_mut().find(|t| t.id == id) {
                term.running = is_running;
                term.failed = is_failed;
                if let Some(cmd) = command {
                    term.command = cmd;
                }
                term.status = if is_running {
                    "running".to_string()
                } else if is_failed {
                    "failed".to_string()
                } else {
                    "done".to_string()
                };
                if let Some(out) = output {
                    term.output = out;
                } else if let Some(err) = error {
                    term.output = err;
                }
            }
        }
    }
}
