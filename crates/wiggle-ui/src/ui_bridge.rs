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

/// Self-contained JS snippet that hooks console errors, tags interactive DOM nodes
/// with `data-wiggle-ref="e1"..`, and serializes a compact accessibility tree + excerpt.
pub fn build_inspect_js() -> &'static str {
    r#"(() => {
  try {
    if (!window.__wiggleHooks) {
      window.__wiggleHooks = true;
      window.__wiggleConsoleErrors = [];
      const pushErr = (m) => {
        if (window.__wiggleConsoleErrors.length > 40) window.__wiggleConsoleErrors.shift();
        window.__wiggleConsoleErrors.push(String(m).slice(0, 300));
      };
      const origErr = console.error;
      console.error = function(...a) {
        pushErr(a.map(x => String(x)).join(' '));
        return origErr.apply(console, a);
      };
      window.addEventListener('error', (e) => pushErr(e.message || 'runtime error'));
      window.addEventListener('unhandledrejection', (e) => pushErr(e.reason || 'unhandled rejection'));
    }
    const sel = 'h1,h2,h3,a,button,input,textarea,select,[role="button"],[role="link"]';
    const nodes = Array.from(document.querySelectorAll(sel));
    const lines = [];
    let idx = 0;
    for (const el of nodes) {
      if (idx >= 80) break;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0 && !/^H[1-3]$/.test(el.tagName)) continue;
      idx += 1;
      const ref = 'e' + idx;
      el.setAttribute('data-wiggle-ref', ref);
      const tag = el.tagName.toLowerCase();
      const role = el.getAttribute('role') || (tag === 'a' ? 'link' : tag === 'button' ? 'button' : (tag === 'input' || tag === 'textarea' || tag === 'select') ? 'textbox' : /^h[1-3]$/.test(tag) ? 'heading' : tag);
      const label = (el.innerText || el.value || el.getAttribute('aria-label') || el.getAttribute('placeholder') || el.getAttribute('name') || '').replace(/\s+/g, ' ').trim().slice(0, 80);
      lines.push(`[ref=${ref}] ${role} "${label}"`);
    }
    const text = (document.body ? document.body.innerText : '').replace(/\s+/g, ' ').trim().slice(0, 2500);
    return JSON.stringify({
      ok: true,
      url: String(location.href || ''),
      title: String(document.title || ''),
      tree: lines.join('\n'),
      text,
      consoleErrors: window.__wiggleConsoleErrors || []
    });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err) });
  }
})()"#
}

/// Self-contained JS snippet performing `click`, `type`, or `scroll` inside WebView2
/// and returning an updated DOM snapshot.
pub fn build_actuate_js(kind: &str, ref_id: &str, selector: &str, text: &str, direction: &str) -> String {
    let kind_q = serde_json::to_string(kind).unwrap_or_else(|_| "\"click\"".into());
    let ref_q = serde_json::to_string(ref_id).unwrap_or_else(|_| "\"\"".into());
    let sel_q = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
    let text_q = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let dir_q = serde_json::to_string(direction).unwrap_or_else(|_| "\"down\"".into());
    let inspect = build_inspect_js();
    format!(
        r#"(() => {{
  try {{
    const kind = {kind_q};
    const refId = {ref_q};
    const cssSel = {sel_q};
    const val = {text_q};
    const dir = {dir_q};
    const resolveTarget = () => {{
      if (refId) {{
        const byRef = document.querySelector(`[data-wiggle-ref="${{CSS.escape(refId)}}"]`);
        if (byRef) return byRef;
      }}
      if (cssSel) return document.querySelector(cssSel);
      return null;
    }};
    let message = 'Done';
    if (kind === 'scroll') {{
      const delta = dir === 'up' ? -480 : 480;
      window.scrollBy({{ top: delta, behavior: 'instant' }});
      message = 'Scrolled ' + dir;
    }} else {{
      const el = resolveTarget();
      if (!el) return JSON.stringify({{ ok: false, error: 'Target element not found for actuation' }});
      if (kind === 'click') {{
        el.focus && el.focus();
        el.click();
        message = 'Clicked ' + (refId || cssSel);
      }} else if (kind === 'type') {{
        el.focus && el.focus();
        if ('value' in el) {{
          el.value = val;
          el.dispatchEvent(new Event('input', {{ bubbles: true }}));
          el.dispatchEvent(new Event('change', {{ bubbles: true }}));
        }} else {{
          el.textContent = val;
        }}
        message = 'Typed into ' + (refId || cssSel);
      }}
    }}
    const snap = JSON.parse(({inspect}));
    snap.message = message;
    return JSON.stringify(snap);
  }} catch (err) {{
    return JSON.stringify({{ ok: false, error: String(err) }});
  }}
}})()"#
    )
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
    fn maps_right_workbench_tab_names() {
        assert_eq!(normalize_right_tab("browser"), Some(0));
        assert_eq!(normalize_right_tab("files"), Some(1));
        assert_eq!(normalize_right_tab("terminal"), Some(2));
        assert_eq!(normalize_right_tab("changes"), Some(3));
        assert_eq!(normalize_right_tab("skills"), Some(5));
        assert_eq!(normalize_right_tab("unknown"), None);
    }
}
