use crate::providers::{
    estimate_tokens, LlmProvider, LlmRequest, LlmResponse, MessageRole, ProviderError,
    StreamChunk, TokenUsage, ToolCall,
};
use async_trait::async_trait;
use futures::StreamExt;
use reqwest::header::HeaderMap;
use reqwest::Client;
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::mpsc;

/// Parsed rate-limit and routing headers from an OpenAI-compatible / Kilo response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RateLimitHeaders {
    pub retry_after_secs: Option<u64>,
    pub retry_after_ms: Option<u64>,
    pub ratelimit_reset: Option<String>,
    pub resolved_model: Option<String>,
}

impl RateLimitHeaders {
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let get_str = |name: &str| -> Option<String> {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };

        let retry_after_secs = get_str("retry-after").and_then(|s| s.parse::<u64>().ok());
        let retry_after_ms = get_str("retry-after-ms").and_then(|s| s.parse::<u64>().ok());
        let ratelimit_reset = get_str("x-ratelimit-reset")
            .or_else(|| get_str("x-ratelimit-reset-requests"))
            .or_else(|| get_str("ratelimit-reset"));
        let resolved_model = get_str("x-kilo-resolved-model");

        Self {
            retry_after_secs,
            retry_after_ms,
            ratelimit_reset,
            resolved_model,
        }
    }

    pub fn effective_retry_after_secs(&self) -> Option<u64> {
        self.retry_after_secs
            .or_else(|| self.retry_after_ms.map(|ms| ms.div_ceil(1000).max(1)))
    }

    pub fn format_summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(secs) = self.effective_retry_after_secs() {
            parts.push(format!("retry-after={secs}s"));
        } else if let Some(ms) = self.retry_after_ms {
            parts.push(format!("retry-after-ms={ms}"));
        }
        if let Some(reset) = &self.ratelimit_reset {
            parts.push(format!("x-ratelimit-reset={reset}"));
        }
        if let Some(model) = &self.resolved_model {
            parts.push(format!("resolved-model={model}"));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(", "))
        }
    }
}

const MAX_SSE_LINE_BYTES: usize = 8 * 1024 * 1024;
const PROTECTED_BODY_KEYS: &[&str] = &["model", "messages", "stream", "tools"];

pub struct OpenAiCompatProvider {
    id: String,
    base_url: String,
    api_key: String,
    client: Client,
    extra_headers: Vec<(String, String)>,
}

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments_raw: String,
    arguments_obj: Option<serde_json::Value>,
}

fn extract_reasoning_text(obj: &serde_json::Value) -> Option<String> {
    if let Some(s) = obj.get("reasoning_content").and_then(|v| v.as_str()) {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(s) = obj.get("reasoning").and_then(|v| v.as_str()) {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(arr) = obj.get("reasoning_details").and_then(|v| v.as_array()) {
        let mut combined = String::new();
        for item in arr {
            if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                combined.push_str(t);
            }
        }
        if !combined.is_empty() {
            return Some(combined);
        }
    }
    None
}

fn parse_usage_json(usage: &serde_json::Value) -> Option<TokenUsage> {
    let obj = usage.as_object()?;
    let input_tokens = obj.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let output_tokens = obj
        .get("completion_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cache_read_tokens = obj
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64())
        .or_else(|| obj.get("cache_read_input_tokens").and_then(|v| v.as_u64()))
        .unwrap_or(0);
    if input_tokens == 0 && output_tokens == 0 && cache_read_tokens == 0 {
        return None;
    }
    Some(TokenUsage {
        input_tokens,
        output_tokens,
        cache_read_tokens,
    })
}

fn parse_error_message(raw: &str, fallback: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(msg) = val
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return msg.to_string();
        }
        if let Some(err_str) = val
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return err_str.to_string();
        }
        if let Some(msg) = val
            .get("message")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return msg.to_string();
        }
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn format_api_error_with_headers(
    status: u16,
    raw_body: &str,
    fallback: &str,
    headers: &RateLimitHeaders,
) -> ProviderError {
    let mut message = parse_error_message(raw_body, fallback);
    if let Some(summary) = headers.format_summary() {
        message = format!("{message} [{summary}]");
    }
    ProviderError::Api { status, message }
}

