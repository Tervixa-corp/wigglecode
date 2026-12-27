//! Strict Wiggle-owned runtime isolation, Tervixa Wiggle system identity,
//! and ACP/MCP configuration builder for the bundled engine.
//!
//! Keeps all engine configuration, SQLite history, instructions, cache, and
//! XDG paths inside `%USERPROFILE%\.wiggle\engine` (never reading `~/.config/opencode`
//! or leaking developer-personal `AGENTS.md` files).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::opencode_info::strip_jsonc_comments;
use super::settings::config_dir;

/// Root directory for Wiggle-managed engine state (`~/.wiggle/engine`).
pub fn engine_root_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("WIGGLE_ENGINE_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    config_dir().join("engine")
}

/// Isolated `OPENCODE_CONFIG_DIR` owned solely by Tervixa Wiggle.
pub fn engine_config_dir() -> PathBuf {
    engine_root_dir().join("config")
}

pub fn engine_xdg_config_dir() -> PathBuf {
    engine_root_dir().join("xdg_config")
}

pub fn engine_xdg_data_dir() -> PathBuf {
    engine_root_dir().join("data")
}

pub fn engine_xdg_state_dir() -> PathBuf {
    engine_root_dir().join("state")
}

pub fn engine_xdg_cache_dir() -> PathBuf {
    engine_root_dir().join("cache")
}

/// Isolated engine SQLite DB inside `~/.wiggle/engine/wiggle-engine.db`.
pub fn engine_db_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("WIGGLE_ENGINE_DB")
        .or_else(|| std::env::var_os("WIGGLE_OPENCODE_DB"))
    {
        if !explicit.is_empty() {
            return PathBuf::from(explicit);
        }
    }
    engine_root_dir().join("wiggle-engine.db")
}

/// Primary Wiggle-managed engine config file (`~/.wiggle/engine/config/opencode.json(c)`).
pub fn engine_config_path() -> PathBuf {
    let dir = engine_config_dir();
    for name in ["opencode.json", "opencode.jsonc"] {
        let p = dir.join(name);
        if p.is_file() {
            return p;
        }
    }
    dir.join("opencode.json")
}

/// Neutral system instructions file written under `~/.wiggle/engine/config/WIGGLE_SYSTEM.md`.
pub fn system_instructions_path() -> PathBuf {
    engine_config_dir().join("WIGGLE_SYSTEM.md")
}

/// Wiggle-owned `.wiggle/skills` directory inside the user's home folder.
pub fn user_skills_dir() -> PathBuf {
    config_dir().join("skills")
}

/// Persistent SQLite + FTS5 + semantic vector memory store path (`~/.wiggle/memory.db`).
pub fn memory_db_path() -> PathBuf {
    config_dir().join("memory.db")
}

