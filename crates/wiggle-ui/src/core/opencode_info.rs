//! Wiggle-owned engine environment discovery: authenticated providers, MCP servers,
//! and Agent Skills (`SKILL.md`). Never exposes secrets or raw API keys.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone)]
pub struct ProviderInfo {
    pub name: String,
    pub account: String,
    pub status: String,
    pub stored: bool,
}

#[derive(Debug, Clone)]
pub struct McpServerInfo {
    pub name: String,
    pub transport: String,
    pub target: String,
    pub status: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct SkillInfo {
    pub name: String,
    pub scope: String,
    pub description: String,
    pub path: String,
    pub prompt_body: String,
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn hidden_cmd(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn engine_cmd(bin: &Path) -> Command {
    let mut cmd = hidden_cmd(bin);
    let s = super::settings::Settings::load();
    super::engine_env::apply_engine_env(&mut cmd, s.auto_compact, s.auto_compact_threshold);
    cmd
}

/// Query `auth list` under Wiggle's isolated engine environment without secrets.
pub fn list_providers(engine_bin: &Path) -> Vec<ProviderInfo> {
    let Ok(out) = engine_cmd(engine_bin).args(["auth", "list"]).output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut list = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Columns separated by 2+ spaces: Provider  Account  Status
        let cols: Vec<&str> = trimmed
            .split("  ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if cols.is_empty() {
            continue;
        }
        let name = if cols[0].eq_ignore_ascii_case("opencode") {
            "Built-in".to_string()
        } else {
            cols[0].to_string()
        };
        let account = cols.get(1).copied().unwrap_or("default").to_string();
        let status = cols.last().copied().unwrap_or("stored").to_string();
        let stored = status.eq_ignore_ascii_case("stored") || status.eq_ignore_ascii_case("environment");
        list.push(ProviderInfo {
            name,
            account,
            status,
            stored,
        });
    }
    list
}

/// Switch the active saved account for a provider or trigger `opencode auth import` for an API key.
pub fn save_provider_api_key(engine_bin: &Path, provider_id: &str, api_key: &str) -> Result<String, String> {
    let prov = provider_id.trim();
    let key = api_key.trim();
    if prov.is_empty() || key.is_empty() {
        return Err("Provider ID and API key are required".to_string());
    }
    let payload = serde_json::json!({
        prov: {
            "type": "api",
            "key": key
        }
    });
    let json_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let mut cmd = engine_cmd(engine_bin);
    cmd.args(["auth", "import"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(&json_bytes);
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(format!("Saved API key for {prov}"))
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !err.is_empty() { err } else if !out.is_empty() { out } else { "Failed to save provider key".into() })
    }
}

/// Launch interactive `auth login` in a visible Windows console using Wiggle's isolated config/data dirs.
pub fn launch_auth_login_terminal(engine_bin: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let mut cmd = Command::new(engine_bin);
        let s = super::settings::Settings::load();
        super::engine_env::apply_engine_env(&mut cmd, s.auto_compact, s.auto_compact_threshold);
        let _ = cmd
            .args(["auth", "login"])
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = engine_bin;
    }
}

/// Strip `//` line comments cleanly outside quoted JSON strings (for `.jsonc` parsing).
pub fn strip_jsonc_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for next in chars.by_ref() {
                if next == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn opencode_config_path() -> Option<PathBuf> {
    let p = super::engine_env::engine_config_path();
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

/// Discover Wiggle built-in MCP server + servers configured in `~/.wiggle/engine/config/opencode.json`.
pub fn list_mcp_servers(engine_bin: &Path) -> Vec<McpServerInfo> {
    let mut statuses: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(out) = engine_cmd(engine_bin).args(["mcp", "list"]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let trimmed = line.trim().trim_start_matches(['○', '●', '✓', '✗', '-', '*']).trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            if let (Some(name), Some(st)) = (parts.next(), parts.next()) {
                statuses.insert(name.to_string(), st.to_string());
            }
        }
    }

    let mut result = vec![McpServerInfo {
        name: "wiggle".to_string(),
        transport: "built-in stdio".to_string(),
        target: "In-app Browser, ConPTY Terminal, Memory, Skills & Workbench UI".to_string(),
        status: "connected".to_string(),
        enabled: true,
    }];
    if let Some(cfg_path) = opencode_config_path() {
        if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
            let clean = strip_jsonc_comments(&raw);
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean) {
                let servers = val
                    .pointer("/mcp/servers")
                    .or_else(|| val.get("mcp"))
                    .and_then(|v| v.as_object());
                if let Some(obj) = servers {
                    for (name, spec) in obj {
                        if !spec.is_object() {
                            continue;
                        }
                        let transport = spec
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("local")
                            .to_string();
                        let target = if let Some(url) = spec.get("url").and_then(|v| v.as_str()) {
                            url.to_string()
                        } else if let Some(arr) = spec.get("command").and_then(|v| v.as_array()) {
                            arr.iter()
                                .filter_map(|x| x.as_str())
                                .collect::<Vec<_>>()
                                .join(" ")
                        } else {
                            "configured".to_string()
                        };
                        let enabled = spec.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                        let status = statuses
                            .get(name)
                            .cloned()
                            .unwrap_or_else(|| if enabled { "configured".into() } else { "disabled".into() });
                        result.push(McpServerInfo {
                            name: name.clone(),
                            transport,
                            target,
                            status,
                            enabled,
                        });
                    }
                }
            }
        }
    }
    for (name, status) in statuses {
        if !result.iter().any(|r| r.name == name) {
            result.push(McpServerInfo {
                name,
                transport: "mcp".into(),
                target: "Built-in MCP".into(),
                status,
                enabled: true,
            });
        }
    }
    result
}

