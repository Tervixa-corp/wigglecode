use crate::providers::ToolDefinition;
use crate::tools::{ToolContext, ToolExecutionResult};
use globset::Glob;
use regex::RegexBuilder;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use walkdir::WalkDir;

const MAX_READ_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_READ_LINES: usize = 2000;
const MAX_READ_OUTPUT_CHARS: usize = 100_000;
const MAX_GLOB_RESULTS: usize = 1000;
const MAX_GLOB_ENTRIES: usize = 50_000;
const MAX_GREP_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_GREP_FILES: usize = 20_000;
const MAX_GREP_HITS: usize = 100;
const MAX_REGEX_SIZE: usize = 2 * 1024 * 1024;

pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "read_file".into(),
            description: "Read a text file from the workspace.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer" },
                    "limit": { "type": "integer" }
                },
                "required": ["path"]
            }),
        },
        ToolDefinition {
            name: "write_file".into(),
            description: "Create or overwrite a workspace file with automatic /undo snapshot.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        },
        ToolDefinition {
            name: "edit_file".into(),
            description: "Replace an exact string match in a workspace file.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        },
        ToolDefinition {
            name: "multi_edit".into(),
            description: "Apply multiple exact edits sequentially to a workspace file.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "old_text": { "type": "string" },
                                "new_text": { "type": "string" }
                            },
                            "required": ["old_text", "new_text"]
                        }
                    }
                },
                "required": ["path", "edits"]
            }),
        },
        ToolDefinition {
            name: "glob".into(),
            description: "Find workspace files matching a glob pattern.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "pattern": { "type": "string" } },
                "required": ["pattern"]
            }),
        },
        ToolDefinition {
            name: "grep".into(),
            description: "Search file contents in the workspace using regex.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["pattern"]
            }),
        },
        ToolDefinition {
            name: "list_dir".into(),
            description: "List files and directories inside a workspace folder.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } }
            }),
        },
    ]
}