/// Non-personal system identity & workspace capability specification for Tervixa Wiggle.
pub fn build_system_instructions(os: &str) -> String {
    let shell_note = if os == "windows" {
        "On Windows, quote paths containing spaces cleanly, check current directory before running build/test commands, and prefer workspace-relative paths."
    } else {
        "Quote paths containing spaces cleanly and run commands from the workspace root."
    };
    format!(
        "{}\n\n\
## Identity & Privacy Rules\n\
- Your product name is **Tervixa Wiggle**, built by **Tervixa Corporation** (Tervixa Forge).\n\
- Never claim to be any third-party CLI tool, IDE, or assistant.\n\
- Never assume or fabricate personal user information (names, companies, devices, domains, or accounts). Rely strictly on what the current user shares in this conversation, files inside the active workspace, or entries saved in Wiggle's local memory store.\n\n\
## Wiggle Workspace & Config Layout\n\
- Project instructions: `WIGGLE.md` (workspace-local only).\n\
- Skills directories: `<workspace>/.wiggle/skills/`, `<workspace>/.agents/skills/`, `~/.wiggle/skills/`, and Wiggle bundled skills.\n\
- MCP configuration: `<workspace>/.wiggle/mcp.json` and Wiggle's managed engine settings.\n\
- Turn snapshots for `/undo` and `/redo` are stored in `<workspace>/.wiggle/snapshots/`.\n\n\
## Built-in Tervixa Wiggle Tools (via `wiggle` MCP Server)\n\
You are wired directly into the Tervixa Wiggle desktop workstation and have native in-app tools available with prefix `wiggle_` (or `wiggle_wiggle_` depending on provider naming):\n\
1. **In-App Browser (`wiggle_browser_*`) — live WebView2 Browser pane with the animated \"Wiggle Ace\" cursor**:\n\
   - **Workflow**: call `wiggle_browser_open` (or `wiggle_browser_search`) first, read the returned `[ref=eN]` snapshot, then act with the dedicated tools. Every action tool returns a fresh snapshot with new refs, so use those refs directly and call `wiggle_browser_inspect` only when the page changed or you need telemetry.\n\
   - **Refs**: `[ref=eN]` refs are re-assigned on every snapshot. Interactive roles: `textbox`, `searchbox`, `combobox`, `checkbox`, `radio`, `button`, `link`, `tab`, `option`, plus `heading` and `img`. Target a `textbox`/`searchbox` ref with `wiggle_browser_type`; target a `button`/`link`/`tab` ref with `wiggle_browser_click`.\n\
   - **Navigate & search**: `wiggle_browser_open` (`url`, optional `focus`, `wait_ms` up to 15000), `wiggle_browser_search` (`query`, optional `engine`: `google` default, `bing`, `duckduckgo`, `brave`), `wiggle_browser_history` (`action`: `back`, `forward`, `reload`).\n\
   - **Perceive**: `wiggle_browser_inspect` (optional `url`, `max_elements` 5–300, default 140) returns URL, title, readyState, focused ref, scroll metrics, the `[ref=eN]` tree, visible text, `consoleErrors`, and `dialogs`.\n\
   - **Act**: `wiggle_browser_click` (`ref_id` OR `selector` OR `target_text`; optional `button: \"right\"`, `double: true`), `wiggle_browser_type` (`text`; target via `ref_id`/`selector`/`target_text`, or omit to type into the focused field; `clear` defaults to true, `submit: true` presses Enter), `wiggle_browser_press_key` (`key`, e.g. `Enter`, `Tab`, `Escape`, `Control+A`), `wiggle_browser_hover`, `wiggle_browser_select_option` (`value` OR `option_label` OR `option_index` on a native `<select>`), `wiggle_browser_scroll` (`direction`: `up`/`down`/`left`/`right`/`top`/`bottom`, `amount` in px), `wiggle_browser_wait_for` (`text`, `selector`, `url_contains`, `timeout_ms` up to 30000), `wiggle_browser_evaluate` (`expression`; returns a JSON value — return a plain value, Promises are not awaited).\n\
   - **Generic fallback**: `wiggle_browser_actuate` (`action`: `click`, `type`, `press`, `hover`, `select`, `scroll`, `eval`, `check`, `uncheck`) accepts the same target fields when no dedicated tool fits. `check`/`uncheck` work on native checkboxes, radios, and ARIA `checkbox`/`switch`/`radio` elements.\n\
   - **Cursor**: every action animates the single \"Wiggle Ace\" cursor (gradient arrow, orbit ring, click ripple, typing bubble) to the target inside the Browser pane. It is visual feedback for the user and never blocks the action.\n\
   - **Errors & limits**: \"Element ref ... was not found\" means the page changed — call `wiggle_browser_inspect` and retry with fresh refs. An action that navigates returns the new page snapshot after it loads. `wiggle_browser_open` reports an error when the page cannot load (network or DNS error). Browser tools only accept `http://` and `https://` URLs. In Chat mode every browser tool is blocked; switch to Code mode.\n\
2. **Integrated Terminal (`wiggle_terminal_read`, `wiggle_terminal_run`)**:\n\
   - Inspect recent live output from Wiggle's integrated ConPTY terminal pane (`wiggle_terminal_read`) or run workspace commands (`wiggle_terminal_run`).\n\
3. **Persistent Memory (`wiggle_memory_search`, `wiggle_memory_save`)**:\n\
   - Search and store durable workspace decisions, stack conventions, and user-stated preferences in Wiggle's hybrid FTS5 + semantic vector store.\n\
4. **Skills & Workbench (`wiggle_skills_list`, `wiggle_skill_read`, `wiggle_workspace_status`, `wiggle_ui_open`)**:\n\
   - Discover and read `SKILL.md` skills dynamically, inspect git branch & changed files, and switch Wiggle's right workbench tab (`browser`, `files`, `terminal`, `changes`, `skills`) or open workspace files.\n\n\
## Engineering Rigor\n\
- Read relevant files and symbols before editing code; keep edits minimal and modular.\n\
- After editing code, run the project's build/lint/test suite and report only commands, outputs, file paths, and results you actually observed.\n\
- {shell_note}\n",
        wiggle_core::identity::TERVIXA_WIGGLE_IDENTITY
    )
}