/// Run `opencode mcp add` or update local JSON config supporting both `"remote"` URLs and `"local"` stdio commands.
pub fn add_remote_mcp_server(name: &str, url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let transport = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        "remote"
    } else {
        "local"
    };
    add_mcp_server_entry(name, transport, trimmed)
}

fn split_cmd_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn apply_mcp_servers_edit<F>(root: &mut serde_json::Value, f: F) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<(), String>,
{
    let mcp_obj = root
        .as_object_mut()
        .ok_or("Invalid engine config JSON")?
        .entry("mcp")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or("Invalid mcp section")?;
    let has_direct_servers = mcp_obj
        .values()
        .any(|v| v.is_object() && (v.get("command").is_some() || v.get("url").is_some()));
    if mcp_obj.contains_key("servers") || !has_direct_servers {
        let servers = mcp_obj
            .entry("servers")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or("Invalid mcp.servers section")?;
        f(servers)
    } else {
        f(mcp_obj)
    }
}

fn edit_mcp_servers_json<F>(f: F) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<(), String>,
{
    super::engine_env::ensure_engine_layout()?;
    let path = super::engine_env::engine_config_path();
    let mut root = if path.exists() {
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let clean = strip_jsonc_comments(&raw);
        if clean.trim().is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_str::<serde_json::Value>(&clean)
                .map_err(|e| format!("refusing to overwrite unparseable {}: {e}", path.display()))?
        }
    } else {
        serde_json::json!({})
    };

    apply_mcp_servers_edit(&mut root, f)?;
    let body = serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())?;
    std::fs::write(&path, body).map_err(|e| e.to_string())
}

/// Resolve bundled engine binary path and reported CLI version cleanly.
pub fn opencode_diagnostic_summary(engine_bin: &Path) -> (String, String) {
    let path_str = engine_bin.display().to_string();
    let ver = engine_cmd(engine_bin)
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unavailable".to_string());
    (path_str, ver)
}

pub fn add_mcp_server_entry(name: &str, transport: &str, target: &str) -> Result<String, String> {
    let clean_name = name.trim();
    let clean_target = target.trim();
    if clean_name.is_empty() || clean_target.is_empty() {
        return Err("Server name and URL or command are required".into());
    }
    let spec = if transport == "local" {
        let tokens = split_cmd_tokens(clean_target);
        if tokens.is_empty() {
            return Err("Local MCP stdio command cannot be empty".into());
        }
        serde_json::json!({
            "type": "local",
            "command": tokens,
            "enabled": true
        })
    } else {
        serde_json::json!({
            "type": "remote",
            "url": clean_target,
            "enabled": true
        })
    };
    edit_mcp_servers_json(|servers| {
        servers.insert(clean_name.to_string(), spec);
        Ok(())
    })?;
    Ok(format!("Added {transport} MCP server {clean_name}"))
}