pub async fn execute(
    ctx: &ToolContext,
    name: &str,
    args: &serde_json::Value,
) -> ToolExecutionResult {
    match name {
        "read_file" => {
            let rel = args["path"].as_str().unwrap_or_default();
            let resolved = match ctx.permissions.resolve_workspace_path(rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            let meta = match std::fs::metadata(&resolved) {
                Ok(m) => m,
                Err(e) => return err(format!("Failed to stat {rel}: {e}")),
            };
            if meta.len() > MAX_READ_FILE_BYTES {
                return err(format!(
                    "File {rel} exceeds maximum read size ({} bytes > {MAX_READ_FILE_BYTES} bytes)",
                    meta.len()
                ));
            }
            match std::fs::read_to_string(&resolved) {
                Ok(text) => {
                    let offset = args["offset"].as_u64().unwrap_or(1).saturating_sub(1) as usize;
                    let limit = (args["limit"].as_u64().unwrap_or(500) as usize).min(MAX_READ_LINES);
                    let mut slice = text
                        .lines()
                        .skip(offset)
                        .take(limit)
                        .collect::<Vec<_>>()
                        .join("\n");
                    if slice.chars().count() > MAX_READ_OUTPUT_CHARS {
                        slice = slice.chars().take(MAX_READ_OUTPUT_CHARS).collect();
                        slice.push_str("\n[truncated]");
                    }
                    ok(slice, vec![])
                }
                Err(e) => err(format!("Failed to read {rel}: {e}")),
            }
        }
        "write_file" => {
            let rel = args["path"].as_str().unwrap_or_default();
            let content = args["content"].as_str().unwrap_or_default();
            let resolved = match ctx.permissions.resolve_workspace_path(rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            let lease_key = resolved.to_string_lossy().to_string();
            if let Err(e) = ctx.coordinator.acquire(&lease_key, &ctx.agent_id).await {
                return err(e);
            }
            let out = (|| {
                let before = std::fs::read(&resolved).ok();
                if let Some(parent) = resolved.parent() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        return err(format!("Failed creating parent directory for {rel}: {e}"));
                    }
                }
                if let Err(e) = std::fs::write(&resolved, content.as_bytes()) {
                    return err(format!("Failed to write {rel}: {e}"));
                }
                let snap_rel = snapshot_rel_path(ctx.permissions.workspace_root(), &resolved, rel);
                let mut map = BTreeMap::new();
                map.insert(snap_rel.clone(), before);
                if let Err(e) = ctx
                    .snapshots
                    .record_mutation(format!("write_file {snap_rel}"), &map)
                {
                    return err(format!(
                        "Wrote {rel} ({} bytes), but failed to record undo snapshot: {e}",
                        content.len()
                    ));
                }
                ok(
                    format!("Wrote {} bytes to {rel}", content.len()),
                    vec![snap_rel],
                )
            })();
            ctx.coordinator.release(&lease_key, &ctx.agent_id).await;
            out
        }
        "edit_file" => {
            let rel = args["path"].as_str().unwrap_or_default();
            let old_text = args["old_text"].as_str().unwrap_or_default();
            let new_text = args["new_text"].as_str().unwrap_or_default();
            if old_text.is_empty() {
                return err("edit_file requires non-empty old_text".into());
            }
            let resolved = match ctx.permissions.resolve_workspace_path(rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            let lease_key = resolved.to_string_lossy().to_string();
            if let Err(e) = ctx.coordinator.acquire(&lease_key, &ctx.agent_id).await {
                return err(e);
            }
            let out = match std::fs::read_to_string(&resolved) {
                Ok(current) => {
                    let count = current.matches(old_text).count();
                    if count != 1 {
                        err(format!("edit_file expected 1 match in {rel}, found {count}"))
                    } else {
                        let before = Some(current.as_bytes().to_vec());
                        let updated = current.replacen(old_text, new_text, 1);
                        match std::fs::write(&resolved, updated.as_bytes()) {
                            Ok(()) => {
                                let snap_rel = snapshot_rel_path(
                                    ctx.permissions.workspace_root(),
                                    &resolved,
                                    rel,
                                );
                                let mut map = BTreeMap::new();
                                map.insert(snap_rel.clone(), before);
                                if let Err(e) = ctx
                                    .snapshots
                                    .record_mutation(format!("edit_file {snap_rel}"), &map)
                                {
                                    err(format!(
                                        "Updated {rel}, but failed to record undo snapshot: {e}"
                                    ))
                                } else {
                                    ok(format!("Updated {rel}"), vec![snap_rel])
                                }
                            }
                            Err(e) => err(format!("Failed writing {rel}: {e}")),
                        }
                    }
                }
                Err(e) => err(format!("Failed reading {rel}: {e}")),
            };
            ctx.coordinator.release(&lease_key, &ctx.agent_id).await;
            out
        }
        "multi_edit" => {
            let rel = args["path"].as_str().unwrap_or_default();
            let Some(edits) = args["edits"].as_array() else {
                return err("multi_edit requires 'edits' array".into());
            };
            if edits.is_empty() {
                return err("multi_edit requires at least one edit".into());
            }
            for item in edits {
                if item["old_text"].as_str().unwrap_or_default().is_empty() {
                    return err("multi_edit requires non-empty old_text in every edit".into());
                }
            }
            let resolved = match ctx.permissions.resolve_workspace_path(rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            let lease_key = resolved.to_string_lossy().to_string();
            if let Err(e) = ctx.coordinator.acquire(&lease_key, &ctx.agent_id).await {
                return err(e);
            }
            let out = (|| match std::fs::read_to_string(&resolved) {
                Ok(mut current) => {
                    let before = Some(current.as_bytes().to_vec());
                    for item in edits {
                        let old_t = item["old_text"].as_str().unwrap_or_default();
                        let new_t = item["new_text"].as_str().unwrap_or_default();
                        if current.matches(old_t).count() != 1 {
                            return err(format!("Edit hunk failed uniqueness check in {rel}"));
                        }
                        current = current.replacen(old_t, new_t, 1);
                    }
                    match std::fs::write(&resolved, current.as_bytes()) {
                        Ok(()) => {
                            let snap_rel = snapshot_rel_path(
                                ctx.permissions.workspace_root(),
                                &resolved,
                                rel,
                            );
                            let mut map = BTreeMap::new();
                            map.insert(snap_rel.clone(), before);
                            if let Err(e) = ctx
                                .snapshots
                                .record_mutation(format!("multi_edit {snap_rel}"), &map)
                            {
                                err(format!(
                                    "Applied {} edits to {rel}, but failed to record undo snapshot: {e}",
                                    edits.len()
                                ))
                            } else {
                                ok(format!("Applied {} edits to {rel}", edits.len()), vec![snap_rel])
                            }
                        }
                        Err(e) => err(format!("Failed writing {rel}: {e}")),
                    }
                }
                Err(e) => err(format!("Failed reading {rel}: {e}")),
            })();
            ctx.coordinator.release(&lease_key, &ctx.agent_id).await;
            out
        }
        "glob" => {
            let pattern = args["pattern"].as_str().unwrap_or("*");
            let matcher = match Glob::new(pattern) {
                Ok(g) => g.compile_matcher(),
                Err(e) => return err(format!("Invalid glob: {e}")),
            };
            let root = ctx.permissions.workspace_root();
            let mut matches = Vec::new();
            let mut truncated = false;
            for (seen, entry) in WalkDir::new(root)
                .into_iter()
                .filter_entry(|e| !is_ignored(e.file_name().to_str().unwrap_or("")))
                .flatten()
                .enumerate()
            {
                if seen >= MAX_GLOB_ENTRIES {
                    truncated = true;
                    break;
                }
                if entry.file_type().is_file() {
                    if let Ok(rel) = entry.path().strip_prefix(root) {
                        if matcher.is_match(rel) {
                            matches.push(rel.to_string_lossy().to_string());
                            if matches.len() >= MAX_GLOB_RESULTS {
                                truncated = true;
                                break;
                            }
                        }
                    }
                }
            }
            matches.sort();
            if truncated {
                matches.push("[results truncated]".to_string());
            }
            ok(matches.join("\n"), vec![])
        }
        "grep" => {
            let pattern = args["pattern"].as_str().unwrap_or_default();
            let re = match RegexBuilder::new(pattern)
                .size_limit(MAX_REGEX_SIZE)
                .dfa_size_limit(MAX_REGEX_SIZE)
                .build()
            {
                Ok(r) => r,
                Err(e) => return err(format!("Invalid regex: {e}")),
            };
            let base_rel = args["path"].as_str().unwrap_or(".");
            let base = match ctx.permissions.resolve_workspace_path(base_rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            let root = ctx.permissions.workspace_root();
            let mut hits = Vec::new();
            let mut scanned_files = 0usize;
            for entry in WalkDir::new(&base)
                .into_iter()
                .filter_entry(|e| !is_ignored(e.file_name().to_str().unwrap_or("")))
                .flatten()
            {
                if entry.file_type().is_file() {
                    scanned_files += 1;
                    if scanned_files > MAX_GREP_FILES {
                        hits.push("[scan limit reached]".to_string());
                        break;
                    }
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    if meta.len() > MAX_GREP_FILE_BYTES {
                        continue;
                    }
                    if let Ok(text) = std::fs::read_to_string(entry.path()) {
                        let rel = entry
                            .path()
                            .strip_prefix(root)
                            .unwrap_or(entry.path())
                            .to_string_lossy()
                            .to_string();
                        for (idx, line) in text.lines().enumerate() {
                            if re.is_match(line) {
                                hits.push(format!("{}:{}: {}", rel, idx + 1, line.trim()));
                                if hits.len() >= MAX_GREP_HITS {
                                    return ok(hits.join("\n"), vec![]);
                                }
                            }
                        }
                    }
                }
            }
            ok(hits.join("\n"), vec![])
        }
        "list_dir" => {
            let rel = args["path"].as_str().unwrap_or(".");
            let resolved = match ctx.permissions.resolve_workspace_path(rel) {
                Ok(p) => p,
                Err(e) => return err(e.to_string()),
            };
            match std::fs::read_dir(&resolved) {
                Ok(entries) => {
                    let mut list = Vec::new();
                    for item in entries.flatten() {
                        let name = item.file_name().to_string_lossy().to_string();
                        if is_ignored(&name) {
                            continue;
                        }
                        let suffix = if item.path().is_dir() { "/" } else { "" };
                        list.push(format!("{name}{suffix}"));
                    }
                    list.sort();
                    ok(list.join("\n"), vec![])
                }
                Err(e) => err(format!("Failed to list {rel}: {e}")),
            }
        }
        _ => err(format!("Unsupported fs tool: {name}")),
    }
}

fn snapshot_rel_path(root: &Path, resolved: &Path, fallback: &str) -> String {
    resolved
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| fallback.to_string())
}

fn is_ignored(name: &str) -> bool {
    matches!(name, ".git" | "node_modules" | "target" | ".wiggle")
}

fn ok(output: String, changed_files: Vec<String>) -> ToolExecutionResult {
    ToolExecutionResult {
        ok: true,
        output,
        changed_files,
    }
}

fn err(output: String) -> ToolExecutionResult {
    ToolExecutionResult {
        ok: false,
        output,
        changed_files: vec![],
    }
}
