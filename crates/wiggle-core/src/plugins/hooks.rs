use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const HOOK_TIMEOUT_SECS: u64 = 15;
const MAX_HOOK_OUTPUT_BYTES: usize = 64 * 1024;

pub(crate) fn is_sensitive_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.ends_with("_API_KEY")
        || upper.ends_with("_TOKEN")
        || upper.ends_with("_SECRET")
        || upper.ends_with("_PASSWORD")
        || upper.ends_with("_PRIVATE_KEY")
        || upper.ends_with("_ACCESS_KEY")
        || upper.ends_with("_CREDENTIAL")
        || upper.ends_with("_CREDENTIALS")
        || matches!(
            upper.as_str(),
            "OPENAI_API_KEY"
                | "ANTHROPIC_API_KEY"
                | "GEMINI_API_KEY"
                | "WIGGLE_API_KEY"
                | "OPENROUTER_API_KEY"
                | "DEEPSEEK_API_KEY"
                | "GITHUB_TOKEN"
                | "GH_TOKEN"
                | "AWS_SECRET_ACCESS_KEY"
                | "AWS_SESSION_TOKEN"
                | "SUPABASE_SERVICE_ROLE_KEY"
                | "DATABASE_URL"
        )
}

pub(crate) fn strip_sensitive_env(cmd: &mut Command) {
    for (k, _) in std::env::vars_os() {
        if let Some(name) = k.to_str() {
            if is_sensitive_env_key(name) {
                cmd.env_remove(k);
            }
        }
    }
}

pub(crate) async fn read_bounded(
    reader: &mut (impl AsyncReadExt + Unpin),
    max_bytes: usize,
) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut scratch = [0u8; 4096];
    loop {
        match reader.read(&mut scratch).await {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < max_bytes {
                    let remaining = max_bytes - out.len();
                    if n <= remaining {
                        out.extend_from_slice(&scratch[..n]);
                    } else {
                        out.extend_from_slice(&scratch[..remaining]);
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum HookEvent {
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Notification,
    SubagentStop,
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleHook {
    pub id: String,
    pub event: HookEvent,
    pub matcher: String,
    pub command: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookDecision {
    pub allow: bool,
    pub modified_input: Option<String>,
    pub message: Option<String>,
}

impl Default for HookDecision {
    fn default() -> Self {
        Self {
            allow: true,
            modified_input: None,
            message: None,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct HookRunner {
    pub hooks: Vec<LifecycleHook>,
}

impl HookRunner {
    pub fn new(hooks: Vec<LifecycleHook>) -> Self {
        Self { hooks }
    }

    pub async fn run_event(
        &self,
        event: HookEvent,
        target_name: &str,
        payload_json: &serde_json::Value,
    ) -> HookDecision {
        let mut decision = HookDecision::default();

        for hook in self
            .hooks
            .iter()
            .filter(|h| h.enabled && h.event == event && (h.matcher == "*" || target_name.contains(&h.matcher)))
        {
            let mut cmd = if cfg!(windows) {
                let mut c = Command::new("cmd");
                c.args(["/C", &hook.command]);
                #[cfg(windows)]
                {
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    c.creation_flags(CREATE_NO_WINDOW);
                }
                c
            } else {
                let mut c = Command::new("sh");
                c.args(["-c", &hook.command]);
                c
            };
            strip_sensitive_env(&mut cmd);
            cmd.kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            let fail_closed = event == HookEvent::PreToolUse;
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    if fail_closed {
                        return HookDecision {
                            allow: false,
                            modified_input: None,
                            message: Some(format!("PreToolUse hook '{}' failed to spawn: {e}", hook.id)),
                        };
                    }
                    continue;
                }
            };

            if let Some(mut stdin) = child.stdin.take() {
                let bytes = serde_json::to_vec(payload_json).unwrap_or_default();
                let _ = stdin.write_all(&bytes).await;
                let _ = stdin.shutdown().await;
            }
            let Some(mut stdout_pipe) = child.stdout.take() else {
                let _ = child.kill().await;
                if fail_closed {
                    return HookDecision {
                        allow: false,
                        modified_input: None,
                        message: Some(format!("PreToolUse hook '{}' missing stdout pipe", hook.id)),
                    };
                }
                continue;
            };
            let Some(mut stderr_pipe) = child.stderr.take() else {
                let _ = child.kill().await;
                if fail_closed {
                    return HookDecision {
                        allow: false,
                        modified_input: None,
                        message: Some(format!("PreToolUse hook '{}' missing stderr pipe", hook.id)),
                    };
                }
                continue;
            };

            let run_res = tokio::time::timeout(
                Duration::from_secs(HOOK_TIMEOUT_SECS),
                async {
                    let (out_res, err_res, status_res) = tokio::join!(
                        read_bounded(&mut stdout_pipe, MAX_HOOK_OUTPUT_BYTES),
                        read_bounded(&mut stderr_pipe, MAX_HOOK_OUTPUT_BYTES),
                        child.wait()
                    );
                    (out_res, err_res, status_res)
                },
            )
            .await;

            let ((stdout_bytes, stdout_trunc), (stderr_bytes, _), status_res) = match run_res {
                Ok(tuple) => tuple,
                Err(_) => {
                    let _ = child.kill().await;
                    if fail_closed {
                        return HookDecision {
                            allow: false,
                            modified_input: None,
                            message: Some(format!(
                                "PreToolUse hook '{}' timed out after {HOOK_TIMEOUT_SECS}s",
                                hook.id
                            )),
                        };
                    }
                    continue;
                }
            };

            let status = match status_res {
                Ok(s) => s,
                Err(e) => {
                    if fail_closed {
                        return HookDecision {
                            allow: false,
                            modified_input: None,
                            message: Some(format!("PreToolUse hook '{}' failed: {e}", hook.id)),
                        };
                    }
                    continue;
                }
            };

            if !status.success() {
                let err_msg = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
                decision.allow = false;
                decision.message = Some(if err_msg.is_empty() {
                    format!("Hook '{}' exited with status {}", hook.id, status)
                } else {
                    err_msg
                });
                return decision;
            }

            let stdout = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
            if stdout_trunc && fail_closed {
                return HookDecision {
                    allow: false,
                    modified_input: None,
                    message: Some(format!(
                        "PreToolUse hook '{}' output exceeded size cap",
                        hook.id
                    )),
                };
            }
            if !stdout.is_empty() {
                if let Ok(parsed) = serde_json::from_str::<HookDecision>(&stdout) {
                    if !parsed.allow {
                        return parsed;
                    }
                    if parsed.modified_input.is_some() {
                        decision.modified_input = parsed.modified_input;
                    }
                    if parsed.message.is_some() {
                        decision.message = parsed.message;
                    }
                } else if fail_closed {
                    return HookDecision {
                        allow: false,
                        modified_input: None,
                        message: Some(format!(
                            "PreToolUse hook '{}' returned invalid JSON decision",
                            hook.id
                        )),
                    };
                } else {
                    decision.message = Some(stdout);
                }
            }
        }
        decision
    }
}