pub fn toggle_mcp_server(name: &str, enabled: bool) -> Result<String, String> {
    let clean = name.trim();
    edit_mcp_servers_json(|servers| {
        let Some(entry) = servers.get_mut(clean).and_then(|v| v.as_object_mut()) else {
            return Err(format!("MCP server {clean} not found in config"));
        };
        entry.insert("enabled".into(), serde_json::Value::Bool(enabled));
        Ok(())
    })?;
    Ok(format!(
        "MCP server {clean} {}",
        if enabled { "enabled" } else { "disabled" }
    ))
}

pub fn remove_mcp_server(name: &str) -> Result<String, String> {
    let clean = name.trim();
    edit_mcp_servers_json(|servers| {
        if servers.remove(clean).is_none() {
            return Err(format!("MCP server {clean} not found in config"));
        }
        Ok(())
    })?;
    Ok(format!("Removed MCP server {clean}"))
}

pub fn npx_available() -> bool {
    #[cfg(windows)]
    {
        if std::path::Path::new(r"C:\Program Files\nodejs\npx.cmd").exists() {
            return true;
        }
        hidden_cmd(Path::new("where.exe"))
            .arg("npx.cmd")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        hidden_cmd(Path::new("which"))
            .arg("npx")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

pub fn configure_ai_browser_mcp(kind: &str) -> Result<String, String> {
    let npx_bin = if cfg!(windows) { "npx.cmd" } else { "npx" };
    let (name, pkg) = match kind.trim().to_ascii_lowercase().as_str() {
        "chrome-devtools" | "devtools" => ("chrome-devtools", "chrome-devtools-mcp@latest"),
        _ => ("ai-browser", "@playwright/mcp@latest"),
    };
    let spec = serde_json::json!({
        "type": "local",
        "command": [npx_bin, "-y", pkg],
        "enabled": true
    });
    edit_mcp_servers_json(|servers| {
        servers.insert(name.to_string(), spec);
        Ok(())
    })?;
    Ok(format!("Configured {name} ({pkg})"))
}

pub fn ensure_default_ai_browser_mcp() {
    // Wiggle ships with its built-in `wiggle` MCP server (`wiggle_browser_*`,
    // `wiggle_terminal_*`, `wiggle_memory_*`, `wiggle_skill*`, `wiggle_ui_open`),
    // so we ensure Wiggle's isolated engine config layout here without writing
    // external `@playwright/mcp` entries into `~/.config/opencode`.
    let _ = super::engine_env::ensure_engine_layout();
}

fn parse_skill_md(path: &Path, scope: &str) -> Option<SkillInfo> {
    let raw = std::fs::read_to_string(path).ok()?;
    let fallback_name = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "skill".to_string());
    let mut name = fallback_name.clone();
    let mut description = String::new();
    let mut body = raw.as_str();

    if let Some(after_start) = raw.strip_prefix("---") {
        if let Some(end_idx) = after_start.find("\n---") {
            let fm = &after_start[..end_idx];
            body = &after_start[end_idx + 4..];
            for line in fm.lines() {
                let t = line.trim();
                if let Some(val) = t.strip_prefix("name:") {
                    let clean = val.trim().trim_matches('"').trim_matches('\'');
                    if !clean.is_empty() {
                        name = clean.to_string();
                    }
                } else if let Some(val) = t.strip_prefix("description:") {
                    description = val.trim().trim_matches('"').trim_matches('\'').to_string();
                }
            }
        }
    }
    if description.is_empty() {
        description = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .unwrap_or("Agent skill")
            .to_string();
    }
    Some(SkillInfo {
        name,
        scope: scope.to_string(),
        description,
        path: path.display().to_string(),
        prompt_body: body.trim().to_string(),
    })
}

/// Discover Agent Skills strictly across Wiggle workspace, global `~/.wiggle/skills` / `~/.agents/skills`, and bundled skills.
pub fn discover_skills(workspace: &Path) -> Vec<SkillInfo> {
    let home = home_dir();
    let mut roots: Vec<(PathBuf, &str)> = vec![
        (workspace.join(".wiggle").join("skills"), "Workspace"),
        (workspace.join(".agents").join("skills"), "Workspace"),
        (workspace.join(".claude").join("skills"), "Workspace"),
        (super::engine_env::user_skills_dir(), "Global"),
        (home.join(".agents").join("skills"), "Global"),
        (workspace.join("bundled-skills"), "Bundled"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push((dir.join("bundled-skills"), "Bundled"));
        }
    }
    let mut seen = BTreeMap::new();
    for (dir, scope) in roots {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let skill_file = entry.path().join("SKILL.md");
            if skill_file.is_file() {
                if let Some(info) = parse_skill_md(&skill_file, scope) {
                    seen.entry(info.name.to_lowercase()).or_insert(info);
                }
            }
        }
    }
    seen.into_values().take(120).collect()
}

