//! Built-in stdio MCP server (`Tervixa Wiggle.exe --wiggle-mcp`) and atomic
//! file-queue UI bridge connecting the ACP AI engine directly to Wiggle's
//! embedded WebView2 Browser pane, integrated ConPTY terminal, persistent
//! memory store, skills registry, and workbench tabs without any HTTP listener.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use wiggle_browser::BrowserController;
use wiggle_core::config::ApprovalMode;
use wiggle_core::permissions::{PermissionEffect, PermissionGate};
use wiggle_memory::{MemoryCategory, MemoryStore};

use crate::core::{engine_env, opencode_info, workspace as ws_core};

static BRIDGE_SEQ: AtomicU64 = AtomicU64::new(1);

fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio mcp runtime")
    })
}

fn shared_browser() -> &'static BrowserController {
    static CTRL: OnceLock<BrowserController> = OnceLock::new();
    CTRL.get_or_init(BrowserController::new)
}

/// Unique per-window IPC bridge directory inside `%LOCALAPPDATA%\TervixaWiggle\bridge`.
pub fn create_gui_bridge_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("TervixaWiggle")
        .join("bridge");
    let _ = prune_stale_bridge_dirs(&base);
    let dir = base.join(format!("pid_{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn prune_stale_bridge_dirs(base: &Path) -> std::io::Result<()> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Ok(());
    };
    let cutoff = Duration::from_secs(6 * 3600);
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                if modified.elapsed().map(|d| d > cutoff).unwrap_or(false) {
                    let _ = std::fs::remove_dir_all(p);
                }
            }
        }
    }
    Ok(())
}

/// Call the running Wiggle desktop shell over the atomic file-queue bridge.
pub fn bridge_call(bridge_dir: Option<&Path>, payload: Value, timeout: Duration) -> Option<Value> {
    let dir = bridge_dir?;
    if !dir.is_dir() {
        return None;
    }
    let seq = BRIDGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("r_{}_{}", std::process::id(), seq);
    let tmp_req = dir.join(format!("req_{id}.tmp"));
    let req_path = dir.join(format!("req_{id}.json"));
    let resp_path = dir.join(format!("resp_{id}.json"));

    let mut body = match payload {
        Value::Object(map) => map,
        _ => return None,
    };
    body.insert("id".into(), Value::String(id.clone()));

    let bytes = serde_json::to_vec(&Value::Object(body)).ok()?;
    std::fs::write(&tmp_req, bytes).ok()?;
    if std::fs::rename(&tmp_req, &req_path).is_err() {
        let _ = std::fs::remove_file(&tmp_req);
        return None;
    }

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if resp_path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&resp_path) {
                let _ = std::fs::remove_file(&resp_path);
                let _ = std::fs::remove_file(&req_path);
                return serde_json::from_str(&raw).ok();
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = std::fs::remove_file(&req_path);
    let _ = std::fs::remove_file(&resp_path);
    None
}