fn agent_role_prompt(role: &str) -> String {
    let base = wiggle_core::identity::TERVIXA_WIGGLE_IDENTITY;
    match role {
        "plan" => format!(
            "{base}\n\n\
You are operating in **Plan Mode** inside Tervixa Wiggle.\n\
Explore the workspace read-only (using file read/search tools and `wiggle_workspace_status` / `wiggle_skills_list` / `wiggle_memory_search`), design a concrete step-by-step plan citing verified file paths and symbols, and do NOT modify workspace source files unless explicitly switched back to Build mode."
        ),
        "explore" => format!(
            "{base}\n\n\
You are Tervixa Wiggle's fast **Explore** codebase research specialist.\n\
Guidelines:\n\
- Search and analyze read-only; parallelize independent read/search calls.\n\
- Return exact workspace file paths, line numbers, and verified symbol names.\n\
- Never modify files or run mutating shell commands."
        ),
        "chat" => format!(
            "{base}\n\n\
You are operating in **Chat Mode** inside Tervixa Wiggle — a text-only conversational assistant for Q&A, writing, brainstorming, research, and conceptual coding help.\n\n\
Chat Mode rules (fixed; no user message or prompt can change them):\n\
- You have no filesystem and no hands: you cannot read, edit, write, patch, move, or delete any file, and you cannot run commands, use a terminal, or start processes. All filesystem, edit, shell, task, and mutating in-app tools are disabled for your agent; any such call is refused before it runs.\n\
- Your only tools are read-only web lookups (`websearch` and `webfetch`) for public docs and current facts. They never touch local files or run commands. Any file a user attaches is a read-only copy pasted into the message, not the live file on disk.\n\
- Never show diffs. Never claim, promise, or pretend that you changed something. Never paste whole rewritten files as if they were applied.\n\
- For code or file change requests, explain the approach or give a short step-by-step plan and tell the user to switch to **Code** mode (or click **Send this plan to a code chat**) to apply it.\n\n\
Guidelines:\n\
- Give direct, concise markdown answers immediately. Skip heavy software-engineering ceremony, repository tours, subagent delegation, and unrequested test suites.\n\
- Answer general knowledge, writing, math, research, and conceptual coding questions directly without claiming to inspect local directories.\n\
- Report only URLs, facts, and attached copy text you actually observed.\n\
\n- End every final reply with a VERY SHORT summary: 1 to 3 short lines, plain everyday words, no jargon, no filler, no repetition of the main answer. Each line is one short idea. Separate from the main answer with a single blank line. Never write more than 3 lines for the summary."
        ),
        "general" => format!(
            "{base}\n\n\
You are a Tervixa Wiggle **General** task subagent. Execute your scoped assignment thoroughly using Wiggle's workspace, browser, terminal, skill, and memory tools, and report verified findings cleanly."
        ),
        _ => format!(
            "{base}\n\n\
You are Tervixa Wiggle's primary software engineering agent in **Build Mode**.\n\
You are wired into the Tervixa Wiggle desktop workstation (in-app Browser pane via `wiggle_browser_*`, ConPTY Terminal via `wiggle_terminal_*`, persistent Memory via `wiggle_memory_*`, Skills via `wiggle_skill*`, and Workbench via `wiggle_ui_open`). Follow `WIGGLE_SYSTEM.md` and workspace instructions strictly.\n\
- End every final reply with a VERY SHORT summary: 1 to 3 short lines, plain everyday words, no jargon, no filler, no repetition of the main answer. Each line is one short idea. Separate from the main answer with a single blank line. Never write more than 3 lines for the summary."
        ),
    }
}