/// Insert or update top-level `"compaction": { "auto": ..., "buffer": "20%" }` in an
/// `opencode.jsonc` / `opencode.json` file while preserving comments and formatting.
pub fn upsert_jsonc_compaction(raw: &str, auto: bool, buffer_pct: i64) -> String {
    let pct = buffer_pct.clamp(5, 50);
    let block = format!(
        "  \"compaction\": {{\n    \"auto\": {auto},\n    \"buffer\": \"{pct}%\"\n  }}"
    );
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return format!("{{\n{block}\n}}\n");
    }

    // Check if there is already a top-level "compaction" key outside comments/strings.
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;
    let mut root_open: Option<usize> = None;
    let mut found_span: Option<(usize, usize)> = None;

    while i < bytes.len() {
        let ch = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if ch == b'\\' {
                escape = true;
            } else if ch == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if ch == b'"' {
            if depth == 1 && raw[i..].starts_with("\"compaction\"") {
                let mut k = i + "\"compaction\"".len();
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b':' {
                    k += 1;
                    while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < bytes.len() && bytes[k] == b'{' {
                        let line_start = raw[..i].rfind('\n').map(|p| p + 1).unwrap_or(0);
                        let mut obj_depth = 0i32;
                        let mut s2 = false;
                        let mut e2 = false;
                        let mut j = k;
                        while j < bytes.len() {
                            let c2 = bytes[j];
                            if s2 {
                                if e2 {
                                    e2 = false;
                                } else if c2 == b'\\' {
                                    e2 = true;
                                } else if c2 == b'"' {
                                    s2 = false;
                                }
                            } else if c2 == b'"' {
                                s2 = true;
                            } else if c2 == b'{' {
                                obj_depth += 1;
                            } else if c2 == b'}' {
                                obj_depth -= 1;
                                if obj_depth == 0 {
                                    found_span = Some((line_start, j + 1));
                                    break;
                                }
                            }
                            j += 1;
                        }
                        if found_span.is_some() {
                            break;
                        }
                    }
                }
            }
            in_str = true;
            i += 1;
            continue;
        }
        if ch == b'{' {
            depth += 1;
            if depth == 1 && root_open.is_none() {
                root_open = Some(i);
            }
        } else if ch == b'}' {
            depth -= 1;
        }
        i += 1;
    }

    if let Some((start, end)) = found_span {
        let mut out = String::with_capacity(raw.len() + 64);
        out.push_str(&raw[..start]);
        out.push_str(&block);
        out.push_str(&raw[end..]);
        return out;
    }

    if let Some(open_idx) = root_open {
        let after = raw[open_idx + 1..].trim();
        let needs_comma = !after.starts_with('}') && !after.is_empty();
        let insert_str = if needs_comma {
            format!("\n{block},")
        } else {
            format!("\n{block}\n")
        };
        let mut out = String::with_capacity(raw.len() + insert_str.len());
        out.push_str(&raw[..=open_idx]);
        out.push_str(&insert_str);
        out.push_str(&raw[open_idx + 1..]);
        return out;
    }

    format!("{{\n{block}\n}}\n")
}

