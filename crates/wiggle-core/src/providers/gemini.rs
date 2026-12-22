use crate::providers::{
    estimate_tokens, is_loopback_host, is_same_origin, LlmProvider, LlmRequest, LlmResponse,
    MessageRole, ProviderError, TokenUsage, ToolCall,
};
use async_trait::async_trait;
use reqwest::redirect::Policy;
use reqwest::{header::LOCATION, Client, StatusCode, Url};
use serde_json::json;
use std::time::Duration;
use uuid::Uuid;

pub struct GeminiProvider {
    id: String,
    base_url: String,
    api_key: String,
    client: Client,
}

impl GeminiProvider {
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
}

fn sanitize_gemini_model(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim();
    let bare = trimmed.strip_prefix("models/").unwrap_or(trimmed);
    if bare.is_empty()
        || bare.contains("..")
        || bare.contains(['/', '\\', '?', '#', '\0'])
        || !bare
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err(ProviderError::InvalidResponse(format!(
            "invalid Gemini model identifier: '{raw}'"
        )));
    }
    let mut encoded = String::with_capacity(bare.len());
    for b in bare.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(encoded)
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, ProviderError> {
        let contents: Vec<serde_json::Value> = request
            .messages
            .iter()
            .filter(|m| m.role != MessageRole::System)
            .map(|m| {
                let role = match m.role {
                    MessageRole::Assistant => "model",
                    _ => "user",
                };
                json!({
                    "role": role,
                    "parts": [{ "text": m.content }]
                })
            })
            .collect();

        let mut body = json!({
            "systemInstruction": {
                "parts": [{ "text": request.system_prompt }]
            },
            "contents": contents
        });

        if !request.tools.is_empty() {
            body["tools"] = json!([{
                "functionDeclarations": request.tools.iter().map(|t| json!({
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters
                })).collect::<Vec<_>>()
            }]);
        }

        let model_seg = sanitize_gemini_model(&request.model)?;
        let endpoint = format!("{}/models/{model_seg}:generateContent", self.base_url);
        let initial_url = Url::parse(&endpoint).map_err(|e| {
            ProviderError::NotConfigured(format!("invalid Gemini endpoint URL: {e}"))
        })?;
        let mut current_url = initial_url.clone();
        let mut send_api_key = true;
        let resp = {
            let mut hops = 0usize;
            loop {
                let mut req = self.client.post(current_url.clone()).json(&body);
                if send_api_key && !self.api_key.is_empty() {
                    req = req.header("x-goog-api-key", &self.api_key);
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
                            message: "refused insecure redirect from Gemini endpoint".into(),
                        });
                    }
                    if !is_same_origin(&initial_url, &next) {
                        send_api_key = false;
                    }
                    if matches!(r.status(), StatusCode::SEE_OTHER) {
                        return Err(ProviderError::Api {
                            status: r.status().as_u16(),
                            message: "unexpected 303 redirect from Gemini endpoint".into(),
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
                        "Gemini request failed".to_string()
                    } else {
                        raw_text.trim().to_string()
                    }
                });
            return Err(ProviderError::Api {
                status: status.as_u16(),
                message,
            });
        }
        let data: serde_json::Value = serde_json::from_str(&raw_text)
            .map_err(|e| ProviderError::InvalidResponse(format!("Gemini JSON parse error: {e}")))?;

        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();
        if let Some(parts) = data["candidates"][0]["content"]["parts"].as_array() {
            for p in parts {
                if let Some(t) = p["text"].as_str() {
                    text_parts.push(t.to_string());
                }
                if let Some(fc) = p.get("functionCall") {
                    if let Some(name) = fc["name"].as_str() {
                        tool_calls.push(ToolCall {
                            id: Uuid::new_v4().to_string(),
                            name: name.to_string(),
                            arguments: fc["args"].clone(),
                        });
                    }
                }
            }
        }

        let content = text_parts.join("\n");
        let usage = TokenUsage {
            input_tokens: data["usageMetadata"]["promptTokenCount"]
                .as_u64()
                .unwrap_or_else(|| estimate_tokens(&request.system_prompt)),
            output_tokens: data["usageMetadata"]["candidatesTokenCount"]
                .as_u64()
                .unwrap_or_else(|| estimate_tokens(&content)),
            cache_read_tokens: 0,
        };

        Ok(LlmResponse {
            content,
            thinking: None,
            tool_calls,
            usage,
        })
    }
}