/// Entrypoint invoked by `Tervixa Wiggle.exe --wiggle-mcp --workspace <dir> [--bridge <dir>]`.
pub fn run_stdio_from_args() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut bridge_dir: Option<PathBuf> = None;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                if let Some(val) = args.get(i + 1) {
                    workspace = PathBuf::from(val);
                    i += 1;
                }
            }
            "--bridge" => {
                if let Some(val) = args.get(i + 1) {
                    if !val.trim().is_empty() {
                        bridge_dir = Some(PathBuf::from(val));
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(resp) = handle_rpc_frame(&req, &workspace, bridge_dir.as_deref()) {
            if let Ok(s) = serde_json::to_string(&resp) {
                let _ = writeln!(out, "{s}");
                let _ = out.flush();
            }
        }
    }
    Ok(())
}

pub fn handle_rpc_frame(req: &Value, workspace: &Path, bridge_dir: Option<&Path>) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications carry no `id` and expect no reply.
    let rpc_id = id?;

    let result = match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            let proto = if client_ver == "2025-11-25" || client_ver == "2024-11-05" {
                client_ver
            } else {
                "2024-11-05"
            };
            Ok(json!({
                "protocolVersion": proto,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "wiggle",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, is_error) = dispatch_tool(name, &args, workspace, bridge_dir);
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": is_error
            }))
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": rpc_id, "result": res }),
        Err((code, msg)) => {
            json!({ "jsonrpc": "2.0", "id": rpc_id, "error": { "code": code, "message": msg } })
        }
    })
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "wiggle_browser_open",
            "description": "Open an HTTP/HTTPS URL in Tervixa Wiggle's built-in Browser pane (WebView2) and inspect HTTP status, page title, [ref=eN] interactive DOM tree, and visible text.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "HTTP or HTTPS URL to navigate to (e.g. http://localhost:3000)" },
                    "focus": { "type": "boolean", "description": "Whether to open and focus the right-side Browser pane in Wiggle UI (default true)" }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "wiggle_browser_inspect",
            "description": "Inspect the live rendered WebView2 DOM accessibility tree ([ref=eN] interactive elements), page title, readable text, and captured console errors of Wiggle's Browser pane (or an optional URL).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Optional URL to load before inspecting; omits to inspect the currently open Browser pane page" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_actuate",
            "description": "Interact with Wiggle's live Browser pane: click an element, type text into an input, or scroll the page, returning an updated DOM snapshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["click", "type", "scroll"], "description": "Action to perform in the live Browser pane" },
                    "ref_id": { "type": "string", "description": "Accessibility ref ID returned by wiggle_browser_inspect (e.g. 'e1')" },
                    "selector": { "type": "string", "description": "CSS selector fallback if ref_id is not specified" },
                    "text": { "type": "string", "description": "Text to type when action is 'type'" },
                    "direction": { "type": "string", "enum": ["up", "down"], "description": "Scroll direction when action is 'scroll'" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "wiggle_terminal_read",
            "description": "Read recent live output and working directory from Wiggle's integrated ConPTY Terminal pane (including user `!command` outputs and dev server logs).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "lines": { "type": "integer", "description": "Maximum trailing lines to return (default 80)" }
                }
            }
        }),
        json!({
            "name": "wiggle_terminal_run",
            "description": "Execute a command cleanly inside the active workspace with timeout/destructive-command guards and bounded output capture.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "Shell command to run inside the workspace root" },
                    "timeout_secs": { "type": "integer", "description": "Timeout in seconds (default 30, max 120)" },
                    "show_in_terminal": { "type": "boolean", "description": "Echo command summary into Wiggle's Terminal pane (default true)" }
                },
                "required": ["command"]
            }
        }),
        json!({
            "name": "wiggle_memory_search",
            "description": "Search Wiggle's persistent local SQLite + FTS5 + vector memory store for saved workspace architecture, stack, workflow, or user-stated preference facts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query keywords or natural language question" },
                    "limit": { "type": "integer", "description": "Maximum results (default 6)" }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "wiggle_memory_save",
            "description": "Save a durable fact (architecture decision, stack detail, workflow convention, or explicit user preference from this session) into Wiggle's local memory store.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "content": { "type": "string", "description": "Concise factual statement to remember across sessions" },
                    "category": { "type": "string", "enum": ["preference", "stack", "hardware", "project", "workflow", "session_summary", "fact"], "description": "Memory category (default 'project')" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "Optional search tags" },
                    "pinned": { "type": "boolean", "description": "Pin high-priority workspace facts" }
                },
                "required": ["content"]
            }
        }),
        json!({
            "name": "wiggle_skills_list",
            "description": "List all available Agent Skills (`SKILL.md`) across `.wiggle/skills`, `.agents/skills`, `~/.wiggle/skills`, and bundled Wiggle skills.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional keyword filter across skill name or description" }
                }
            }
        }),
        json!({
            "name": "wiggle_skill_read",
            "description": "Read the full `SKILL.md` instructions for a discovered Wiggle skill by name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Exact or case-insensitive skill name from wiggle_skills_list" }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "wiggle_workspace_status",
            "description": "Inspect active git branch, worktrees, changed files list, WIGGLE.md status, and active Wiggle UI panel state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diff_file": { "type": "string", "description": "Optional relative file path to include its current git diff" }
                }
            }
        }),
        json!({
            "name": "wiggle_ui_open",
            "description": "Switch Tervixa Wiggle's right workbench tab (`browser`, `files`, `terminal`, `changes`, `skills`) and optionally open a workspace file or URL.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": { "type": "string", "enum": ["browser", "files", "terminal", "changes", "skills"], "description": "Right workbench tab to display" },
                    "file_path": { "type": "string", "description": "Optional relative path inside workspace to open in the Files/Changes tab" },
                    "url": { "type": "string", "description": "Optional HTTP/HTTPS URL when opening the Browser tab" }
                }
            }
        }),
    ]
}