fn extract_inband_error(parsed: &serde_json::Value) -> Option<(u16, String)> {
    let err_val = parsed
        .get("error")
        .filter(|v| !v.is_null())
        .or_else(|| parsed.pointer("/choices/0/error").filter(|v| !v.is_null()))?;

    let status = err_val
        .get("code")
        .and_then(|v| v.as_u64())
        .or_else(|| err_val.get("status").and_then(|v| v.as_u64()))
        .and_then(|c| u16::try_from(c).ok())
        .filter(|c| *c >= 400)
        .unwrap_or(502);

    let msg = err_val
        .get("message")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            err_val
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| err_val.to_string());

    Some((status, msg))
}

fn parse_tool_arguments(
    raw_str: Option<&str>,
    obj_val: Option<&serde_json::Value>,
) -> serde_json::Value {
    if let Some(obj) = obj_val {
        if obj.is_object() {
            return obj.clone();
        }
    }
    let Some(raw) = raw_str else {
        return json!({});
    };
    if raw.trim().is_empty() {
        return json!({});
    }
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(val) if val.is_object() => val,
        Ok(serde_json::Value::String(inner)) => {
            if let Ok(inner_val) = serde_json::from_str::<serde_json::Value>(&inner) {
                if inner_val.is_object() {
                    return inner_val;
                }
            }
            json!({
                "__tool_args_error": "Expected JSON object for tool arguments",
                "__raw_arguments": raw
            })
        }
        Ok(_) => json!({
            "__tool_args_error": "Expected JSON object for tool arguments",
            "__raw_arguments": raw
        }),
        Err(err) => json!({
            "__tool_args_error": format!("Invalid JSON tool arguments: {err}"),
            "__raw_arguments": raw
        }),
    }
}

struct SseAccum {
    content: String,
    thinking: String,
    partial_tools: BTreeMap<usize, PartialToolCall>,
    reported_usage: Option<TokenUsage>,
    saw_done: bool,
    saw_any_sse_data: bool,
}

impl SseAccum {
    fn new() -> Self {
        Self {
            content: String::new(),
            thinking: String::new(),
            partial_tools: BTreeMap::new(),
            reported_usage: None,
            saw_done: false,
            saw_any_sse_data: false,
        }
    }

    async fn process_line(
        &mut self,
        raw_bytes: &[u8],
        tx: &mpsc::Sender<StreamChunk>,
        headers: &RateLimitHeaders,
    ) -> Result<(), ProviderError> {
        let decoded = String::from_utf8_lossy(raw_bytes);
        let line = decoded.trim();
        if line.is_empty() || line.starts_with(':') {
            return Ok(());
        }

        if let Some(data_line) = line.strip_prefix("data:") {
            self.saw_any_sse_data = true;
            let payload_str = data_line.trim();
            if payload_str == "[DONE]" {
                self.saw_done = true;
                return Ok(());
            }
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(payload_str) {
                if let Some((status, msg)) = extract_inband_error(&parsed) {
                    let message = match headers.format_summary() {
                        Some(summary) => format!("{msg} [{summary}]"),
                        None => msg,
                    };
                    return Err(ProviderError::Api { status, message });
                }
                if let Some(u) = parse_usage_json(&parsed["usage"]) {
                    self.reported_usage = Some(u);
                }
                let delta = &parsed["choices"][0]["delta"];
                if let Some(reason) = extract_reasoning_text(delta) {
                    self.thinking.push_str(&reason);
                    let _ = tx.send(StreamChunk::Thinking { text: reason }).await;
                }
                if let Some(text) = delta.get("content").and_then(|v| v.as_str()) {
                    if !text.is_empty() {
                        self.content.push_str(text);
                        let _ = tx
                            .send(StreamChunk::Delta {
                                text: text.to_string(),
                            })
                            .await;
                    }
                }
                if let Some(tc_arr) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                    for (fallback_idx, tc) in tc_arr.iter().enumerate() {
                        let idx = tc
                            .get("index")
                            .and_then(|v| v.as_u64())
                            .map(|v| v as usize)
                            .unwrap_or(fallback_idx);
                        let entry = self.partial_tools.entry(idx).or_default();
                        if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                            if !id.is_empty() {
                                entry.id = id.to_string();
                            }
                        }
                        if let Some(func) = tc.get("function") {
                            if let Some(name) = func.get("name").and_then(|v| v.as_str()) {
                                if !name.is_empty() {
                                    entry.name.push_str(name);
                                }
                            }
                            if let Some(args) = func.get("arguments") {
                                if let Some(s) = args.as_str() {
                                    entry.arguments_raw.push_str(s);
                                } else if args.is_object() {
                                    entry.arguments_obj = Some(args.clone());
                                }
                            }
                        }
                    }
                }
            }
            return Ok(());
        }

        // Catch proxies/gateways that return raw JSON `{"error": ...}` with HTTP 200 and no `data:` prefix.
        if !self.saw_any_sse_data && line.starts_with('{') {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some((status, msg)) = extract_inband_error(&parsed) {
                    let message = match headers.format_summary() {
                        Some(summary) => format!("{msg} [{summary}]"),
                        None => msg,
                    };
                    return Err(ProviderError::Api { status, message });
                }
            }
        }
        Ok(())
    }
}

