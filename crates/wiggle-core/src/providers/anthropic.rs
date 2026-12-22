use crate::providers::{
    estimate_tokens, is_loopback_host, is_same_origin, ChatMessage, LlmProvider, LlmRequest,
    LlmResponse, MessageRole, ProviderError, TokenUsage, ToolCall,
};
use async_trait::async_trait;
use reqwest::redirect::Policy;
use reqwest::{header::LOCATION, Client, StatusCode, Url};
use serde_json::json;
use std::time::Duration;

pub struct AnthropicProvider {
    id: String,
    base_url: String,
    api_key: String,
    client: Client,
}

impl AnthropicProvider {
    pub fn new(id: impl Into<String>, base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .redirect(Policy::none())
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            id: id.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            client,
        }
    }

    fn convert_messages(messages: &[ChatMessage]) -> Vec<serde_json::Value> {
        messages
            .iter()
            .filter(|m| m.role != MessageRole::System)
            .map(|m| {
                let role = match m.role {
                    MessageRole::Assistant => "assistant",
                    _ => "user",
                };
                if m.role == MessageRole::Tool {
                    json!({
                        "role": "user",
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                            "content": m.content
                        }]
                    })
                } else {
                    json!({
                        "role": role,
                        "content": m.content
                    })
                }
            })
            .collect()
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, ProviderError> {
        let max_tokens = request.max_tokens.unwrap_or(4096);
        let mut body = json!({
            "model": request.model,
            "max_tokens": max_tokens,
            "system": [{
                "type": "text",
                "text": request.system_prompt,
                "cache_control": { "type": "ephemeral" }
            }],
            "messages": Self::convert_messages(&request.messages),
        });

        if !request.tools.is_empty() {
            body["tools"] = json!(request
                .tools
                .iter()
                .map(|t| json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters
                }))
                .collect::<Vec<_>>());
        }

        if request.extended_thinking && max_tokens > 1024 {
            let budget_tokens = 2048.min(max_tokens.saturating_sub(1));
            body["thinking"] = json!({ "type": "enabled", "budget_tokens": budget_tokens });
        }

        let initial_url = Url::parse(&format!("{}/messages", self.base_url)).map_err(|e| {
            ProviderError::NotConfigured(format!("invalid Anthropic endpoint URL: {e}"))
        })?;
        let mut current_url = initial_url.clone();
        let mut send_api_key = true;
        let resp = {
            let mut hops = 0usize;
            loop {
                let mut req = self
                    .client
                    .post(current_url.clone())
                    .header("anthropic-version", "2023-06-01")
                    .header("content-type", "application/json")
                    .json(&body);
                if send_api_key && !self.api_key.is_empty() {
                    req = req.header("x-api-key", &self.api_key);
                }
                let r = req.send().await?;
                if r.status().is_redirection() && hops < 5 {
                    let Some(loc) = r.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                        break r;
                    };
                    let next = current_url.join(loc).map_err(|e| {
                        ProviderError::InvalidResponse(format!("invalid redirect URL: {e}"))
                    })?;
                    let is_safe_scheme = next.scheme() == "https"
                        || (next.scheme() == "http"
                            && next.host_str().is_some_and(is_loopback_host));
                    if !is_safe_scheme {
                        return Err(ProviderError::Api {
                            status: r.status().as_u16(),
                            message: "refused insecure redirect from Anthropic endpoint".into(),
                        });
                    }
                    // Never forward `x-api-key` to a different origin on redirect.
                    if !is_same_origin(&initial_url, &next) {
                        send_api_key = false;
                    }
                    if matches!(r.status(), StatusCode::SEE_OTHER) {
                        return Err(ProviderError::Api {
                            status: r.status().as_u16(),
                            message: "unexpected 303 redirect from Anthropic endpoint".into(),
                        });
                    }
                    current_url = next;
                    hops += 1;
                    continue;
                }
                break r;
            }
        };

        let status = resp.status();
        let raw_text = resp.text().await?;
        if !status.is_success() {
            let message = serde_json::from_str::<serde_json::Value>(&raw_text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(ToString::to_string))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if raw_text.trim().is_empty() {
                        "Anthropic request failed".to_string()
                    } else {
                        raw_text.trim().to_string()
                    }
                });
            return Err(ProviderError::Api {
                status: status.as_u16(),
                message,
            });
        }
        let data: serde_json::Value = serde_json::from_str(&raw_text).map_err(|e| {
            ProviderError::InvalidResponse(format!("Anthropic JSON parse error: {e}"))
        })?;

        let mut text_parts = Vec::new();
        let mut thinking_parts = Vec::new();
        let mut tool_calls = Vec::new();

        if let Some(blocks) = data["content"].as_array() {
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = block["text"].as_str() {
                            text_parts.push(t.to_string());
                        }
                    }
                    Some("thinking") => {
                        if let Some(t) = block["thinking"].as_str() {
                            thinking_parts.push(t.to_string());
                        }
                    }
                    Some("tool_use") => {
                        tool_calls.push(ToolCall {
                            id: block["id"].as_str().unwrap_or_default().to_string(),
                            name: block["name"].as_str().unwrap_or_default().to_string(),
                            arguments: block["input"].clone(),
                        });
                    }
                    _ => {}
                }
            }
        }

        let content = text_parts.join("\n");
        let usage = TokenUsage {
            input_tokens: data["usage"]["input_tokens"]
                .as_u64()
                .unwrap_or_else(|| estimate_tokens(&request.system_prompt)),
            output_tokens: data["usage"]["output_tokens"]
                .as_u64()
                .unwrap_or_else(|| estimate_tokens(&content)),
            cache_read_tokens: data["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(0),
        };

        Ok(LlmResponse {
            content,
            thinking: if thinking_parts.is_empty() {
                None
            } else {
                Some(thinking_parts.join("\n"))
            },
            tool_calls,
            usage,
        })
    }
}
