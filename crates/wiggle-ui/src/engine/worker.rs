//! Owns the OpenCode ACP child process off the UI thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use super::acp::{Engine, EngineEvent, PermissionChoice, SessionConfigState};

static GLOBAL_BRIDGE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn register_bridge_dir(dir: PathBuf) {
    let _ = GLOBAL_BRIDGE_DIR.set(dir);
}

pub fn active_bridge_dir() -> Option<PathBuf> {
    GLOBAL_BRIDGE_DIR.get().cloned()
}

#[derive(Debug, Clone)]
pub enum InitialSession {
    New {
        workspace: PathBuf,
        model: Option<String>,
    },
    Load {
        session_id: String,
        workspace: PathBuf,
        model: Option<String>,
    },
    Fork {
        from_session_id: String,
        workspace: PathBuf,
        model: Option<String>,
    },
}

fn apply_optional_model(
    engine: &mut Engine,
    model: Option<&str>,
    config: &mut SessionConfigState,
) {
    let chosen = model.and_then(|req| {
        if config.models.is_empty() || config.models.iter().any(|m| m.value == req) {
            Some(req.to_string())
        } else if req.starts_with("opencode/") {
            config
                .models
                .iter()
                .find(|m| m.value.starts_with("opencode/") && m.value.contains("free"))
                .or_else(|| config.models.iter().find(|m| m.value.starts_with("opencode/")))
                .map(|m| m.value.clone())
        } else {
            Some(req.to_string())
        }
    });
    if let Some(model) = chosen {
        if let Ok(updated) = engine.set_model(&model) {
            if !updated.models.is_empty() {
                *config = updated;
            } else {
                config.current_model = model;
            }
        }
    }
}

pub enum Command {
    Prompt {
        text: String,
        attachments: Vec<PathBuf>,
    },
    Steer {
        text: String,
        attachments: Vec<PathBuf>,
    },
    Cancel,
    AnswerPermission {
        request_id: u64,
        choice: PermissionChoice,
    },
    AnswerPermissionOption {
        request_id: u64,
        option_id: String,
    },
    AnswerPermissionText {
        request_id: u64,
        text: String,
    },
    SetConfig {
        config_id: String,
        value: String,
    },
    DeleteSession {
        session_id: String,
    },
}

pub struct EngineWorker {
    commands: Sender<Command>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    shutdown: Arc<AtomicBool>,
}

impl Drop for EngineWorker {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

impl EngineWorker {
    pub fn start(workspace: PathBuf, model: Option<String>) -> EngineWorker {
        Self::start_with(InitialSession::New { workspace, model })
    }

