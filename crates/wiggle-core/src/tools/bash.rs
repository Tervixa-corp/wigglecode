use crate::plugins::hooks::{read_bounded, strip_sensitive_env};
use crate::providers::ToolDefinition;
use crate::tools::{ToolContext, ToolExecutionResult};
use serde_json::json;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const MAX_STREAM_CAPTURE_BYTES: usize = 64 * 1024;
const MAX_OUTPUT_CHARS: usize = 16_000;

pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "bash".into(),
        description: "Execute a workspace shell command with timeout and captured output.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "command": { "type": "string" },
                "timeout_secs": { "type": "integer" }
            },
            "required": ["command"]
        }),
    }]
}

pub async fn execute(ctx: &ToolContext, args: &serde_json::Value) -> ToolExecutionResult {
    let command = args["command"].as_str().unwrap_or_default().trim();
    if command.is_empty() {
        return ToolExecutionResult {
            ok: false,
            output: "Empty command".into(),
            changed_files: vec![],
        };
    }
    let timeout_secs = args["timeout_secs"].as_u64().unwrap_or(30).clamp(1, 300);

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    strip_sensitive_env(&mut cmd);
    cmd.current_dir(ctx.permissions.workspace_root())
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ToolExecutionResult {
                ok: false,
                output: format!("Failed to spawn command: {e}"),
                changed_files: vec![],
            };
        }
    };
    let Some(mut stdout_pipe) = child.stdout.take() else {
        let _ = child.kill().await;
        return ToolExecutionResult {
            ok: false,
            output: "Failed to capture command stdout".into(),
            changed_files: vec![],
        };
    };
    let Some(mut stderr_pipe) = child.stderr.take() else {
        let _ = child.kill().await;
        return ToolExecutionResult {
            ok: false,
            output: "Failed to capture command stderr".into(),
            changed_files: vec![],
        };
    };

    let run_res = tokio::time::timeout(Duration::from_secs(timeout_secs), async {
        tokio::join!(
            read_bounded(&mut stdout_pipe, MAX_STREAM_CAPTURE_BYTES),
            read_bounded(&mut stderr_pipe, MAX_STREAM_CAPTURE_BYTES),
            child.wait()
        )
    })
    .await;

    match run_res {
        Ok(((stdout_bytes, out_trunc), (stderr_bytes, err_trunc), Ok(status))) => {
            let stdout = String::from_utf8_lossy(&stdout_bytes);
            let stderr = String::from_utf8_lossy(&stderr_bytes);
            let mut combined: String = format!("{stdout}{stderr}").chars().take(MAX_OUTPUT_CHARS).collect();
            if out_trunc || err_trunc || stdout.chars().count() + stderr.chars().count() > MAX_OUTPUT_CHARS {
                combined.push_str("\n[output truncated]");
            }
            ToolExecutionResult {
                ok: status.success(),
                output: combined,
                changed_files: vec![],
            }
        }
        Ok((_, _, Err(e))) => ToolExecutionResult {
            ok: false,
            output: format!("Failed waiting for command: {e}"),
            changed_files: vec![],
        },
        Err(_) => {
            let _ = child.kill().await;
            ToolExecutionResult {
                ok: false,
                output: format!("Command timed out after {timeout_secs}s"),
                changed_files: vec![],
            }
        }
    }
}