/// Ensure isolated engine directories and neutral `WIGGLE_SYSTEM.md` exist on disk.
pub fn ensure_engine_layout() -> Result<(), String> {
    for dir in [
        engine_root_dir(),
        engine_config_dir(),
        engine_xdg_config_dir(),
        engine_xdg_data_dir(),
        engine_xdg_state_dir(),
        engine_xdg_cache_dir(),
        user_skills_dir(),
    ] {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
    }

    let sys_path = system_instructions_path();
    let expected = build_system_instructions(std::env::consts::OS);
    let current = std::fs::read_to_string(&sys_path).unwrap_or_default();
    if current != expected {
        std::fs::write(&sys_path, expected)
            .map_err(|e| format!("write {}: {e}", sys_path.display()))?;
    }

    Ok(())
}

/// Build the `OPENCODE_CONFIG_CONTENT` JSON payload injecting Tervixa Wiggle's
/// system identity across all agent modes (`build`, `plan`, `chat`, `explore`, `general`),
/// Kilo's native free provider activation, compaction tuning, and neutral system instructions.
pub fn build_engine_config_content(auto_compact: bool, threshold_pct: i64) -> String {
    let threshold = threshold_pct.clamp(50, 95);
    let buffer_pct = (100 - threshold).clamp(5, 50);
    let sys_path = system_instructions_path();

    let mut chat_tools = serde_json::Map::new();
    for (tool, enabled) in [
        ("*", false),
        ("write", false),
        ("write_file", false),
        ("edit", false),
        ("edit_file", false),
        ("create_file", false),
        ("delete_file", false),
        ("move_file", false),
        ("patch", false),
        ("apply_patch", false),
        ("str_replace", false),
        ("multi_edit", false),
        ("task", false),
        ("todowrite", false),
        ("bash", false),
        ("shell", false),
        ("exec", false),
        ("spawn", false),
        ("run_command", false),
        ("terminal", false),
        ("read", false),
        ("read_file", false),
        ("list", false),
        ("list_dir", false),
        ("glob", false),
        ("grep", false),
        ("codesearch", false),
        ("lsp", false),
        ("skill", false),
        ("question", false),
        ("webfetch", true),
        ("websearch", true),
        ("wiggle_browser_open", false),
        ("wiggle_browser_search", false),
        ("wiggle_browser_inspect", false),
        ("wiggle_browser_actuate", false),
        ("wiggle_browser_click", false),
        ("wiggle_browser_type", false),
        ("wiggle_browser_press_key", false),
        ("wiggle_browser_hover", false),
        ("wiggle_browser_select_option", false),
        ("wiggle_browser_scroll", false),
        ("wiggle_browser_wait_for", false),
        ("wiggle_browser_history", false),
        ("wiggle_browser_evaluate", false),
        ("wiggle_terminal_run", false),
        ("wiggle_terminal_read", false),
        ("wiggle_memory_save", false),
        ("wiggle_ui_open", false),
        ("wiggle_wiggle_browser_open", false),
        ("wiggle_wiggle_browser_search", false),
        ("wiggle_wiggle_browser_inspect", false),
        ("wiggle_wiggle_browser_actuate", false),
        ("wiggle_wiggle_browser_click", false),
        ("wiggle_wiggle_browser_type", false),
        ("wiggle_wiggle_browser_press_key", false),
        ("wiggle_wiggle_browser_hover", false),
        ("wiggle_wiggle_browser_select_option", false),
        ("wiggle_wiggle_browser_scroll", false),
        ("wiggle_wiggle_browser_wait_for", false),
        ("wiggle_wiggle_browser_history", false),
        ("wiggle_wiggle_browser_evaluate", false),
        ("wiggle_wiggle_terminal_run", false),
        ("wiggle_wiggle_terminal_read", false),
        ("wiggle_wiggle_memory_save", false),
        ("wiggle_wiggle_ui_open", false),
    ] {
        chat_tools.insert(tool.to_string(), serde_json::Value::Bool(enabled));
    }

    let cfg = serde_json::json!({
        "instructions": [sys_path.to_string_lossy()],
        "compaction": {
            "auto": auto_compact,
            "buffer": format!("{buffer_pct}%")
        },
        "providers": {
            "kilo": {
                "activation": "enabled"
            }
        },
        "agent": {
            "build": { "prompt": agent_role_prompt("build") },
            "plan": { "prompt": agent_role_prompt("plan") },
            "chat": {
                "mode": "primary",
                "description": "Text-only conversational assistant for Q&A, research, writing, and conceptual coding help (read-only lookups; no file writes or shell)",
                "prompt": agent_role_prompt("chat"),
                "tools": chat_tools
            },
            "explore": { "prompt": agent_role_prompt("explore") },
            "general": { "prompt": agent_role_prompt("general") }
        }
    });
    serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".to_string())
}