fn is_chat_mode_env() -> bool {
    std::env::var("WIGGLE_CHAT_MODE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Live Chat-mode check: respects static `WIGGLE_CHAT_MODE=1` AND queries the running GUI
/// bridge's `ui_state.code_chat_mode` per tool call (fail-closed when a bridge is configured
/// but unreadable, so toggling Code -> Chat immediately locks already-spawned MCP servers).
fn is_chat_mode_live(bridge_dir: Option<&Path>) -> bool {
    if is_chat_mode_env() {
        return true;
    }
    let Some(dir) = bridge_dir else {
        return false;
    };
    let Some(resp) = bridge_call(Some(dir), json!({ "action": "ui_state" }), Duration::from_secs(2))
    else {
        return true;
    };
    !matches!(resp.get("code_chat_mode").and_then(|v| v.as_i64()), Some(0))
}

fn dispatch_tool_inner(
    name: &str,
    args: &Value,
    workspace: &Path,
    bridge_dir: Option<&Path>,
    chat_mode_locked: bool,
) -> (String, bool) {
    if chat_mode_locked {
        return (
            crate::engine::fast_chat::CHAT_MODE_BLOCKED_MESSAGE.to_string(),
            true,
        );
    }
    match name {
        "wiggle_browser_open" => tool_browser_open(args, bridge_dir),
        "wiggle_browser_inspect" => tool_browser_inspect(args, bridge_dir),
        "wiggle_browser_actuate" => tool_browser_actuate(args, bridge_dir),
        "wiggle_terminal_read" => tool_terminal_read(args, workspace, bridge_dir),
        "wiggle_terminal_run" => tool_terminal_run(args, workspace, bridge_dir),
        "wiggle_memory_search" => tool_memory_search(args),
        "wiggle_memory_save" => tool_memory_save(args),
        "wiggle_skills_list" => tool_skills_list(args, workspace),
        "wiggle_skill_read" => tool_skill_read(args, workspace),
        "wiggle_workspace_status" => tool_workspace_status(args, workspace, bridge_dir),
        "wiggle_ui_open" => tool_ui_open(args, workspace, bridge_dir),
        _ => (format!("Unknown Wiggle tool: {name}"), true),
    }
}

fn dispatch_tool(
    name: &str,
    args: &Value,
    workspace: &Path,
    bridge_dir: Option<&Path>,
) -> (String, bool) {
    dispatch_tool_inner(name, args, workspace, bridge_dir, is_chat_mode_live(bridge_dir))
}

fn format_live_dom_report(v: &Value, http_status: Option<u16>) -> String {
    let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("");
    let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
    let tree = v.get("tree").and_then(|x| x.as_str()).unwrap_or("");
    let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
    let errors = v
        .get("consoleErrors")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();

    let mut out = format!("URL: {url}\nTitle: {title}");
    if let Some(code) = http_status {
        out.push_str(&format!("\nHTTP Status: {code}"));
    }
    if !errors.is_empty() {
        out.push_str(&format!("\nConsole Errors:\n{errors}"));
    }
    if !tree.is_empty() {
        out.push_str(&format!("\n\nInteractive Elements:\n{tree}"));
    }
    if !text.is_empty() {
        out.push_str(&format!("\n\nVisible Text:\n{text}"));
    }
    out
}

fn tool_browser_open(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let raw_url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if let Err(e) = BrowserController::validate_url(raw_url) {
        return (format!("Invalid browser URL: {e}"), true);
    }
    let focus = args.get("focus").and_then(|v| v.as_bool()).unwrap_or(true);

    let bridged = bridge_call(
        bridge_dir,
        json!({ "action": "browser_open", "url": raw_url, "focus": focus }),
        Duration::from_secs(3),
    )
    .is_some();

    if bridged {
        std::thread::sleep(Duration::from_millis(650));
    }

    let http_snap = shared_rt().block_on(shared_browser().navigate(raw_url));

    if bridged {
        if let Some(live) = bridge_call(
            bridge_dir,
            json!({ "action": "browser_inspect" }),
            Duration::from_secs(4),
        ) {
            if live.get("ok").and_then(|v| v.as_bool()) == Some(true)
                && !live
                    .get("url")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .starts_with("about:")
            {
                let status = http_snap.as_ref().ok().map(|s| s.status);
                return (
                    format!(
                        "[Opened in Wiggle Browser Pane]\n{}",
                        format_live_dom_report(&live, status)
                    ),
                    false,
                );
            }
        }
    }

    match http_snap {
        Ok(snap) => {
            let prefix = if bridged {
                "[Opened in Wiggle Browser Pane + HTTP snapshot]\n"
            } else {
                "[Headless HTTP snapshot]\n"
            };
            (
                format!(
                    "{prefix}URL: {}\nHTTP Status: {}\nTitle: {}\n\nInteractive Elements:\n{}\n\nVisible Text:\n{}",
                    snap.url, snap.status, snap.title, snap.accessibility_tree, snap.text_excerpt
                ),
                false,
            )
        }
        Err(err) if bridged => (
            format!(
                "Opened {raw_url} in Wiggle's Browser pane, though direct HTTP fetch returned: {err}"
            ),
            false,
        ),
        Err(err) => (format!("Browser navigation failed: {err}"), true),
    }
}

fn tool_browser_inspect(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let opt_url = args
        .get("url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(u) = opt_url {
        return tool_browser_open(&json!({ "url": u, "focus": true }), bridge_dir);
    }

    if let Some(live) = bridge_call(
        bridge_dir,
        json!({ "action": "browser_inspect" }),
        Duration::from_secs(4),
    ) {
        if live.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            let cur_url = live.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if cur_url == "about:blank" || cur_url.is_empty() {
                return (
                    "Wiggle's Browser pane is currently on `about:blank`. Call `wiggle_browser_open` with an `http://` or `https://` URL first.".to_string(),
                    false,
                );
            }
            return (format_live_dom_report(&live, None), false);
        }
        if let Some(err) = live.get("error").and_then(|v| v.as_str()) {
            return (format!("Browser inspect failed: {err}"), true);
        }
    }

    if let Some(last) = shared_browser().last_snapshot() {
        return (
            format!(
                "URL: {}\nHTTP Status: {}\nTitle: {}\n\nInteractive Elements:\n{}\n\nVisible Text:\n{}",
                last.url, last.status, last.title, last.accessibility_tree, last.text_excerpt
            ),
            false,
        );
    }
    (
        "No live browser page is loaded yet. Pass a `url` parameter or call `wiggle_browser_open`.".to_string(),
        true,
    )
}

fn tool_browser_actuate(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !matches!(action, "click" | "type" | "scroll") {
        return ("`action` must be one of `click`, `type`, `scroll`".into(), true);
    }
    let payload = json!({
        "action": "browser_actuate",
        "kind": action,
        "ref_id": args.get("ref_id").and_then(|v| v.as_str()).unwrap_or(""),
        "selector": args.get("selector").and_then(|v| v.as_str()).unwrap_or(""),
        "text": args.get("text").and_then(|v| v.as_str()).unwrap_or(""),
        "direction": args.get("direction").and_then(|v| v.as_str()).unwrap_or("down"),
    });
    match bridge_call(bridge_dir, payload, Duration::from_secs(5)) {
        Some(res) if res.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
            let msg = res.get("message").and_then(|v| v.as_str()).unwrap_or("Actuated");
            (
                format!("{msg}\n\n{}", format_live_dom_report(&res, None)),
                false,
            )
        }
        Some(res) => (
            res.get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Browser actuation failed")
                .to_string(),
            true,
        ),
        None => (
            "Live Browser UI bridge is unavailable in this headless mode.".into(),
            true,
        ),
    }
}