impl OpenAiCompatProvider {
    pub fn new(id: impl Into<String>, base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(120))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            id: id.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            client,
            extra_headers: Vec::new(),
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.push((name.into(), value.into()));
        self
    }

    fn apply_headers(&self, mut builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if !self.api_key.is_empty() {
            builder = builder.bearer_auth(&self.api_key);
        }
        for (k, v) in &self.extra_headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        builder
    }

    fn build_payload(
        &self,
        request: &LlmRequest,
        stream: bool,
        extra_body: Option<&serde_json::Value>,
    ) -> serde_json::Value {
        let mut msgs = vec![json!({
            "role": "system",
            "content": request.system_prompt
        })];

        for m in &request.messages {
            if m.role == MessageRole::System {
                continue;
            }
            let role = match m.role {
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
                MessageRole::Tool => "tool",
                MessageRole::System => "system",
            };
            let content_val = if m.role == MessageRole::User && !m.image_urls.is_empty() {
                let mut parts = Vec::with_capacity(1 + m.image_urls.len());
                if !m.content.is_empty() {
                    parts.push(json!({
                        "type": "text",
                        "text": m.content
                    }));
                }
                for url in &m.image_urls {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": url }
                    }));
                }
                json!(parts)
            } else {
                json!(m.content)
            };
            let mut obj = json!({
                "role": role,
                "content": content_val
            });
            if let Some(tc_id) = &m.tool_call_id {
                obj["tool_call_id"] = json!(tc_id);
            }
            if !m.tool_calls.is_empty() {
                obj["tool_calls"] = json!(m
                    .tool_calls
                    .iter()
                    .map(|tc| json!({
                        "id": tc.id,
                        "type": "function",
                        "function": {
                            "name": tc.name,
                            "arguments": tc.arguments.to_string()
                        }
                    }))
                    .collect::<Vec<_>>());
            }
            msgs.push(obj);
        }

        let mut payload = json!({
            "model": request.model,
            "messages": msgs,
            "stream": stream
        });

        if let Some(temp) = request.temperature {
            payload["temperature"] = json!(temp);
        }
        if let Some(max_tok) = request.max_tokens {
            payload["max_tokens"] = json!(max_tok);
        }
        if !request.tools.is_empty() {
            payload["tools"] = json!(request
                .tools
                .iter()
                .map(|t| json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    }
                }))
                .collect::<Vec<_>>());
        }
        if let (Some(dst), Some(src)) = (
            payload.as_object_mut(),
            extra_body.and_then(|v| v.as_object()),
        ) {
            for (k, v) in src {
                if PROTECTED_BODY_KEYS.contains(&k.as_str()) {
                    continue;
                }
                dst.insert(k.clone(), v.clone());
            }
        }
        payload
    }

    /// Fetch raw model descriptors from `GET {base_url}/models`.
    pub async fn fetch_models(&self, timeout: Duration) -> Result<Vec<serde_json::Value>, ProviderError> {
        let builder = self
            .client
            .get(format!("{}/models", self.base_url))
            .timeout(timeout)
            .header("Accept", "application/json");
        let resp = self.apply_headers(builder).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(ProviderError::Api {
                status: status.as_u16(),
                message: parse_error_message(&text, "Model discovery failed"),
            });
        }
        let val: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::InvalidResponse(format!("models JSON parse error: {e}")))?;
        if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
            return Ok(arr.clone());
        }
        if let Some(arr) = val.as_array() {
            return Ok(arr.clone());
        }
        Err(ProviderError::InvalidResponse(
            "expected 'data' array from /models endpoint".to_string(),
        ))
    }

    /// Send a non-streaming chat completion request with optional gateway-specific JSON fields.
    pub async fn complete_with_extra(
        &self,
        request: &LlmRequest,
        extra_body: Option<&serde_json::Value>,
    ) -> Result<LlmResponse, ProviderError> {
        let payload = self.build_payload(request, false, extra_body);
        let builder = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .timeout(Duration::from_secs(180))
            .header("Content-Type", "application/json");
        let resp = self.apply_headers(builder).json(&payload).send().await?;
        let status = resp.status();
        let rl_headers = RateLimitHeaders::from_headers(resp.headers());
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(format_api_error_with_headers(
                status.as_u16(),
                &text,
                "OpenAI-compatible request failed",
                &rl_headers,
            ));
        }

        let data: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::InvalidResponse(format!("completion JSON parse error: {e}")))?;
        if let Some((err_status, err_msg)) = extract_inband_error(&data) {
            return Err(ProviderError::Api {
                status: err_status,
                message: match rl_headers.format_summary() {
                    Some(summary) => format!("{err_msg} [{summary}]"),
                    None => err_msg,
                },
            });
        }

        let choice = &data["choices"][0]["message"];
        let content = choice["content"].as_str().unwrap_or_default().to_string();
        let thinking = extract_reasoning_text(choice);
        let mut tool_calls = Vec::new();
        if let Some(arr) = choice["tool_calls"].as_array() {
            for (idx, tc) in arr.iter().enumerate() {
                let fn_args = &tc["function"]["arguments"];
                let args = parse_tool_arguments(fn_args.as_str(), Some(fn_args));
                let id = tc["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("call_{idx}"));
                tool_calls.push(ToolCall {
                    id,
                    name: tc["function"]["name"].as_str().unwrap_or_default().to_string(),
                    arguments: args,
                });
            }
        }

        let usage = parse_usage_json(&data["usage"]).unwrap_or_else(|| TokenUsage {
            input_tokens: estimate_tokens(&request.system_prompt),
            output_tokens: estimate_tokens(&content),
            cache_read_tokens: 0,
        });

        Ok(LlmResponse {
            content,
            thinking,
            tool_calls,
            usage,
        })
    }

    /// Stream chat completions with optional gateway-specific JSON fields merged into the request body.
    pub async fn stream_with_extra(
        &self,
        request: &LlmRequest,
        extra_body: Option<&serde_json::Value>,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<LlmResponse, ProviderError> {
        self.stream_with_extra_and_headers(request, extra_body, tx)
            .await
            .0
    }

    /// Stream chat completions and return parsed rate-limit / resolved-model HTTP headers alongside the result.
    pub async fn stream_with_extra_and_headers(
        &self,
        request: &LlmRequest,
        extra_body: Option<&serde_json::Value>,
        tx: mpsc::Sender<StreamChunk>,
    ) -> (Result<LlmResponse, ProviderError>, RateLimitHeaders) {
        let payload = self.build_payload(request, true, extra_body);
        let builder = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .timeout(Duration::from_secs(600))
            .header("Content-Type", "application/json");
        let resp = match self.apply_headers(builder).json(&payload).send().await {
            Ok(r) => r,
            Err(e) => return (Err(ProviderError::Http(e)), RateLimitHeaders::default()),
        };
        let status = resp.status();
        let rl_headers = RateLimitHeaders::from_headers(resp.headers());
        if !status.is_success() {
            let text = match resp.text().await {
                Ok(t) => t,
                Err(e) => return (Err(ProviderError::Http(e)), rl_headers),
            };
            return (
                Err(format_api_error_with_headers(
                    status.as_u16(),
                    &text,
                    "OpenAI-compatible stream request failed",
                    &rl_headers,
                )),
                rl_headers,
            );
        }

        let mut acc = SseAccum::new();
        let mut byte_stream = resp.bytes_stream();
        // Accumulate raw bytes per SSE line before UTF-8 decoding so multi-byte codepoints never split across chunks.
        let mut byte_buf: Vec<u8> = Vec::new();

        while !acc.saw_done {
            let Some(chunk) = byte_stream.next().await else {
                break;
            };
            let bytes = match chunk {
                Ok(b) => b,
                Err(e) => return (Err(ProviderError::Http(e)), rl_headers),
            };
            if byte_buf.len().saturating_add(bytes.len()) > MAX_SSE_LINE_BYTES {
                return (
                    Err(ProviderError::InvalidResponse(
                        "SSE buffer exceeded maximum line size limit".to_string(),
                    )),
                    rl_headers,
                );
            }
            byte_buf.extend_from_slice(&bytes);
            while let Some(nl) = byte_buf.iter().position(|&b| b == b'\n') {
                let mut line_bytes: Vec<u8> = byte_buf.drain(..=nl).collect();
                if line_bytes.last() == Some(&b'\n') {
                    line_bytes.pop();
                }
                if line_bytes.last() == Some(&b'\r') {
                    line_bytes.pop();
                }
                if let Err(err) = acc.process_line(&line_bytes, &tx, &rl_headers).await {
                    return (Err(err), rl_headers);
                }
                if acc.saw_done {
                    break;
                }
            }
        }

        // Flush a final SSE or error line at EOF even if the server omitted the trailing '\n'.
        if !acc.saw_done && !byte_buf.is_empty() {
            if let Err(err) = acc.process_line(&byte_buf, &tx, &rl_headers).await {
                return (Err(err), rl_headers);
            }
        }

        let mut tool_calls = Vec::with_capacity(acc.partial_tools.len());
        for (idx, partial) in acc.partial_tools {
            if partial.name.trim().is_empty() {
                continue;
            }
            let id = if partial.id.is_empty() {
                format!("call_{idx}")
            } else {
                partial.id
            };
            let arguments = parse_tool_arguments(
                Some(&partial.arguments_raw),
                partial.arguments_obj.as_ref(),
            );
            let tc = ToolCall {
                id,
                name: partial.name,
                arguments,
            };
            let _ = tx.send(StreamChunk::ToolCall(tc.clone())).await;
            tool_calls.push(tc);
        }

        let usage = acc.reported_usage.unwrap_or_else(|| TokenUsage {
            input_tokens: estimate_tokens(&request.system_prompt),
            output_tokens: estimate_tokens(&acc.content) + estimate_tokens(&acc.thinking),
            cache_read_tokens: 0,
        });
        let _ = tx
            .send(StreamChunk::Done {
                usage: usage.clone(),
            })
            .await;

        let res = Ok(LlmResponse {
            content: acc.content,
            thinking: if acc.thinking.is_empty() {
                None
            } else {
                Some(acc.thinking)
            },
            tool_calls,
            usage,
        });
        (res, rl_headers)
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, ProviderError> {
        self.complete_with_extra(request, None).await
    }

    async fn stream(
        &self,
        request: &LlmRequest,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<LlmResponse, ProviderError> {
        self.stream_with_extra(request, None, tx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_reasoning_without_duplicating_details() {
        let delta = json!({
            "reasoning": "step 1",
            "reasoning_details": [{"type": "reasoning.text", "text": "step 1"}]
        });
        assert_eq!(extract_reasoning_text(&delta).as_deref(), Some("step 1"));

        let delta_rc = json!({
            "reasoning_content": "alpha",
            "reasoning": "beta"
        });
        assert_eq!(extract_reasoning_text(&delta_rc).as_deref(), Some("alpha"));
    }

    #[test]
    fn parses_usage_with_cached_tokens() {
        let u = json!({
            "prompt_tokens": 120,
            "completion_tokens": 45,
            "prompt_tokens_details": { "cached_tokens": 80 }
        });
        let parsed = parse_usage_json(&u).expect("usage");
        assert_eq!(parsed.input_tokens, 120);
        assert_eq!(parsed.output_tokens, 45);
        assert_eq!(parsed.cache_read_tokens, 80);
    }

    #[test]
    fn parses_rate_limit_and_resolved_model_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("Retry-After", "45".parse().unwrap());
        headers.insert("retry-after-ms", "45000".parse().unwrap());
        headers.insert("x-ratelimit-reset", "1797245887".parse().unwrap());
        headers.insert("X-Kilo-Resolved-Model", "reflection/beam-contributor".parse().unwrap());

        let rl = RateLimitHeaders::from_headers(&headers);
        assert_eq!(rl.retry_after_secs, Some(45));
        assert_eq!(rl.retry_after_ms, Some(45000));
        assert_eq!(rl.ratelimit_reset.as_deref(), Some("1797245887"));
        assert_eq!(rl.resolved_model.as_deref(), Some("reflection/beam-contributor"));
        let summary = rl.format_summary().expect("summary");
        assert!(summary.contains("retry-after=45s"));
        assert!(summary.contains("x-ratelimit-reset=1797245887"));
        assert!(summary.contains("resolved-model=reflection/beam-contributor"));
    }

    #[test]
    fn invalid_tool_arguments_preserve_raw_and_error() {
        let parsed = parse_tool_arguments(Some("{\"path\": \"broken"), None);
        assert_eq!(parsed["__raw_arguments"], "{\"path\": \"broken");
        assert!(parsed["__tool_args_error"]
            .as_str()
            .is_some_and(|s| s.contains("Invalid JSON tool arguments")));
        assert!(parse_tool_arguments(Some("{\"path\":\"ok.txt\"}"), None)["path"] == "ok.txt");
    }

    #[tokio::test]
    async fn sse_preserves_split_multibyte_utf8_and_flushes_eof_without_newline() {
        let (tx, _rx) = mpsc::channel(16);
        let mut acc = SseAccum::new();
        let headers = RateLimitHeaders::default();

        // Simulate assembling an SSE line containing 4-byte UTF-8 emoji '🚀' split across TCP reads.
        let full_line = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"Hi 🚀\"}}}}]}}"
        );
        let bytes = full_line.as_bytes();
        let split_at = bytes.len() - 6; // splits inside/near multi-byte char before trailing quotes
        let mut buf = Vec::new();
        buf.extend_from_slice(&bytes[..split_at]);
        buf.extend_from_slice(&bytes[split_at..]);
        // EOF flush without trailing '\n'
        acc.process_line(&buf, &tx, &headers).await.expect("eof flush");
        assert_eq!(acc.content, "Hi 🚀");
    }

    #[tokio::test]
    async fn sse_surfaces_inband_error_json() {
        let (tx, _rx) = mpsc::channel(16);
        let mut acc = SseAccum::new();
        let mut headers = RateLimitHeaders::default();
        headers.retry_after_secs = Some(30);

        let line = br#"data: {"error":{"code":429,"message":"Rate limit exceeded"}}"#;
        let err = acc
            .process_line(line, &tx, &headers)
            .await
            .expect_err("in-band SSE error must surface");
        match err {
            ProviderError::Api { status, message } => {
                assert_eq!(status, 429);
                assert!(message.contains("Rate limit exceeded"));
                assert!(message.contains("retry-after=30s"));
            }
            other => panic!("expected ProviderError::Api, got {other:?}"),
        }
    }

    #[test]
    fn build_payload_serializes_image_urls_only_when_present() {
        use crate::providers::ChatMessage;

        let provider = OpenAiCompatProvider::new("test", "http://127.0.0.1:9/v1", "");
        let data_url = "data:image/png;base64,iVBORw0KGgo=";
        let req = LlmRequest {
            model: "nvidia/nemotron-3.5-super-vl:free".to_string(),
            system_prompt: "sys".to_string(),
            messages: vec![
                ChatMessage {
                    role: MessageRole::User,
                    content: "plain text".to_string(),
                    tool_call_id: None,
                    tool_calls: Vec::new(),
                    image_urls: Vec::new(),
                },
                ChatMessage {
                    role: MessageRole::User,
                    content: "Describe this".to_string(),
                    tool_call_id: None,
                    tool_calls: Vec::new(),
                    image_urls: vec![data_url.to_string()],
                },
            ],
            tools: Vec::new(),
            temperature: None,
            max_tokens: None,
            extended_thinking: false,
        };

        let payload = provider.build_payload(&req, false, None);
        assert_eq!(payload["messages"][1]["content"], json!("plain text"));
        assert_eq!(
            payload["messages"][2]["content"],
            json!([
                { "type": "text", "text": "Describe this" },
                { "type": "image_url", "image_url": { "url": data_url } }
            ])
        );

        let serialized_text = serde_json::to_string(&req.messages[0]).expect("serialize text");
        assert!(!serialized_text.contains("image_urls"));
        let legacy: ChatMessage = serde_json::from_str(r#"{"role":"user","content":"old"}"#)
            .expect("deserialize legacy");
        assert!(legacy.image_urls.is_empty());
    }
}