    pub fn start_with(init: InitialSession) -> EngineWorker {
        let (command_tx, command_rx) = channel::<Command>();
        let events = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let queue = events.clone();
        let shutdown_flag = shutdown.clone();
        std::thread::spawn(move || {
            let initial_ws = match &init {
                InitialSession::New { workspace, .. }
                | InitialSession::Load { workspace, .. }
                | InitialSession::Fork { workspace, .. } => workspace.clone(),
            };
            let mut engine = match Engine::start_with_options(
                &initial_ws,
                shutdown_flag.clone(),
                active_bridge_dir(),
            ) {
                Ok(engine) => engine,
                Err(err) => {
                    if !shutdown_flag.load(Ordering::Acquire) {
                        queue
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .push(EngineEvent::Failed(err));
                    }
                    return;
                }
            };

            if shutdown_flag.load(Ordering::Acquire) {
                return;
            }

            if let Ok(sessions) = engine.list_sessions(&initial_ws) {
                queue
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(EngineEvent::SessionsListed(sessions));
            }

            match init {
                InitialSession::New { workspace, model } => {
                    match engine.new_session(&workspace) {
                        Ok((session_id, mut config)) => {
                            apply_optional_model(&mut engine, model.as_deref(), &mut config);
                            queue
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .push(EngineEvent::SessionReady {
                                    session_id,
                                    config,
                                    replayed: false,
                                });
                        }
                        Err(err) => {
                            if !shutdown_flag.load(Ordering::Acquire) {
                                queue
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                                    .push(EngineEvent::Failed(err));
                            }
                        }
                    }
                }
                InitialSession::Load {
                    session_id,
                    workspace,
                    model,
                } => match engine.load_session(&session_id, &workspace) {
                    Ok(mut config) => {
                        while let Some(event) = engine.try_event() {
                            queue
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .push(event);
                        }
                        apply_optional_model(&mut engine, model.as_deref(), &mut config);
                        queue
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .push(EngineEvent::SessionReady {
                                session_id,
                                config,
                                replayed: true,
                            });
                    }
                    Err(err) => {
                        if !shutdown_flag.load(Ordering::Acquire) {
                            queue
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .push(EngineEvent::SessionLoadFailed(format!(
                                    "session load · {err}"
                                )));
                        }
                    }
                },
                InitialSession::Fork {
                    from_session_id,
                    workspace,
                    model,
                } => {
                    let res = engine
                        .fork_session(&from_session_id, &workspace)
                        .or_else(|_| engine.new_session(&workspace));
                    match res {
                        Ok((session_id, mut config)) => {
                            apply_optional_model(&mut engine, model.as_deref(), &mut config);
                            queue
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .push(EngineEvent::SessionReady {
                                    session_id,
                                    config,
                                    replayed: false,
                                });
                        }
                        Err(err) => {
                            if !shutdown_flag.load(Ordering::Acquire) {
                                queue
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                                    .push(EngineEvent::Failed(err));
                            }
                        }
                    }
                }
            }

            loop {
                if shutdown_flag.load(Ordering::Acquire) {
                    return;
                }
                while let Some(event) = engine.try_event() {
                    let exited = matches!(event, EngineEvent::Exited);
                    queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(event);
                    if exited {
                        return;
                    }
                }
                match command_rx.recv_timeout(std::time::Duration::from_millis(25)) {
                    Ok(Command::Prompt { text, attachments }) => {
                        if let Err(err) = engine.prompt_with_attachments(&text, &attachments) {
                            queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(EngineEvent::Failed(err));
                        }
                    }
                    Ok(Command::Steer { text, attachments }) => {
                        match engine.steer_with_attachments(&text, &attachments) {
                            Ok(true) => {}
                            Ok(false) => {
                                let _ = engine.cancel();
                                if let Err(err) = engine.prompt_with_attachments(&text, &attachments) {
                                    queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(EngineEvent::Failed(err));
                                }
                            }
                            Err(err) => {
                                queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(EngineEvent::Diagnostic(format!("steer · {err}")));
                            }
                        }
                    }
                    Ok(Command::Cancel) => {
                        let _ = engine.cancel();
                    }
                    Ok(Command::AnswerPermission { request_id, choice }) => {
                        if let Err(err) = engine.answer_permission(request_id, choice) {
                            queue
                                .lock()
                                .unwrap()
                                .push(EngineEvent::Diagnostic(format!("permission · {err}")));
                        }
                    }
                    Ok(Command::AnswerPermissionOption {
                        request_id,
                        option_id,
                    }) => {
                        if let Err(err) = engine.answer_permission_option(request_id, &option_id) {
                            queue
                                .lock()
                                .unwrap()
                                .push(EngineEvent::Diagnostic(format!("question · {err}")));
                        }
                    }
                    Ok(Command::AnswerPermissionText { request_id, text }) => {
                        if let Err(err) = engine.answer_permission_text(request_id, &text) {
                            queue
                                .lock()
                                .unwrap()
                                .push(EngineEvent::Diagnostic(format!("question · {err}")));
                        }
                    }
                    Ok(Command::SetConfig { config_id, value }) => {
                        match engine.set_config_option(&config_id, &value) {
                            Ok(config) => {
                                if !config.models.is_empty()
                                    || !config.efforts.is_empty()
                                    || !config.modes.is_empty()
                                {
                                    queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(EngineEvent::ConfigUpdated(config));
                                }
                            }
                            Err(err) => {
                                queue
                                    .lock()
                                    .unwrap()
                                    .push(EngineEvent::Diagnostic(format!("{config_id} · {err}")));
                            }
                        }
                    }
                    Ok(Command::DeleteSession { session_id }) => {
                        let _ = engine.delete_session(&session_id);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        EngineWorker {
            commands: command_tx,
            events,
            shutdown,
        }
    }

    pub fn prompt(&self, text: impl Into<String>, attachments: Vec<PathBuf>) {
        let _ = self.commands.send(Command::Prompt {
            text: text.into(),
            attachments,
        });
    }

    pub fn steer(&self, text: impl Into<String>, attachments: Vec<PathBuf>) {
        let _ = self.commands.send(Command::Steer {
            text: text.into(),
            attachments,
        });
    }

    pub fn cancel(&self) {
        let _ = self.commands.send(Command::Cancel);
    }

    pub fn answer_permission(&self, request_id: u64, choice: PermissionChoice) {
        let _ = self
            .commands
            .send(Command::AnswerPermission { request_id, choice });
    }

    pub fn answer_permission_option(&self, request_id: u64, option_id: impl Into<String>) {
        let _ = self.commands.send(Command::AnswerPermissionOption {
            request_id,
            option_id: option_id.into(),
        });
    }

    pub fn answer_permission_text(&self, request_id: u64, text: impl Into<String>) {
        let _ = self.commands.send(Command::AnswerPermissionText {
            request_id,
            text: text.into(),
        });
    }

    pub fn set_config(&self, config_id: impl Into<String>, value: impl Into<String>) {
        let _ = self.commands.send(Command::SetConfig {
            config_id: config_id.into(),
            value: value.into(),
        });
    }

    pub fn delete_session(&self, session_id: impl Into<String>) {
        let _ = self.commands.send(Command::DeleteSession {
            session_id: session_id.into(),
        });
    }

    pub fn drain(&self) -> Vec<EngineEvent> {
        let mut queue = self.events.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *queue)
    }
}