fn tool_terminal_read(args: &Value, workspace: &Path, bridge_dir: Option<&Path>) -> (String, bool) {
    let max_lines = args
        .get("lines")
        .and_then(|v| v.as_u64())
        .unwrap_or(80)
        .clamp(10, 400) as usize;
    if let Some(res) = bridge_call(
        bridge_dir,
        json!({ "action": "terminal_read", "lines": max_lines }),
        Duration::from_secs(2),
    ) {
        let cwd = res
            .get("cwd")
            .and_then(|v| v.as_str())
            .unwrap_or(&workspace.to_string_lossy())
            .to_string();
        let running = res
            .get("running")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let output = res.get("output").and_then(|v| v.as_str()).unwrap_or("");
        return (
            format!(
                "Terminal CWD: {cwd}\nShell active: {running}\n\n--- Recent Output ---\n{}",
                if output.trim().is_empty() {
                    "(no output captured yet)"
                } else {
                    output
                }
            ),
            false,
        );
    }
    (
        format!(
            "Integrated UI Terminal bridge not attached (workspace: {}). You can run commands directly via `wiggle_terminal_run`.",
            workspace.display()
        ),
        false,
    )
}

fn tool_terminal_run(args: &Value, workspace: &Path, bridge_dir: Option<&Path>) -> (String, bool) {
    let command = args
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if command.is_empty() {
        return ("Command cannot be empty".into(), true);
    }
    let gate = PermissionGate::new(workspace, ApprovalMode::FullAuto, Vec::new(), Vec::new());
    if matches!(gate.evaluate("bash", command), PermissionEffect::Deny) {
        return (
            format!("Blocked potentially destructive command by Wiggle safety policy: {command}"),
            true,
        );
    }

    let timeout_secs = args
        .get("timeout_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(30)
        .clamp(1, 120);
    let show_in_terminal = args
        .get("show_in_terminal")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", command]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-lc", command]);
        c
    };
    cmd.current_dir(workspace)
        .env("NO_PROXY", "127.0.0.1,localhost,::1")
        .env("no_proxy", "127.0.0.1,localhost,::1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (format!("Failed to start shell command: {e}"), true),
    };

    const MAX_STREAM_BYTES: usize = 2 * 1024 * 1024;
    let drain_stream = |mut reader: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            while let Ok(n) = reader.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let room = MAX_STREAM_BYTES.saturating_sub(buf.len());
                if room > 0 {
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
            }
            buf
        })
    };
    let stdout_handle = child.stdout.take().map(|s| drain_stream(Box::new(s)));
    let stderr_handle = child.stderr.take().map(|s| drain_stream(Box::new(s)));

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(40));
            }
            Ok(None) => {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let pid = child.id();
                    let _ = Command::new("taskkill")
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .creation_flags(0x0800_0000)
                        .status();
                }
                let _ = child.kill();
                let _ = child.wait();
                return (
                    format!("Command timed out after {timeout_secs}s: {command}"),
                    true,
                );
            }
            Err(e) => return (format!("Failed waiting on command: {e}"), true),
        }
    };
    let stdout_bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let output = std::process::Output {
        status: status.unwrap_or_else(|| {
            #[cfg(windows)]
            {
                use std::os::windows::process::ExitStatusExt;
                std::process::ExitStatus::from_raw(1)
            }
            #[cfg(not(windows))]
            {
                use std::os::unix::process::ExitStatusExt;
                std::process::ExitStatus::from_raw(1)
            }
        }),
        stdout: stdout_bytes,
        stderr: stderr_bytes,
    };

    let stdout_s = ws_core::strip_ansi(&String::from_utf8_lossy(&output.stdout));
    let stderr_s = ws_core::strip_ansi(&String::from_utf8_lossy(&output.stderr));
    let combined = match (stdout_s.trim().is_empty(), stderr_s.trim().is_empty()) {
        (true, true) => String::new(),
        (false, true) => stdout_s,
        (true, false) => stderr_s,
        (false, false) => format!("{stdout_s}\n[stderr]\n{stderr_s}"),
    };
    let bounded = truncate_middle(&combined, 20_000);
    let code = output.status.code().unwrap_or(-1);

    if show_in_terminal {
        let echo_text = format!("\n> {command}\n{bounded}\n[exit {code}]\n");
        let _ = bridge_call(
            bridge_dir,
            json!({ "action": "terminal_echo", "text": truncate_middle(&echo_text, 4000) }),
            Duration::from_millis(500),
        );
    }

    (
        format!(
            "exit code: {code}\n{}",
            if bounded.trim().is_empty() {
                "(no output)"
            } else {
                bounded.as_str()
            }
        ),
        !output.status.success(),
    )
}

