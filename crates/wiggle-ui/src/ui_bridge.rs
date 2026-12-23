//! Live desktop UI bridge helpers connecting `--wiggle-mcp` requests to the
//! embedded WebView2 Browser pane, ConPTY terminal buffer, and right workbench tabs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use wiggle_browser::BrowserController;

/// Write a bridge response atomically as `resp_<id>.json` inside `dir`.
pub fn write_bridge_response(dir: &Path, id: &str, payload: Value) {
    if id.is_empty()
        || id.len() > 80
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return;
    }
    let tmp = dir.join(format!("resp_{id}.tmp"));
    let final_path = dir.join(format!("resp_{id}.json"));
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &final_path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// Spawn a timeout fallback thread so WebView2 `evaluate_script_with_callback`
/// never stalls a pending MCP request even if the page is uninitialized.
pub fn spawn_response_fallback(
    dir: PathBuf,
    id: String,
    responded: Arc<AtomicBool>,
    fallback: Value,
    timeout: Duration,
) {
    std::thread::spawn(move || {
        std::thread::sleep(timeout);
        if !responded.swap(true, Ordering::AcqRel) {
            write_bridge_response(&dir, &id, fallback);
        }
    });
}

/// Parse the JSON-encoded value passed to `wry::WebView::evaluate_script_with_callback`.
pub fn parse_webview_eval_json(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(inner)) => serde_json::from_str::<Value>(&inner)
            .unwrap_or_else(|_| json!({ "ok": false, "error": inner })),
        Ok(v) => v,
        Err(err) => json!({ "ok": false, "error": format!("invalid eval output: {err}") }),
    }
}

/// Persistent in-app browser agent runtime (unique animated agent cursor,
/// shadow-DOM-aware snapshots, full actuation, console + dialog telemetry).
/// Injected into every page of the Browser pane through wry's initialization
/// script so the cursor and DOM helpers survive navigations.
pub const AGENT_RUNTIME_JS: &str = include_str!("browser_runtime.js");

/// JS that runs the agent runtime (idempotent) and returns `inspect(opts)`.
pub fn build_inspect_js(opts: &Value) -> String {
    let opts_json = serde_json::to_string(opts).unwrap_or_else(|_| "{}".into());
    format!(
        r#"(function(){{ {runtime}
  try {{ return JSON.stringify(window.__wiggleAgent.inspect({opts})); }}
  catch (err) {{ return JSON.stringify({{ ok: false, error: String(err) }}); }}
}})()"#,
        runtime = AGENT_RUNTIME_JS,
        opts = opts_json
    )
}

/// JS that runs the agent runtime (idempotent) and performs one actuation
/// (`click`, `hover`, `type`, `press`, `select`, `scroll`, `check`, `eval`, ...)
/// driven by the options object built in `handle_ui_bridge_request`.
pub fn build_actuate_js(opts: &Value) -> String {
    let opts_json = serde_json::to_string(opts).unwrap_or_else(|_| "{}".into());
    format!(
        r#"(function(){{ {runtime}
  try {{ return JSON.stringify(window.__wiggleAgent.actuate({opts})); }}
  catch (err) {{ return JSON.stringify({{ ok: false, error: String(err) }}); }}
}})()"#,
        runtime = AGENT_RUNTIME_JS,
        opts = opts_json
    )
}

/// Normalize a bridge `browser_actuate` request into the runtime options object.
/// Accepts the new `params` object as well as the legacy top-level fields.
pub fn actuate_options(req: &Value) -> Value {
    let mut map = serde_json::Map::new();
    let legacy = [
        "kind", "ref_id", "selector", "label", "text", "direction", "amount", "key", "value",
        "option_label", "option_index", "option_text", "expression", "button", "double", "clear",
        "submit", "focus", "window", "max_elements",
    ];
    if let Some(params) = req.get("params").and_then(|v| v.as_object()) {
        for (k, v) in params {
            map.insert(k.clone(), v.clone());
        }
    }
    for field in legacy {
        if let Some(v) = req.get(field) {
            if !map.contains_key(field) {
                map.insert(field.to_string(), v.clone());
            }
        }
    }
    if let Some(ref_id) = map.remove("ref_id") {
        map.entry("ref".to_string()).or_insert(ref_id);
    }
    if !map.contains_key("kind") {
        map.insert("kind".to_string(), serde_json::json!("click"));
    }
    Value::Object(map)
}

pub fn normalize_right_tab(tab_name: &str) -> Option<i32> {
    match tab_name.trim().to_ascii_lowercase().as_str() {
        "browser" | "overview" => Some(0),
        "files" | "file" | "explorer" => Some(1),
        "terminal" | "term" | "shell" => Some(2),
        "changes" | "diff" | "git" => Some(3),
        "usage" | "stats" => Some(4),
        "skills" | "skill" => Some(5),
        _ => None,
    }
}

pub fn validate_http_url(url: &str) -> Result<(), String> {
    BrowserController::validate_url(url)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_double_serialized_webview_json_results() {
        let wrapped = r#""{\"ok\":true,\"url\":\"http://localhost:3000\",\"title\":\"App\"}""#;
        let v = parse_webview_eval_json(wrapped);
        assert_eq!(v["ok"], true);
        assert_eq!(v["url"], "http://localhost:3000");

        let direct = r#"{"ok":true,"title":"Direct"}"#;
        let v2 = parse_webview_eval_json(direct);
        assert_eq!(v2["title"], "Direct");
    }

    #[test]
    fn inspect_and_actuate_js_embed_runtime_and_options() {
        let inspect = build_inspect_js(&json!({ "max_elements": 60 }));
        assert!(inspect.contains("__wiggleAgent.inspect"));
        assert!(inspect.contains("max_elements"));
        assert!(inspect.contains("wg-orbit"));

        let opts = actuate_options(&json!({
            "action": "browser_actuate",
            "kind": "type",
            "ref_id": "e3",
            "text": "hello",
            "params": { "clear": true }
        }));
        assert_eq!(opts["kind"], "type");
        assert_eq!(opts["ref"], "e3");
        assert_eq!(opts["text"], "hello");
        assert_eq!(opts["clear"], true);
        let js = build_actuate_js(&opts);
        assert!(js.contains("__wiggleAgent.actuate"));
        assert!(js.contains("\"hello\""));
    }

    #[test]
    fn maps_right_workbench_tab_names() {
        assert_eq!(normalize_right_tab("browser"), Some(0));
        assert_eq!(normalize_right_tab("files"), Some(1));
        assert_eq!(normalize_right_tab("terminal"), Some(2));
        assert_eq!(normalize_right_tab("changes"), Some(3));
        assert_eq!(normalize_right_tab("skills"), Some(5));
        assert_eq!(normalize_right_tab("unknown"), None);
    }
}
