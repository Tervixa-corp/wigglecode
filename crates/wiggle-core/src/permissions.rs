use crate::config::ApprovalMode;
use globset::Glob;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PermissionError {
    #[error("path escapes workspace root: {0}")]
    PathEscape(String),
    #[error("permission denied for tool '{tool}': {reason}")]
    Denied { tool: String, reason: String },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionEffect {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRule {
    pub tool_pattern: String,
    pub resource_pattern: String,
    pub effect: PermissionEffect,
}

#[derive(Debug, Clone)]
pub struct PermissionGate {
    workspace_root: PathBuf,
    mode: ApprovalMode,
    rules: Vec<PermissionRule>,
    shell_allowlist: Vec<String>,
}

impl PermissionGate {
    pub fn new(
        workspace_root: impl AsRef<Path>,
        mode: ApprovalMode,
        rules: Vec<PermissionRule>,
        shell_allowlist: Vec<String>,
    ) -> Self {
        let canonical = std::fs::canonicalize(workspace_root.as_ref())
            .unwrap_or_else(|_| workspace_root.as_ref().to_path_buf());
        Self {
            workspace_root: canonical,
            mode,
            rules,
            shell_allowlist,
        }
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Resolve a workspace-relative or absolute path and verify it stays strictly within `workspace_root`
    /// even across symlinks or non-existent target files.
    pub fn resolve_workspace_path(&self, raw: &str) -> Result<PathBuf, PermissionError> {
        let candidate = Path::new(raw);
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.workspace_root.join(candidate)
        };

        // Reject parent traversal before canonicalizing non-existent paths.
        let mut normalized = PathBuf::new();
        for comp in joined.components() {
            match comp {
                Component::ParentDir => {
                    if !normalized.pop() {
                        return Err(PermissionError::PathEscape(raw.to_string()));
                    }
                }
                Component::CurDir => {}
                other => normalized.push(other.as_os_str()),
            }
        }

        // Walk components via `symlink_metadata` so dangling symlinks cannot slip through.
        let mut cursor = normalized.clone();
        loop {
            match std::fs::symlink_metadata(&cursor) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    let canon = std::fs::canonicalize(&cursor)
                        .map_err(|_| PermissionError::PathEscape(raw.to_string()))?;
                    if !canon.starts_with(&self.workspace_root) {
                        return Err(PermissionError::PathEscape(raw.to_string()));
                    }
                    let suffix = normalized
                        .strip_prefix(&cursor)
                        .map_err(|_| PermissionError::PathEscape(raw.to_string()))?;
                    if suffix.as_os_str().is_empty() {
                        return Ok(canon);
                    }
                    let candidate_after_link = canon.join(suffix);
                    if let Ok(final_meta) = std::fs::symlink_metadata(&candidate_after_link) {
                        if final_meta.file_type().is_symlink() {
                            let final_canon = std::fs::canonicalize(&candidate_after_link)
                                .map_err(|_| PermissionError::PathEscape(raw.to_string()))?;
                            if !final_canon.starts_with(&self.workspace_root) {
                                return Err(PermissionError::PathEscape(raw.to_string()));
                            }
                            return Ok(final_canon);
                        }
                    }
                    return Ok(candidate_after_link);
                }
                Ok(_) => break,
                Err(_) => {
                    if !cursor.pop() {
                        return Err(PermissionError::PathEscape(raw.to_string()));
                    }
                }
            }
        }

        // Canonicalize the deepest existing ancestor (and verify no intermediate symlink escapes).
        let canon_ancestor = std::fs::canonicalize(&cursor)?;
        if !canon_ancestor.starts_with(&self.workspace_root) {
            return Err(PermissionError::PathEscape(raw.to_string()));
        }
        let suffix = normalized
            .strip_prefix(&cursor)
            .map_err(|_| PermissionError::PathEscape(raw.to_string()))?;
        Ok(canon_ancestor.join(suffix))
    }

    pub fn evaluate(&self, tool: &str, resource: &str) -> PermissionEffect {
        for rule in &self.rules {
            if wildcard_match(&rule.tool_pattern, tool)
                && wildcard_match(&rule.resource_pattern, resource)
            {
                return rule.effect;
            }
        }

        if tool == "bash" || tool == "shell" {
            let trimmed = resource.trim();
            if is_denied_shell_command(trimmed) {
                return PermissionEffect::Deny;
            }
            if matches!(self.mode, ApprovalMode::FullAuto) {
                return PermissionEffect::Allow;
            }
            if !has_shell_metacharacters(trimmed)
                && self
                    .shell_allowlist
                    .iter()
                    .any(|prefix| trimmed == prefix || trimmed.starts_with(&format!("{prefix} ")))
            {
                return PermissionEffect::Allow;
            }
            return PermissionEffect::Ask;
        }

        let is_read_only = matches!(
            tool,
            "read_file" | "glob" | "grep" | "list_dir" | "web_search" | "browser_inspect"
        );
        if is_read_only {
            return PermissionEffect::Allow;
        }

        match self.mode {
            ApprovalMode::FullAuto => PermissionEffect::Allow,
            ApprovalMode::AutoEdit => {
                if matches!(tool, "write_file" | "edit_file" | "multi_edit") {
                    PermissionEffect::Allow
                } else {
                    PermissionEffect::Ask
                }
            }
            ApprovalMode::Suggest => PermissionEffect::Ask,
        }
    }
}