fn tool_memory_search(args: &Value) -> (String, bool) {
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
    if query.is_empty() {
        return ("Search `query` cannot be empty".into(), true);
    }
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(6)
        .clamp(1, 25) as usize;

    let store = match MemoryStore::open(engine_env::memory_db_path()) {
        Ok(s) => s,
        Err(e) => return (format!("Failed opening memory store: {e}"), true),
    };
    match store.query_relevant_context(query, limit) {
        Ok(hits) if hits.is_empty() => ("No matching memories found in Wiggle memory store.".into(), false),
        Ok(hits) => {
            let lines: Vec<String> = hits
                .into_iter()
                .map(|h| {
                    let tags = if h.entry.tags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", h.entry.tags.join(", "))
                    };
                    format!(
                        "- ({}{tags}, score {:.2}) {}",
                        h.entry.category.as_str(),
                        h.score,
                        h.entry.content
                    )
                })
                .collect();
            (lines.join("\n"), false)
        }
        Err(e) => (format!("Memory query failed: {e}"), true),
    }
}

fn tool_memory_save(args: &Value) -> (String, bool) {
    let content = args
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if content.is_empty() {
        return ("Memory `content` cannot be empty".into(), true);
    }
    let cat_str = args
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("project");
    let category = MemoryCategory::from_str_lossy(cat_str);
    let tags: Vec<String> = args
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let pinned = args.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);

    let store = match MemoryStore::open(engine_env::memory_db_path()) {
        Ok(s) => s,
        Err(e) => return (format!("Failed opening memory store: {e}"), true),
    };
    match store.upsert_fact(category, content, tags, None, pinned, if pinned { 0.9 } else { 0.7 }) {
        Ok(entry) => (
            format!(
                "Saved Wiggle memory {} ({})",
                entry.id,
                entry.category.as_str()
            ),
            false,
        ),
        Err(e) => (format!("Failed saving memory: {e}"), true),
    }
}