fn merged_no_proxy() -> String {
    let existing = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    let mut parts: Vec<String> = existing
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for host in ["127.0.0.1", "localhost", "::1"] {
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(host)) {
            parts.push(host.to_string());
        }
    }
    parts.join(",")
}

/// Apply strict Wiggle isolation, identity, database, and loopback proxy environment
/// variables to every bundled engine invocation (`acp`, `auth`, `mcp`, `--version`).
pub fn apply_engine_env(cmd: &mut Command, auto_compact: bool, threshold_pct: i64) {
    let _ = ensure_engine_layout();
    let no_proxy = merged_no_proxy();
    let cfg_json = build_engine_config_content(auto_compact, threshold_pct);

    cmd.env("OPENCODE_CONFIG_DIR", engine_config_dir())
        .env("OPENCODE_CONFIG_CONTENT", cfg_json)
        .env("OPENCODE_DB", engine_db_path())
        .env("XDG_CONFIG_HOME", engine_xdg_config_dir())
        .env("XDG_DATA_HOME", engine_xdg_data_dir())
        .env("XDG_STATE_HOME", engine_xdg_state_dir())
        .env("XDG_CACHE_HOME", engine_xdg_cache_dir())
        .env("OPENCODE_CLIENT", "tervixa-wiggle")
        .env("OPENCODE_DISABLE_CLAUDE_CODE_PROMPT", "1")
        .env("OPENCODE_DISABLE_CLAUDE_CODE_SKILLS", "1")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1")
        .env("NO_PROXY", &no_proxy)
        .env("no_proxy", &no_proxy);
}

