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
            "description": "Open an HTTP/HTTPS URL in Wiggle's in-app Browser pane (WebView2). Shows the pane with the animated Wiggle agent cursor, waits for the page to load, and returns title, URL, [ref=eN] interactive elements, visible text, console errors, dialogs, and scroll/ready state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "HTTP or HTTPS URL to navigate to (e.g. http://localhost:3000)" },
                    "focus": { "type": "boolean", "description": "Open and focus the right-side Browser pane in Wiggle UI (default true)" },
                    "wait_ms": { "type": "integer", "description": "Maximum time to wait for page load in ms (default 4000, max 15000)" }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "wiggle_browser_search",
            "description": "Run a web search inside Wiggle's in-app Browser pane and return the loaded results snapshot. Google is the default engine; bing, duckduckgo, and brave are also supported. The result links carry [ref=eN] refs you can click with the other browser tools.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query" },
                    "engine": { "type": "string", "enum": ["google", "bing", "duckduckgo", "brave"], "description": "Search engine (default google)" },
                    "focus": { "type": "boolean", "description": "Open and focus the Browser pane (default true)" },
                    "wait_ms": { "type": "integer", "description": "Maximum time to wait for results in ms (default 4000)" }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "wiggle_browser_inspect",
            "description": "Capture a fresh snapshot of the live Browser pane: interactive DOM elements tagged [ref=eN] (refs are re-assigned on every snapshot), visible text, title, URL, readyState, focused element, scroll metrics, recently opened dialogs, and console errors. Optionally load a URL first or change max_elements.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Optional URL to load before inspecting; omit to inspect the currently open page" },
                    "max_elements": { "type": "integer", "description": "Maximum interactive elements to list (default 140, max 300)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_actuate",
            "description": "General-purpose interaction with the live Browser pane. action: click | type | press | hover | select | scroll | eval | check | uncheck. Prefer the dedicated wiggle_browser_* action tools; this tool accepts ref_id/selector/label targets plus key, value, option_label, option_index, amount, direction, expression, button, double, submit, and clear fields.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["click", "type", "press", "hover", "select", "scroll", "eval", "check", "uncheck"], "description": "Action to perform in the live Browser pane" },
                    "ref_id": { "type": "string", "description": "Element ref from wiggle_browser_inspect (e.g. 'e1')" },
                    "selector": { "type": "string", "description": "CSS selector (or text=..., ref=...) fallback when ref_id is not given" },
                    "label": { "type": "string", "description": "Visible text of the target element (alternative to ref_id/selector)" },
                    "text": { "type": "string", "description": "Text to type when action is 'type'" },
                    "key": { "type": "string", "description": "Key or shortcut for action 'press' (e.g. Enter, Tab, Escape, Control+A)" },
                    "direction": { "type": "string", "enum": ["up", "down", "left", "right", "top", "bottom"], "description": "Scroll direction" },
                    "amount": { "type": "integer", "description": "Scroll distance in pixels" },
                    "value": { "type": "string", "description": "Option value for action 'select'" },
                    "option_label": { "type": "string", "description": "Option visible text for action 'select'" },
                    "option_index": { "type": "integer", "description": "Option index for action 'select'" },
                    "expression": { "type": "string", "description": "JavaScript expression for action 'eval'" },
                    "button": { "type": "string", "enum": ["left", "right"], "description": "Mouse button for action 'click'" },
                    "double": { "type": "boolean", "description": "Double-click when action is 'click'" },
                    "clear": { "type": "boolean", "description": "Clear the field before typing (default true)" },
                    "submit": { "type": "boolean", "description": "Press Enter after typing" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "wiggle_browser_click",
            "description": "Click an element in the live Browser pane using ref_id, selector, or target_text. Animates the Wiggle cursor to the element and returns a fresh snapshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref_id": { "type": "string", "description": "Element ref from wiggle_browser_inspect (e.g. 'e3')" },
                    "selector": { "type": "string", "description": "CSS selector (or text=..., ref=...)" },
                    "target_text": { "type": "string", "description": "Visible text or accessible name of the element" },
                    "button": { "type": "string", "enum": ["left", "right"], "description": "Mouse button (default left)" },
                    "double": { "type": "boolean", "description": "Double-click instead of single click" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_type",
            "description": "Type text into an input, textarea, or contenteditable element (by ref_id, selector, or target_text; omit the target to type into the focused field). Uses native setters and input/change events so React/Vue inputs update. Optional submit presses Enter, clear=false appends.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Text to type" },
                    "ref_id": { "type": "string", "description": "Element ref from wiggle_browser_inspect" },
                    "selector": { "type": "string", "description": "CSS selector" },
                    "target_text": { "type": "string", "description": "Visible text or accessible name of the field" },
                    "clear": { "type": "boolean", "description": "Clear the existing value first (default true)" },
                    "submit": { "type": "boolean", "description": "Press Enter after typing (default false)" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "wiggle_browser_press_key",
            "description": "Press a keyboard key or shortcut (Enter, Tab, Escape, Backspace, ArrowDown, Space, Control+A, ...) on the focused element or on a target element. Emulates default behavior such as form submit on Enter and focus move on Tab.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "Key or shortcut (e.g. Enter, Tab, Escape, Control+A)" },
                    "ref_id": { "type": "string", "description": "Optional target ref" },
                    "selector": { "type": "string", "description": "Optional target CSS selector" },
                    "target_text": { "type": "string", "description": "Optional target visible text" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                },
                "required": ["key"]
            }
        }),
        json!({
            "name": "wiggle_browser_hover",
            "description": "Move the Wiggle cursor over an element and fire pointer/mouse hover events (useful for dropdown menus and tooltips).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref_id": { "type": "string", "description": "Element ref from wiggle_browser_inspect" },
                    "selector": { "type": "string", "description": "CSS selector" },
                    "target_text": { "type": "string", "description": "Visible text or accessible name of the element" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_select_option",
            "description": "Choose an option in a native <select> dropdown by value, option_label, or option_index, firing input and change events.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref_id": { "type": "string", "description": "Select element ref" },
                    "selector": { "type": "string", "description": "Select element CSS selector" },
                    "target_text": { "type": "string", "description": "Visible label/name of the select element" },
                    "value": { "type": "string", "description": "Option value attribute" },
                    "option_label": { "type": "string", "description": "Option visible text" },
                    "option_index": { "type": "integer", "description": "Option index (0-based)" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_scroll",
            "description": "Scroll the page or a scrollable element. direction: up | down | left | right | top | bottom; amount in pixels. Optionally move the cursor to an element first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "direction": { "type": "string", "enum": ["up", "down", "left", "right", "top", "bottom"], "description": "Scroll direction (default down)" },
                    "amount": { "type": "integer", "description": "Scroll distance in pixels (default ~75% of viewport)" },
                    "ref_id": { "type": "string", "description": "Optional element ref to scroll into view / scroll inside" },
                    "selector": { "type": "string", "description": "Optional element selector" },
                    "target_text": { "type": "string", "description": "Optional element visible text" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default true)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_wait_for",
            "description": "Wait until text appears on the page, a CSS selector exists, and/or the URL contains a substring (all given conditions must match), or simply wait timeout_ms when no condition is given. Returns the fresh snapshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Visible text to wait for (case-insensitive)" },
                    "selector": { "type": "string", "description": "CSS selector to wait for" },
                    "url_contains": { "type": "string", "description": "Substring the current URL must contain" },
                    "timeout_ms": { "type": "integer", "description": "Timeout in ms (default 5000, max 30000)" }
                }
            }
        }),
        json!({
            "name": "wiggle_browser_history",
            "description": "Navigate browser history in the in-app Browser pane: back, forward, or reload, returning a fresh snapshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["back", "forward", "reload"], "description": "History action" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "wiggle_browser_evaluate",
            "description": "Evaluate a JavaScript expression inside the live Browser pane page and return its JSON result (plus a fresh snapshot). Use for extraction, computed styles, localStorage, or DOM checks. Expression is evaluated synchronously: return a plain JSON-serializable value (Promises are not awaited).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expression": { "type": "string", "description": "JavaScript expression to evaluate in the page" },
                    "focus": { "type": "boolean", "description": "Bring the Browser pane forward (default false)" }
                },
                "required": ["expression"]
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
        "wiggle_browser_search" => tool_browser_search(args, bridge_dir),
        "wiggle_browser_inspect" => tool_browser_inspect(args, bridge_dir),
        "wiggle_browser_actuate" => tool_browser_actuate(args, bridge_dir),
        "wiggle_browser_click" => tool_browser_click(args, bridge_dir),
        "wiggle_browser_type" => tool_browser_type(args, bridge_dir),
        "wiggle_browser_press_key" => tool_browser_press_key(args, bridge_dir),
        "wiggle_browser_hover" => tool_browser_hover(args, bridge_dir),
        "wiggle_browser_select_option" => tool_browser_select_option(args, bridge_dir),
        "wiggle_browser_scroll" => tool_browser_scroll(args, bridge_dir),
        "wiggle_browser_wait_for" => tool_browser_wait_for(args, bridge_dir),
        "wiggle_browser_history" => tool_browser_history(args, bridge_dir),
        "wiggle_browser_evaluate" => tool_browser_evaluate(args, bridge_dir),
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

/// Public helper for in-process callers (e.g. Fast Chat) to invoke a Wiggle tool
/// without the live Chat-mode lock.
pub fn call_tool(
    name: &str,
    args: &serde_json::Value,
    workspace: &std::path::Path,
    bridge_dir: Option<&std::path::Path>,
) -> (String, bool) {
    dispatch_tool_inner(name, args, workspace, bridge_dir, false)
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
    if let Some(ready) = v.get("readyState").and_then(|x| x.as_str()) {
        if !ready.is_empty() {
            out.push_str(&format!("\nPage Ready: {ready}"));
        }
    }
    if let Some(focused) = v.get("focused").and_then(|x| x.as_str()) {
        if !focused.is_empty() && focused != "none" {
            out.push_str(&format!("\nFocused: {focused}"));
        }
    }
    if let Some(scroll) = v.get("scroll") {
        let x = scroll.get("x").and_then(|n| n.as_i64()).unwrap_or(0);
        let y = scroll.get("y").and_then(|n| n.as_i64()).unwrap_or(0);
        let w = scroll.get("width").and_then(|n| n.as_i64()).unwrap_or(0);
        let h = scroll.get("height").and_then(|n| n.as_i64()).unwrap_or(0);
        let vw = scroll.get("viewportWidth").and_then(|n| n.as_i64()).unwrap_or(0);
        let vh = scroll.get("viewportHeight").and_then(|n| n.as_i64()).unwrap_or(0);
        if w > 0 || h > 0 {
            out.push_str(&format!(
                "\nScroll: x={x} y={y} (page {w}x{h}, viewport {vw}x{vh})"
            ));
        }
    }
    if let Some(dialogs) = v.get("dialogs").and_then(|x| x.as_array()) {
        let lines = dialogs
            .iter()
            .filter_map(|d| d.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if !lines.is_empty() {
            out.push_str(&format!("\nDialogs:\n{lines}"));
        }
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

fn non_empty_str<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(|v| v.as_str()).unwrap_or("").trim()
}

fn target_into(args: &Value, opts: &mut serde_json::Map<String, Value>) {
    if let Some(v) = args
        .get("ref_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.entry("ref".to_string()).or_insert_with(|| json!(v));
    }
    if let Some(v) = args
        .get("selector")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.entry("selector".to_string()).or_insert_with(|| json!(v));
    }
    if let Some(v) = args
        .get("target_text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        opts.entry("label".to_string()).or_insert_with(|| json!(v));
    }
}

fn has_target(opts: &serde_json::Map<String, Value>) -> bool {
    opts.contains_key("ref") || opts.contains_key("selector") || opts.contains_key("label")
}

fn bridge_actuate(opts: &Value, bridge_dir: Option<&Path>) -> Option<Value> {
    let kind = opts.get("kind").and_then(|v| v.as_str()).unwrap_or("click");
    bridge_call(
        bridge_dir,
        json!({ "action": "browser_actuate", "kind": kind, "params": opts }),
        Duration::from_secs(6),
    )
}

fn live_inspect_with_wait(
    bridge_dir: Option<&Path>,
    opts: &Value,
    timeout_ms: u64,
    require_complete: bool,
) -> Option<Value> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(200));
    let mut last = None;
    loop {
        if let Some(v) = bridge_call(
            bridge_dir,
            json!({ "action": "browser_inspect", "params": opts }),
            Duration::from_secs(4),
        ) {
            if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
                let ready = v.get("readyState").and_then(|x| x.as_str()).unwrap_or("complete");
                let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("");
                let loaded = !url.is_empty() && url != "about:blank";
                let done = loaded && (!require_complete || matches!(ready, "complete" | "interactive"));
                last = Some(v);
                if done {
                    return last;
                }
            } else {
                last = Some(v);
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    last
}

fn percent_encode_query(query: &str) -> String {
    let mut out = String::new();
    for b in query.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn tool_browser_open(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let raw_url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if let Err(e) = BrowserController::validate_url(raw_url) {
        return (format!("Invalid browser URL: {e}"), true);
    }
    let focus = args.get("focus").and_then(|v| v.as_bool()).unwrap_or(true);
    let wait_ms = args
        .get("wait_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(4000)
        .clamp(300, 15000);

    // Live in-app Browser pane path first. Never block on the extra headless
    // HTTP fetch when the WebView2 pane already answered: that fetch can wait
    // for a proxy timeout on localhost and delay every open by ~20s.
    if let Some(res) = bridge_call(
        bridge_dir,
        json!({ "action": "browser_open", "url": raw_url, "focus": focus }),
        Duration::from_secs(3),
    ) {
        if res.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            let err = res
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Browser navigation blocked");
            return (format!("Browser navigation failed: {err}"), true);
        }
        std::thread::sleep(Duration::from_millis(200));
        if let Some(live) = live_inspect_with_wait(bridge_dir, &json!({}), wait_ms, true) {
            let live_url = live.get("url").and_then(|x| x.as_str()).unwrap_or("");
            if live.get("ok").and_then(|v| v.as_bool()) == Some(true)
                && live_url.starts_with("chrome-error://")
            {
                return (
                    format!(
                        "Browser navigation failed: {raw_url} did not load (network or DNS error).\n{}",
                        format_live_dom_report(&live, None)
                    ),
                    true,
                );
            }
            if live.get("ok").and_then(|v| v.as_bool()) == Some(true)
                && !live_url.starts_with("about:")
            {
                return (
                    format!(
                        "[Opened in Wiggle Browser Pane — animated agent cursor active]\n{}",
                        format_live_dom_report(&live, None)
                    ),
                    false,
                );
            }
        }
        return (
            format!(
                "Opened {raw_url} in Wiggle's Browser pane, but the page did not finish loading in time. Call wiggle_browser_inspect to check it."
            ),
            false,
        );
    }

    // Headless HTTP/HTML fallback only when no live GUI bridge is attached.
    match shared_rt().block_on(shared_browser().navigate(raw_url)) {
        Ok(snap) => (
            format!(
                "[Headless HTTP snapshot]\nURL: {}\nHTTP Status: {}\nTitle: {}\n\nInteractive Elements:\n{}\n\nVisible Text:\n{}",
                snap.url, snap.status, snap.title, snap.accessibility_tree, snap.text_excerpt
            ),
            false,
        ),
        Err(err) => (format!("Browser navigation failed: {err}"), true),
    }
}

fn tool_browser_search(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
    if query.is_empty() {
        return ("`query` is required for wiggle_browser_search.".into(), true);
    }
    let engine = args
        .get("engine")
        .and_then(|v| v.as_str())
        .unwrap_or("google")
        .trim()
        .to_ascii_lowercase();
    let base = match engine.as_str() {
        "bing" => "https://www.bing.com/search?q=",
        "duckduckgo" | "ddg" => "https://duckduckgo.com/?q=",
        "brave" => "https://search.brave.com/search?q=",
        _ => "https://www.google.com/search?q=",
    };
    let url = format!("{base}{}", percent_encode_query(query));
    let mut open_args = json!({
        "url": url,
        "focus": args.get("focus").cloned().unwrap_or_else(|| json!(true)),
    });
    if let Some(w) = args.get("wait_ms") {
        open_args["wait_ms"] = w.clone();
    }
    let (out, err) = tool_browser_open(&open_args, bridge_dir);
    (format!("Web search ({engine}) for \"{query}\":\n{out}"), err)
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

    let max_elements = args
        .get("max_elements")
        .and_then(|v| v.as_u64())
        .unwrap_or(140)
        .clamp(5, 300);
    if let Some(live) = bridge_call(
        bridge_dir,
        json!({ "action": "browser_inspect", "params": { "max_elements": max_elements } }),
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

/// Run one browser action through the UI bridge, then re-inspect the page so the
/// returned snapshot has fresh refs (handles SPA re-renders and navigations).
fn run_browser_action(kind: &str, opts: Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let Some(res) = bridge_actuate(&opts, bridge_dir) else {
        return (
            "Live Browser UI bridge is unavailable in this headless mode.".into(),
            true,
        );
    };
    if res.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        let err = res
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Browser actuation failed");
        return (format!("Browser {kind} failed: {err}"), true);
    }
    let message = res.get("message").and_then(|v| v.as_str()).unwrap_or("Done").to_string();
    let action_url = res.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let header = match kind {
        "eval" | "evaluate" => format!(
            "Result: {}\n\n",
            res.get("result").and_then(|v| v.as_str()).unwrap_or("undefined")
        ),
        _ => format!("{message}\n\n"),
    };

    std::thread::sleep(Duration::from_millis(220));
    let mut snap = bridge_call(
        bridge_dir,
        json!({ "action": "browser_inspect", "params": { "max_elements": 140 } }),
        Duration::from_secs(4),
    );
    let new_url = snap
        .as_ref()
        .and_then(|s| s.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let navigated = !action_url.is_empty()
        && !action_url.starts_with("about:")
        && !new_url.is_empty()
        && new_url != action_url;
    let complete = snap
        .as_ref()
        .map(|s| {
            matches!(
                s.get("readyState").and_then(|v| v.as_str()),
                Some("complete") | Some("interactive")
            )
        })
        .unwrap_or(false);
    if navigated || !complete {
        if let Some(fresh) = live_inspect_with_wait(
            bridge_dir,
            &json!({}),
            if navigated { 2800 } else { 1800 },
            true,
        ) {
            snap = Some(fresh);
        }
    }
    let report_src = snap
        .filter(|s| {
            s.get("ok").and_then(|v| v.as_bool()) == Some(true)
                && s.get("url").and_then(|v| v.as_str()) != Some("about:blank")
        })
        .unwrap_or_else(|| res.clone());
    (format!("{header}{}", format_live_dom_report(&report_src, None)), false)
}

fn tool_browser_actuate(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let action = non_empty_str(args, "action");
    let kind = match action {
        "click" => "click",
        "type" | "fill" => "type",
        "press" | "key" | "press_key" => "press",
        "hover" => "hover",
        "select" | "select_option" => "select",
        "scroll" => "scroll",
        "eval" | "evaluate" => "eval",
        "check" => "check",
        "uncheck" => "uncheck",
        _ => {
            return (
                "`action` must be one of click, type, press, hover, select, scroll, eval, check, uncheck".into(),
                true,
            )
        }
    };
    let mut opts = serde_json::Map::new();
    opts.insert("kind".into(), json!(kind));
    for key in [
        "ref_id", "selector", "label", "text", "direction", "amount", "key", "value",
        "option_label", "option_index", "option_text", "expression", "button", "double",
        "clear", "submit", "focus", "window",
    ] {
        if let Some(v) = args.get(key) {
            opts.insert(key.into(), v.clone());
        }
    }
    run_browser_action(kind, Value::Object(opts), bridge_dir)
}

fn tool_browser_click(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    if !has_target(&opts) {
        return (
            "Provide ref_id, selector, or target_text for wiggle_browser_click.".into(),
            true,
        );
    }
    opts.insert("kind".into(), json!("click"));
    for key in ["button", "double", "focus"] {
        if let Some(v) = args.get(key) {
            opts.insert(key.into(), v.clone());
        }
    }
    run_browser_action("click", Value::Object(opts), bridge_dir)
}

fn tool_browser_type(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    opts.insert("kind".into(), json!("type"));
    opts.insert("text".into(), json!(text));
    for key in ["clear", "submit", "focus"] {
        if let Some(v) = args.get(key) {
            opts.insert(key.into(), v.clone());
        }
    }
    run_browser_action("type", Value::Object(opts), bridge_dir)
}

fn tool_browser_press_key(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let key = non_empty_str(args, "key");
    if key.is_empty() {
        return (
            "`key` is required (for example Enter, Tab, Escape, Control+A).".into(),
            true,
        );
    }
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    opts.insert("kind".into(), json!("press"));
    opts.insert("key".into(), json!(key));
    if let Some(v) = args.get("focus") {
        opts.insert("focus".into(), v.clone());
    }
    run_browser_action("press", Value::Object(opts), bridge_dir)
}

fn tool_browser_hover(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    if !has_target(&opts) {
        return (
            "Provide ref_id, selector, or target_text for wiggle_browser_hover.".into(),
            true,
        );
    }
    opts.insert("kind".into(), json!("hover"));
    if let Some(v) = args.get("focus") {
        opts.insert("focus".into(), v.clone());
    }
    run_browser_action("hover", Value::Object(opts), bridge_dir)
}

fn tool_browser_select_option(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    if !has_target(&opts) {
        return (
            "Provide ref_id, selector, or target_text for wiggle_browser_select_option.".into(),
            true,
        );
    }
    if args.get("value").is_none() && args.get("option_label").is_none() && args.get("option_index").is_none() {
        return (
            "Provide value, option_label, or option_index for wiggle_browser_select_option.".into(),
            true,
        );
    }
    opts.insert("kind".into(), json!("select"));
    for key in ["value", "option_label", "option_index", "option_text", "focus"] {
        if let Some(v) = args.get(key) {
            opts.insert(key.into(), v.clone());
        }
    }
    run_browser_action("select", Value::Object(opts), bridge_dir)
}

fn tool_browser_scroll(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let mut opts = serde_json::Map::new();
    target_into(args, &mut opts);
    opts.insert("kind".into(), json!("scroll"));
    let direction = args.get("direction").and_then(|v| v.as_str()).unwrap_or("down");
    if !matches!(direction, "up" | "down" | "left" | "right" | "top" | "bottom") {
        return (
            "`direction` must be one of up, down, left, right, top, bottom.".into(),
            true,
        );
    }
    opts.insert("direction".into(), json!(direction));
    for key in ["amount", "focus", "window"] {
        if let Some(v) = args.get(key) {
            opts.insert(key.into(), v.clone());
        }
    }
    run_browser_action("scroll", Value::Object(opts), bridge_dir)
}

fn tool_browser_evaluate(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let expression = args.get("expression").and_then(|v| v.as_str()).unwrap_or("").trim();
    if expression.is_empty() {
        return ("`expression` is required for wiggle_browser_evaluate.".into(), true);
    }
    let focus = args.get("focus").and_then(|v| v.as_bool()).unwrap_or(false);
    let opts = json!({ "kind": "eval", "expression": expression, "focus": focus });
    run_browser_action("eval", opts, bridge_dir)
}

fn tool_browser_history(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let action = non_empty_str(args, "action").to_ascii_lowercase();
    let op = match action.as_str() {
        "" | "back" | "backward" | "previous" => "back",
        "forward" | "next" => "forward",
        "reload" | "refresh" => "reload",
        other => {
            return (
                format!("Unknown history action \"{other}\". Use back, forward, or reload."),
                true,
            )
        }
    };
    match bridge_call(
        bridge_dir,
        json!({ "action": "browser_history", "op": op }),
        Duration::from_secs(3),
    ) {
        Some(res) if res.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
            std::thread::sleep(Duration::from_millis(300));
            if let Some(snap) = live_inspect_with_wait(bridge_dir, &json!({}), 3500, true) {
                if snap.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                    return (
                        format!("Browser history {op}\n\n{}", format_live_dom_report(&snap, None)),
                        false,
                    );
                }
            }
            (format!("Browser history {op} requested."), false)
        }
        Some(res) => (
            res.get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Browser history failed")
                .to_string(),
            true,
        ),
        None => (
            "Live Browser UI bridge is unavailable in this headless mode.".into(),
            true,
        ),
    }
}

fn tool_browser_wait_for(args: &Value, bridge_dir: Option<&Path>) -> (String, bool) {
    let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let selector = args.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let url_contains = args
        .get("url_contains")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let timeout_ms = args
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(5000)
        .clamp(100, 30000);

    if text.is_empty() && selector.is_empty() && url_contains.is_empty() {
        std::thread::sleep(Duration::from_millis(timeout_ms.min(5000)));
        return match bridge_call(
            bridge_dir,
            json!({ "action": "browser_inspect", "params": {} }),
            Duration::from_secs(4),
        ) {
            Some(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => (
                format!("Waited {timeout_ms}ms.\n\n{}", format_live_dom_report(&v, None)),
                false,
            ),
            _ => (
                "Live Browser UI bridge is unavailable in this headless mode.".into(),
                true,
            ),
        };
    }

    let started = Instant::now();
    let deadline = started + Duration::from_millis(timeout_ms);
    let mut last: Option<Value> = None;
    let mut pending: Vec<String> = Vec::new();
    loop {
        let mut ok = true;
        pending.clear();
        if !text.is_empty() || !url_contains.is_empty() {
            match bridge_call(
                bridge_dir,
                json!({ "action": "browser_inspect", "params": {} }),
                Duration::from_secs(4),
            ) {
                Some(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                    let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let hay = format!(
                        "{}\n{}\n{}",
                        url,
                        v.get("text").and_then(|x| x.as_str()).unwrap_or(""),
                        v.get("tree").and_then(|x| x.as_str()).unwrap_or("")
                    )
                    .to_lowercase();
                    if !text.is_empty() && !hay.contains(&text.to_lowercase()) {
                        ok = false;
                        pending.push(format!("text \"{text}\""));
                    }
                    if !url_contains.is_empty()
                        && !url.to_lowercase().contains(&url_contains.to_lowercase())
                    {
                        ok = false;
                        pending.push(format!("url containing \"{url_contains}\""));
                    }
                    last = Some(v);
                }
                Some(_) => {
                    ok = false;
                    pending.push("a readable page".to_string());
                }
                None => {
                    return (
                        "Live Browser UI bridge is unavailable in this headless mode.".into(),
                        true,
                    );
                }
            }
        }
        if ok && !selector.is_empty() {
            let expr = format!(
                "Boolean(document.querySelector({}))",
                serde_json::to_string(&selector).unwrap_or_else(|_| "\"\"".into())
            );
            match bridge_actuate(
                &json!({ "kind": "eval", "expression": expr, "focus": false }),
                bridge_dir,
            ) {
                Some(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                    if v.get("result").and_then(|x| x.as_str()) != Some("true") {
                        ok = false;
                        pending.push(format!("selector \"{selector}\""));
                    }
                }
                Some(_) => {
                    ok = false;
                    pending.push(format!("selector \"{selector}\""));
                }
                None => {
                    return (
                        "Live Browser UI bridge is unavailable in this headless mode.".into(),
                        true,
                    );
                }
            }
        }
        if ok {
            if last.as_ref().map(|v| v.get("ok").and_then(|x| x.as_bool()) == Some(true)) != Some(true) {
                last = bridge_call(
                    bridge_dir,
                    json!({ "action": "browser_inspect", "params": {} }),
                    Duration::from_secs(4),
                )
                .filter(|v| v.get("ok").and_then(|x| x.as_bool()) == Some(true));
            }
            let elapsed = started.elapsed().as_millis();
            let report = last
                .as_ref()
                .map(|v| format_live_dom_report(v, None))
                .unwrap_or_default();
            let out = format!("Condition met after {elapsed}ms.\n\n{report}");
            return (out.trim_end().to_string(), false);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let report = last
        .as_ref()
        .map(|v| format_live_dom_report(v, None))
        .unwrap_or_default();
    (
        format!(
            "Timed out after {timeout_ms}ms waiting for {}. Current page:\n\n{report}",
            if pending.is_empty() {
                "the condition".to_string()
            } else {
                pending.join(" and ")
            }
        )
        .trim_end()
        .to_string(),
        true,
    )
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
        for browser_tool in [
            "wiggle_browser_open",
            "wiggle_browser_search",
            "wiggle_browser_inspect",
            "wiggle_browser_actuate",
            "wiggle_browser_click",
            "wiggle_browser_type",
            "wiggle_browser_press_key",
            "wiggle_browser_hover",
            "wiggle_browser_select_option",
            "wiggle_browser_scroll",
            "wiggle_browser_wait_for",
            "wiggle_browser_history",
            "wiggle_browser_evaluate",
        ] {
            assert!(
                list.iter().any(|t| t["name"] == browser_tool),
                "missing browser tool {browser_tool}"
            );
        }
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
    fn search_query_encoding_and_validation() {
        assert_eq!(percent_encode_query("rust async book"), "rust+async+book");
        assert_eq!(percent_encode_query("a&b=c"), "a%26b%3Dc");
        let (msg, err) = tool_browser_search(&json!({ "query": "  " }), None);
        assert!(err);
        assert!(msg.contains("query"));
    }

    #[test]
    fn browser_action_tools_validate_required_inputs() {
        let (m, e) = tool_browser_click(&json!({}), None);
        assert!(e && m.contains("ref_id"));
        let (m, e) = tool_browser_press_key(&json!({}), None);
        assert!(e && m.contains("key"));
        let (m, e) = tool_browser_select_option(&json!({ "ref_id": "e1" }), None);
        assert!(e && m.contains("value"));
        let (m, e) = tool_browser_scroll(&json!({ "direction": "sideways" }), None);
        assert!(e && m.contains("direction"));
        let (m, e) = tool_browser_evaluate(&json!({}), None);
        assert!(e && m.contains("expression"));
        let (m, e) = tool_browser_actuate(&json!({ "action": "fly" }), None);
        assert!(e && m.contains("action"));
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

    #[test]
    fn browser_open_honors_bridge_error_and_skips_headless_fetch() {
        let dir = std::env::temp_dir().join(format!("wiggle-mcp-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let dir_bg = dir.clone();
        let responder = std::thread::spawn(move || {
            for _ in 0..300 {
                if let Ok(entries) = std::fs::read_dir(&dir_bg) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if let Some(rest) = name
                            .strip_prefix("req_")
                            .and_then(|s| s.strip_suffix(".json"))
                        {
                            let raw = std::fs::read_to_string(entry.path()).unwrap_or_default();
                            let id = serde_json::from_str::<Value>(&raw)
                                .ok()
                                .and_then(|v| {
                                    v.get("id").and_then(|x| x.as_str()).map(|s| s.to_string())
                                })
                                .unwrap_or_else(|| rest.to_string());
                            let resp = json!({
                                "ok": false,
                                "error": "Chat mode cannot use the browser."
                            });
                            let _ = std::fs::write(
                                dir_bg.join(format!("resp_{id}.json")),
                                serde_json::to_vec(&resp).unwrap_or_default(),
                            );
                            return;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let started = Instant::now();
        let (msg, is_err) = tool_browser_open(&json!({ "url": "http://127.0.0.1:9/" }), Some(&dir));
        let elapsed = started.elapsed();
        let _ = responder.join();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(is_err, "bridge error must be a tool error: {msg}");
        assert!(
            msg.contains("Chat mode cannot use the browser."),
            "unexpected message: {msg}"
        );
        assert!(
            elapsed < Duration::from_secs(3),
            "headless fallback must not run after a bridge error, took {elapsed:?}"
        );
    }
}