fn tool_skills_list(args: &Value, workspace: &Path) -> (String, bool) {
    let q = args
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let skills = opencode_info::discover_skills(workspace);
    let matched: Vec<_> = skills
        .into_iter()
        .filter(|s| {
            q.is_empty()
                || s.name.to_lowercase().contains(&q)
                || s.description.to_lowercase().contains(&q)
        })
        .collect();
    if matched.is_empty() {
        return ("No matching Wiggle skills found.".into(), false);
    }
    let lines: Vec<String> = matched
        .into_iter()
        .map(|s| format!("- `{}` [{}]: {} ({})", s.name, s.scope, s.description, s.path))
        .collect();
    (lines.join("\n"), false)
}

fn tool_skill_read(args: &Value, workspace: &Path) -> (String, bool) {
    let target = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    if target.is_empty() {
        return ("Skill `name` is required".into(), true);
    }
    let skills = opencode_info::discover_skills(workspace);
    if let Some(found) = skills
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(target))
    {
        return (
            format!(
                "# Skill: {} ({})\nSource: {}\n\n{}",
                found.name, found.scope, found.path, found.prompt_body
            ),
            false,
        );
    }
    (format!("Skill `{target}` not found in workspace, global ~/.wiggle/skills, or bundled skills."), true)
}

fn tool_workspace_status(
    args: &Value,
    workspace: &Path,
    bridge_dir: Option<&Path>,
) -> (String, bool) {
    let branch = ws_core::git_branch(workspace);
    let changes = ws_core::git_changes(workspace);
    let repo_instr = ws_core::read_repo_instructions(workspace);
    let diff_target = args
        .get("diff_file")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut out = format!(
        "Workspace: {}\nGit Branch: {}\nProject Instructions: {}\nChanged Files ({}):\n",
        workspace.display(),
        if branch.is_empty() { "(none)" } else { &branch },
        repo_instr.as_ref().map(|(f, _)| f.as_str()).unwrap_or("none"),
        changes.len(),
    );
    for ch in changes.iter().take(40) {
        let stage = if ch.staged { "staged" } else { "unstaged" };
        out.push_str(&format!("  {} {} ({stage})\n", ch.status, ch.path));
    }
    if let Some(rel) = diff_target {
        if let Some(found) = changes.iter().find(|c| c.path == rel) {
            out.push_str(&format!("\n--- Diff: {rel} ---\n{}", truncate_middle(&found.diff, 8000)));
        }
    }
    if let Some(ui) = bridge_call(bridge_dir, json!({ "action": "ui_state" }), Duration::from_secs(2)) {
        out.push_str(&format!("\nUI State: {ui}"));
    }
    (out, false)
}