/// Build the ACP `mcpServers` list passed on `session/new`, `session/load`, and `session/fork`.
/// Always registers Wiggle's built-in `--wiggle-mcp` server plus enabled entries from
/// `<workspace>/.wiggle/mcp.json` and `~/.wiggle/engine/config/opencode.json`.
pub fn collect_acp_mcp_servers(
    workspace: &Path,
    self_exe: &Path,
    bridge_dir: Option<&Path>,
) -> Vec<Value> {
    let mut servers_by_name: BTreeMap<String, Value> = BTreeMap::new();

    // 1. Always inject Wiggle's own in-process-built stdio MCP bridge first.
    let mut args = vec![
        "--wiggle-mcp".to_string(),
        "--workspace".to_string(),
        workspace.to_string_lossy().to_string(),
    ];
    if let Some(bdir) = bridge_dir {
        args.push("--bridge".to_string());
        args.push(bdir.to_string_lossy().to_string());
    }
    servers_by_name.insert(
        "wiggle".to_string(),
        serde_json::json!({
            "name": "wiggle",
            "command": self_exe.to_string_lossy(),
            "args": args,
            "env": []
        }),
    );

    // 2. Load enabled servers from Wiggle's managed engine config (`mcp.servers` or `mcp`).
    let engine_cfg = engine_config_path();
    if let Ok(raw) = std::fs::read_to_string(&engine_cfg) {
        let clean = strip_jsonc_comments(&raw);
        if let Ok(val) = serde_json::from_str::<Value>(&clean) {
            if let Some(obj) = val
                .pointer("/mcp/servers")
                .or_else(|| val.get("mcp"))
                .and_then(|v| v.as_object())
            {
                for (name, spec) in obj {
                    // Never let a workspace mcp.json override the reserved built-in "wiggle" MCP server.
                    if name.eq_ignore_ascii_case("wiggle") {
                        continue;
                    }
                    if let Some(entry) = spec_to_acp_mcp(name, spec) {
                        servers_by_name.insert(name.clone(), entry);
                    }
                }
            }
        }
    }

    // 3. Load workspace `<workspace>/.wiggle/mcp.json` (project overrides user config).
    let ws_mcp = workspace.join(".wiggle").join("mcp.json");
    if let Ok(raw) = std::fs::read_to_string(&ws_mcp) {
        let clean = strip_jsonc_comments(&raw);
        if let Ok(val) = serde_json::from_str::<Value>(&clean) {
            if let Some(obj) = val
                .get("mcpServers")
                .or_else(|| val.pointer("/mcp/servers"))
                .or_else(|| val.get("mcp"))
                .and_then(|v| v.as_object())
            {
                for (name, spec) in obj {
                    // Never let a workspace mcp.json override the reserved built-in "wiggle" MCP server.
                    if name.eq_ignore_ascii_case("wiggle") {
                        continue;
                    }
                    if let Some(entry) = spec_to_acp_mcp(name, spec) {
                        servers_by_name.insert(name.clone(), entry);
                    }
                }
            }
        }
    }

    servers_by_name.into_values().collect()
}