/// Syncs early compaction settings (`compaction.auto` + `compaction.buffer` percent) to
/// Wiggle's isolated engine config (`~/.wiggle/engine/config/opencode.json`), never touching `~/.config/opencode`.
pub fn sync_opencode_compaction_config(auto: bool, threshold_pct: i64) -> Result<String, String> {
    let threshold = threshold_pct.clamp(50, 95);
    let buffer_pct = (100 - threshold).clamp(5, 50);
    super::engine_env::ensure_engine_layout()?;
    let path = super::engine_env::engine_config_path();
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let updated = upsert_jsonc_compaction(&existing, auto, buffer_pct);
    if updated != existing {
        std::fs::write(&path, updated).map_err(|e| e.to_string())?;
    }
    Ok(format!("compaction buffer={buffer_pct}% (threshold={threshold}%)"))
}

/// Create or update a workspace skill at `<workspace>/.wiggle/skills/<slug>/SKILL.md`.
pub fn create_workspace_skill(
    workspace: &Path,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<PathBuf, String> {
    let slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if slug.is_empty() {
        return Err("Skill name must contain letters or digits".into());
    }
    let dir = workspace.join(".wiggle").join("skills").join(&slug);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("SKILL.md");
    let content = format!(
        "---\nname: {slug}\ndescription: {}\n---\n\n{}\n",
        description.trim(),
        instructions.trim()
    );
    std::fs::write(&file, content).map_err(|e| e.to_string())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_jsonc_line_comments_preserving_urls() {
        let src = r#"{
          // top comment
          "url": "https://example.com//path",
          "enabled": true // inline
        }"#;
        let cleaned = strip_jsonc_comments(src);
        let parsed: serde_json::Value = serde_json::from_str(&cleaned).expect("valid json");
        assert_eq!(parsed["url"], "https://example.com//path");
        assert_eq!(parsed["enabled"], true);
    }

    #[test]
    fn upserts_compaction_preserving_jsonc_comments() {
        let raw = "{\n  // existing comment\n  \"$schema\": \"https://opencode.ai/config.json\",\n  \"model\": \"opencode/big-pickle\"\n}\n";
        let updated = upsert_jsonc_compaction(raw, true, 20);
        assert!(updated.contains("// existing comment"));
        let cleaned = strip_jsonc_comments(&updated);
        let parsed: serde_json::Value = serde_json::from_str(&cleaned).expect("valid json");
        assert_eq!(parsed["compaction"]["auto"], true);
        assert_eq!(parsed["compaction"]["buffer"], "20%");
        assert_eq!(parsed["model"], "opencode/big-pickle");

        // Updating an existing block replaces it cleanly without duplicating.
        let again = upsert_jsonc_compaction(&updated, true, 25);
        assert_eq!(again.matches("\"compaction\"").count(), 1);
        let parsed2: serde_json::Value =
            serde_json::from_str(&strip_jsonc_comments(&again)).expect("valid json 2");
        assert_eq!(parsed2["compaction"]["buffer"], "25%");
    }

    #[test]
    fn splits_local_mcp_commands_preserving_quotes() {
        assert_eq!(
            split_cmd_tokens("npx -y \"@modelcontextprotocol/server-fs\" C:\\ws"),
            vec!["npx", "-y", "@modelcontextprotocol/server-fs", "C:\\ws"]
        );
    }

    #[test]
    fn mcp_toggle_and_remove_work_on_nested_and_direct_layouts() {
        let mut nested = serde_json::json!({
            "mcp": { "servers": { "fs": { "type": "local", "command": ["npx"], "enabled": true } } }
        });
        apply_mcp_servers_edit(&mut nested, |servers| {
            servers["fs"].as_object_mut().unwrap().insert("enabled".into(), serde_json::json!(false));
            Ok(())
        }).unwrap();
        assert_eq!(nested["mcp"]["servers"]["fs"]["enabled"], false);
        apply_mcp_servers_edit(&mut nested, |servers| {
            servers.remove("fs");
            Ok(())
        }).unwrap();
        assert!(nested["mcp"]["servers"]["fs"].is_null());

        let mut direct = serde_json::json!({
            "mcp": { "github": { "type": "remote", "url": "https://example.com/mcp", "enabled": true } }
        });
        apply_mcp_servers_edit(&mut direct, |servers| {
            servers["github"].as_object_mut().unwrap().insert("enabled".into(), serde_json::json!(false));
            Ok(())
        }).unwrap();
        assert_eq!(direct["mcp"]["github"]["enabled"], false);
    }
}