fn tool_ui_open(args: &Value, workspace: &Path, bridge_dir: Option<&Path>) -> (String, bool) {
    let tab = args.get("tab").and_then(|v| v.as_str()).unwrap_or("").trim();
    let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !url.is_empty() {
        if let Err(e) = BrowserController::validate_url(url) {
            return (format!("Invalid URL for Browser tab: {e}"), true);
        }
    }
    let rel_file = args
        .get("file_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if !rel_file.is_empty() {
        let gate = PermissionGate::new(workspace, ApprovalMode::FullAuto, Vec::new(), Vec::new());
        if let Err(e) = gate.resolve_workspace_path(&rel_file) {
            return (format!("File path outside workspace jail: {e}"), true);
        }
    }
    match bridge_call(
        bridge_dir,
        json!({ "action": "ui_open", "tab": tab, "file_path": rel_file, "url": url }),
        Duration::from_secs(2),
    ) {
        Some(res) => (res.to_string(), false),
        None => ("Wiggle GUI bridge is unavailable in this mode.".into(), true),
    }
}

fn truncate_middle(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let half = max_bytes / 2;
    let mut head_end = half;
    while head_end > 0 && !input.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = input.len() - half;
    while tail_start < input.len() && !input.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    format!(
        "{}\n\n... [truncated {} bytes] ...\n\n{}",
        &input[..head_end],
        input.len() - head_end - (input.len() - tail_start),
        &input[tail_start..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_rpc_initialize_and_lists_wiggle_tools() {
        let ws = Path::new(".");
        let init = handle_rpc_frame(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
            ws,
            None,
        )
        .expect("init reply");
        assert_eq!(init["result"]["serverInfo"]["name"], "wiggle");

        let tools = handle_rpc_frame(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            ws,
            None,
        )
        .expect("tools reply");
        let list = tools["result"]["tools"].as_array().expect("tools array");
        assert!(list.iter().any(|t| t["name"] == "wiggle_browser_open"));
        assert!(list.iter().any(|t| t["name"] == "wiggle_browser_inspect"));
        assert!(list.iter().any(|t| t["name"] == "wiggle_terminal_run"));
        assert!(list.iter().any(|t| t["name"] == "wiggle_memory_save"));
        assert!(list.iter().any(|t| t["name"] == "wiggle_skills_list"));
        assert!(list.iter().any(|t| t["name"] == "wiggle_ui_open"));
    }

    #[test]
    fn mcp_terminal_run_blocks_destructive_command() {
        let tmp = std::env::temp_dir().join(format!("wiggle-mcp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let res = handle_rpc_frame(
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "wiggle_terminal_run",
                    "arguments": { "command": "rm -rf /" }
                }
            }),
            &tmp,
            None,
        )
        .expect("call reply");
        assert_eq!(res["result"]["isError"], true);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mcp_chat_mode_blocks_all_tools() {
        let tmp = std::env::temp_dir();
        for tool in ["wiggle_terminal_run", "wiggle_memory_save", "wiggle_workspace_status"] {
            let (msg, is_err) = dispatch_tool_inner(tool, &json!({}), &tmp, None, true);
            assert!(is_err, "{tool} must fail in chat mode");
            assert_eq!(msg, crate::engine::fast_chat::CHAT_MODE_BLOCKED_MESSAGE);
        }
    }

    #[test]
    fn mcp_live_bridge_check_fails_closed_when_missing_or_chat() {
        // Without a bridge dir (standalone CLI/unit tests), follows env var only.
        assert!(!is_chat_mode_live(None));

        // With a bridge dir whose responder is missing/unreadable, fail closed (locked).
        let empty_dir = std::env::temp_dir().join(format!("wiggle-mcp-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&empty_dir);
        std::fs::create_dir_all(&empty_dir).expect("mkdir");
        assert!(is_chat_mode_live(Some(&empty_dir)));
        let _ = std::fs::remove_dir_all(&empty_dir);
    }
}