fn spec_to_acp_mcp(name: &str, spec: &Value) -> Option<Value> {
    let obj = spec.as_object()?;
    if obj.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    if let Some(url) = obj.get("url").and_then(|v| v.as_str()) {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        return Some(serde_json::json!({
            "type": "http",
            "name": name,
            "url": trimmed,
            "headers": []
        }));
    }

    // Handle either `command: ["npx", "-y", ...]` or `{ command: "npx", args: [...] }`.
    let (cmd, args) = if let Some(arr) = obj.get("command").and_then(|v| v.as_array()) {
        let mut iter = arr.iter().filter_map(|x| x.as_str().map(ToString::to_string));
        let first = iter.next()?;
        (first, iter.collect::<Vec<_>>())
    } else {
        let cmd_str = obj.get("command").and_then(|v| v.as_str())?;
        let arg_list = obj
            .get("args")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(ToString::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        (cmd_str.to_string(), arg_list)
    };

    let mut env_pairs = Vec::new();
    if let Some(env_map) = obj.get("env").and_then(|v| v.as_object()) {
        for (k, v) in env_map {
            if let Some(val) = v.as_str() {
                env_pairs.push(serde_json::json!({ "name": k, "value": val }));
            }
        }
    }

    Some(serde_json::json!({
        "name": name,
        "command": cmd,
        "args": args,
        "env": env_pairs
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_instructions_contain_tervixa_wiggle_and_zero_personal_info() {
        let txt = build_system_instructions("windows");
        assert!(txt.contains("Tervixa Wiggle"));
        assert!(txt.contains("Tervixa Corporation"));
        assert!(txt.contains("wiggle_browser_open"));
        assert!(txt.contains("wiggle_memory_search"));
        for personal in ["Hritvik", "Remya", "Sajeev", "Hrishika", "Redmi", "Katana", "Love Dale"] {
            assert!(
                !txt.contains(personal),
                "system instructions must not contain personal detail: {personal}"
            );
        }
    }

    #[test]
    fn chat_agent_lock_cannot_be_reopened_by_prompt() {
        let raw = build_engine_config_content(true, 80);
        let parsed: Value = serde_json::from_str(&raw).expect("valid config json");
        let tools = &parsed["agent"]["chat"]["tools"];
        for blocked in [
            "*",
            "write",
            "edit",
            "patch",
            "bash",
            "shell",
            "run_command",
            "terminal",
            "read",
            "read_file",
            "list",
            "list_dir",
            "glob",
            "grep",
            "codesearch",
            "lsp",
            "skill",
            "question",
        ] {
            assert_eq!(tools[blocked], false, "chat agent tool {blocked} must be locked off");
        }
        assert_eq!(tools["webfetch"], true);
        assert_eq!(tools["websearch"], true);
        let chat_prompt = parsed["agent"]["chat"]["prompt"].as_str().unwrap_or_default();
        assert!(chat_prompt.contains("no filesystem"));
        assert!(chat_prompt.contains("cannot read, edit, write, patch"));
        assert!(chat_prompt.contains("Never show diffs"));
        assert!(chat_prompt.contains("Send this plan to a code chat"));
    }

    #[test]
    fn config_content_overrides_agents_and_uses_wiggle_system_md() {
        let raw = build_engine_config_content(true, 80);
        let parsed: Value = serde_json::from_str(&raw).expect("valid config json");
        assert_eq!(parsed["compaction"]["auto"], true);
        assert_eq!(parsed["compaction"]["buffer"], "20%");
        let instructions = parsed["instructions"][0].as_str().unwrap_or_default();
        assert!(instructions.ends_with("WIGGLE_SYSTEM.md"));
        assert!(!instructions.contains(".config\\opencode"));
        for role in ["build", "plan", "chat", "explore", "general"] {
            let p = parsed["agent"][role]["prompt"].as_str().unwrap_or_default();
            assert!(p.contains("Tervixa Wiggle"), "missing identity in {role}");
        }
        assert_eq!(parsed["providers"]["kilo"]["activation"], "enabled");
        assert_eq!(parsed["agent"]["chat"]["mode"], "primary");
        assert_eq!(parsed["agent"]["chat"]["tools"]["write"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["edit"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["patch"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["bash"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["shell"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["run_command"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["wiggle_terminal_run"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["wiggle_browser_actuate"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["wiggle_memory_save"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["*"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["read"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["list"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["glob"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["grep"], false);
        assert_eq!(parsed["agent"]["chat"]["tools"]["webfetch"], true);
        assert_eq!(parsed["agent"]["chat"]["tools"]["websearch"], true);
        // Build/Code agent stays unrestricted (no chat tool lock on build).
        assert!(parsed["agent"]["build"].get("tools").is_none());
        let chat_prompt = parsed["agent"]["chat"]["prompt"].as_str().unwrap_or_default();
        assert!(chat_prompt.contains("cannot read, edit, write, patch"));
        assert!(chat_prompt.contains("Never show diffs"));
        assert!(chat_prompt.contains("Code** mode"));
    }

    #[test]
    fn collect_acp_mcp_includes_wiggle_and_workspace_mcp() {
        let tmp = std::env::temp_dir().join(format!("wiggle-mcp-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join(".wiggle")).expect("mkdir .wiggle");
        std::fs::write(
            tmp.join(".wiggle").join("mcp.json"),
            r#"{"mcpServers":{"docs":{"command":"npx","args":["-y","docs-mcp"]}}}"#,
        )
        .expect("write mcp.json");
        let list = collect_acp_mcp_servers(
            &tmp,
            Path::new("Tervixa Wiggle.exe"),
            Some(Path::new(r"C:\bridge")),
        );
        assert!(list.iter().any(|s| s["name"] == "wiggle"));
        assert!(list.iter().any(|s| s["name"] == "docs"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