fn has_shell_metacharacters(cmd: &str) -> bool {
    cmd.contains([';', '|', '`', '\n', '\r', '<', '>', '&', '\0']) || cmd.contains("$(")
}

fn is_denied_shell_command(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    let collapsed = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.contains(":(){")
        || collapsed.contains("mkfs.")
        || collapsed.contains("format c:")
        || collapsed.contains("diskpart")
    {
        return true;
    }
    if (collapsed.contains("remove-item") || collapsed.contains("ri "))
        && collapsed.contains("-recurse")
        && collapsed.contains("-force")
        && (collapsed.contains(" c:\\")
            || collapsed.contains(" c:/")
            || collapsed.contains("\"c:\\")
            || collapsed.contains("'c:\\")
            || collapsed.ends_with(" /"))
    {
        return true;
    }
    if collapsed.contains("rd /s /q c:\\")
        || collapsed.contains("rmdir /s /q c:\\")
        || collapsed.contains("del /f /s /q c:\\")
    {
        return true;
    }
    // Tokenize segments split on shell separators so `echo ok && rm -fr /` is caught too.
    for seg in collapsed.split([';', '|', '&', '\n', '\r']) {
        let toks: Vec<&str> = seg.split_whitespace().collect();
        if let Some(pos) = toks.iter().position(|t| *t == "rm" || *t == "/bin/rm") {
            let args = &toks[pos + 1..];
            let mut has_r = false;
            let mut has_f = false;
            let mut root_target = false;
            for tok in args {
                if *tok == "--recursive" {
                    has_r = true;
                } else if *tok == "--force" {
                    has_f = true;
                } else if tok.starts_with('-') && !tok.starts_with("--") {
                    if tok.contains('r') {
                        has_r = true;
                    }
                    if tok.contains('f') {
                        has_f = true;
                    }
                } else if matches!(
                    tok.trim_matches(['"', '\'']),
                    "/" | "/*" | "~" | "~/" | "$home" | "${home}" | "c:\\" | "c:/"
                ) {
                    root_target = true;
                }
            }
            if has_r && has_f && root_target {
                return true;
            }
        }
    }
    false
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    Glob::new(pattern)
        .map(|g| g.compile_matcher().is_match(text))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_path_escape() {
        let tmp = std::env::temp_dir().join("wiggle_perm_test");
        let _ = std::fs::create_dir_all(&tmp);
        let gate = PermissionGate::new(&tmp, ApprovalMode::Suggest, vec![], vec![]);
        assert!(gate.resolve_workspace_path("../../etc/passwd").is_err());
        assert!(gate.resolve_workspace_path("inside/new.txt").is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn enforces_approval_modes() {
        let gate = PermissionGate::new(".", ApprovalMode::AutoEdit, vec![], vec!["cargo test".into()]);
        assert_eq!(gate.evaluate("read_file", "Cargo.toml"), PermissionEffect::Allow);
        assert_eq!(gate.evaluate("edit_file", "src/lib.rs"), PermissionEffect::Allow);
        assert_eq!(gate.evaluate("bash", "cargo test --workspace"), PermissionEffect::Allow);
        assert_eq!(gate.evaluate("bash", "curl https://evil.example"), PermissionEffect::Ask);
        assert_eq!(gate.evaluate("bash", "cargo test && curl https://evil.example"), PermissionEffect::Ask);
        assert_eq!(gate.evaluate("bash", "cargo test; rm -fr /"), PermissionEffect::Deny);
        assert_eq!(gate.evaluate("bash", "rm -rf /*"), PermissionEffect::Deny);
        assert_eq!(gate.evaluate("bash", "Remove-Item -Recurse -Force C:\\"), PermissionEffect::Deny);
        assert_eq!(gate.evaluate("web_fetch", "https://example.com"), PermissionEffect::Ask);
    }
}
