//! Tervixa Wiggle — Desktop AI Workbench powered behind the scenes by OpenCode ACP.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod ui_model;
pub use ui_model::*;

mod core;
mod engine;
mod mcp_server;
mod platform;
mod transcript;
mod ui_bridge;
mod wiring;

use transcript::*;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Bumped on every filter keystroke so a walk that is already running can tell
/// it has been superseded and skip the filesystem scan entirely.
static FILE_SEARCH_GEN: AtomicU64 = AtomicU64::new(0);
static MENTION_SEARCH_GEN: AtomicU64 = AtomicU64::new(0);

// Bridge types re-exported above via `pub use ui_model::*`

use crate::engine::acp::{
    ConfigOptionItem, EngineEvent, PermissionChoice, PermissionOption, SessionConfigState,
    SlashCommandInfo, StreamUpdate,
};

const DEFAULT_MODEL: &str = "opencode/beam-free";

#[derive(Debug, Clone)]
struct TranscriptBlock {
    id: String,
    kind: i32,
    title: String,
    subtitle: String,
    file_path: String,
    body: String,
    expanded: bool,
    running: bool,
    failed: bool,
    diff_added: i32,
    diff_removed: i32,
    turn_id: i32,
}

#[derive(Debug, Clone)]
struct NotificationItem {
    id: String,
    title: String,
    detail: String,
    kind: String,
    time: String,
    unread: bool,
}

#[derive(Debug, Clone)]
struct TerminalEntry {
    id: String,
    command: String,
    output: String,
    status: String,
    running: bool,
    failed: bool,
}

struct PendingPermission {
    request_id: u64,
    title: String,
    kind: String,
    detail: String,
    diff_preview: String,
    has_always: bool,
    options: Vec<PermissionOption>,
}

#[derive(Debug, PartialEq, Eq)]
enum Submit {
    Send,
    Queued,
}

#[derive(Default)]
struct TurnQueue {
    active: bool,
    waiting: VecDeque<(String, Vec<PathBuf>)>,
}

impl TurnQueue {
    fn submit(&mut self, prompt: String, attachments: Vec<PathBuf>) -> Submit {
        if self.active {
            self.waiting.push_back((prompt, attachments));
            Submit::Queued
        } else {
            self.active = true;
            Submit::Send
        }
    }

    fn finished(&mut self) -> Option<(String, Vec<PathBuf>)> {
        self.active = false;
        let next = self.waiting.pop_front();
        if next.is_some() {
            self.active = true;
        }
        next
    }

    fn failed(&mut self) {
        self.active = false;
        self.waiting.clear();
    }
}

enum BgTaskEvent {
    PickedFolder(PathBuf),
    PickedNewProjectFolder(PathBuf),
    PickedFile(PathBuf),
    ShellChunk {
        id: String,
        line: String,
    },
    ShellDone {
        id: String,
        ok: bool,
        output: String,
        next_cwd: Option<PathBuf>,
    },
    ChangesLoaded {
        root: PathBuf,
        items: Vec<core::workspace::ChangedFileItem>,
    },
    GitInfo {
        root: PathBuf,
        branch: String,
        branches: Vec<String>,
        worktrees: Vec<core::workspace::WorktreeEntry>,
        is_worktree: bool,
        git_author: String,
        repo_instructions: Option<(String, String)>,
    },
    FileMatches {
        root: PathBuf,
        query: String,
        files: Vec<String>,
    },
    MentionMatches {
        generation: u64,
        root: PathBuf,
        files: Vec<String>,
    },
    DictationDone(Result<String, String>),
    SaveFileDone {
        label: String,
        result: Result<Option<PathBuf>, String>,
    },
    EnvInfoLoaded {
        providers: Vec<core::opencode_info::ProviderInfo>,
        mcp: Vec<core::opencode_info::McpServerInfo>,
        skills: Vec<core::opencode_info::SkillInfo>,
        engine_version: String,
        npx_available: bool,
    },
    KiloModelsLoaded(Vec<engine::fast_chat::KiloFreeModel>),
    UpdateCheckDone {
        manual: bool,
        result: Result<wiggle_core::updater::UpdateCheckResult, String>,
    },
    UpdateProgress(wiggle_core::updater::UpdateProgress),
}

#[derive(Default)]
struct UpdateState {
    checking: bool,
    downloading: bool,
    dismissed: bool,
    available: Option<wiggle_core::updater::AvailableUpdate>,
    downloaded_path: Option<PathBuf>,
    cancel_flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    auto_install_at: Option<Instant>,
    last_countdown: i32,
}

#[derive(Debug, Clone)]
struct UndoneTurn {
    turn_id: i32,
    prompt: String,
    blocks: Vec<TranscriptBlock>,
    fast_chat_history: Option<Vec<engine::fast_chat::SavedChatMessage>>,
}

struct SessionRuntime {
    session_key: String,
    cwd: PathBuf,
    engine: Option<engine::worker::EngineWorker>,
    fast_chat: Option<engine::fast_chat::FastChatHandle>,
    active_turn_is_fast_chat: bool,
    pending_fast_chat_fallback: Option<(String, Vec<PathBuf>)>,
    engine_info_label: String,
    is_remote_bound: bool,
    supports_steering: bool,
    acp_supports_steering: bool,
    cancel_requested: bool,
    promoting_queued_turn: bool,
    pending_bash_commands: Vec<(String, String)>,
    config: SessionConfigState,
    slash_commands: Vec<SlashCommandInfo>,
    turns: TurnQueue,
    permissions: VecDeque<PendingPermission>,
    blocks: Vec<TranscriptBlock>,
    compacted_block_offset: usize,
    active_working_id: Option<String>,
    current_turn_id: i32,
    turn_started_at: Option<Instant>,
    finished_runs: i32,
    last_turn_tokens: u64,
    cached_read_tokens: u64,
    reasoning_tokens: u64,
    context_window_tokens: u64,
    usage_cost_label: String,
    last_error: String,
    compacting_turn: bool,
    compacted_since_turn: i32,
    last_user_prompt: String,
    session_stopped_banner: bool,
    block_feedback: BTreeMap<String, i32>,
    diff_comments: Vec<(String, String)>,
    attachments: Vec<PathBuf>,
    collapsed_turns: HashSet<i32>,
    expanded_tool_groups: HashSet<String>,
    expanded_diff_files: HashSet<String>,
    snapshots: core::snapshots::TurnSnapshotTracker,
    undone_turns: Vec<UndoneTurn>,
    terminal_entries: Vec<TerminalEntry>,
    todos: Vec<core::usage::TodoItem>,
    replaying: bool,
    replay_clear_pending: bool,
    ui_mode: String,
    persistent: Option<core::persistent::PersistentRun>,
    artifacts: Vec<core::sessions::ChatArtifact>,
    web_sources: Vec<core::sessions::WebSource>,
    followups: Vec<core::sessions::FollowupSuggestion>,
    active_artifact_id: String,
}

impl SessionRuntime {
    fn new(session_key: String, cwd: PathBuf, is_remote_bound: bool) -> Self {
        Self {
            session_key,
            cwd,
            engine: None,
            fast_chat: None,
            active_turn_is_fast_chat: false,
            pending_fast_chat_fallback: None,
            engine_info_label: "Wiggle ACP".to_string(),
            is_remote_bound,
            supports_steering: false,
            acp_supports_steering: false,
            cancel_requested: false,
            promoting_queued_turn: false,
            pending_bash_commands: Vec::new(),
            config: SessionConfigState::default(),
            slash_commands: Vec::new(),
            turns: TurnQueue::default(),
            permissions: VecDeque::new(),
            blocks: Vec::new(),
            compacted_block_offset: 0,
            active_working_id: None,
            current_turn_id: 0,
            turn_started_at: None,
            finished_runs: 0,
            last_turn_tokens: 0,
            cached_read_tokens: 0,
            reasoning_tokens: 0,
            context_window_tokens: 0,
            usage_cost_label: String::new(),
            last_error: String::new(),
            compacting_turn: false,
            compacted_since_turn: -1,
            last_user_prompt: String::new(),
            session_stopped_banner: false,
            block_feedback: BTreeMap::new(),
            diff_comments: Vec::new(),
            attachments: Vec::new(),
            collapsed_turns: HashSet::new(),
            expanded_tool_groups: HashSet::new(),
            expanded_diff_files: HashSet::new(),
            snapshots: core::snapshots::TurnSnapshotTracker::default(),
            undone_turns: Vec::new(),
            terminal_entries: Vec::new(),
            todos: Vec::new(),
            replaying: false,
            replay_clear_pending: false,
            ui_mode: "build".to_string(),
            persistent: None,
            artifacts: Vec::new(),
            web_sources: Vec::new(),
            followups: Vec::new(),
            active_artifact_id: String::new(),
        }
    }

    fn remote_session_id(&self) -> Option<&str> {
        if self.is_remote_bound && !self.session_key.trim().is_empty() {
            Some(self.session_key.as_str())
        } else {
            None
        }
    }

    fn restore_local_blocks(&mut self, session: &core::sessions::Session) {
        let restored: Vec<TranscriptBlock> = session
            .load_blocks()
            .into_iter()
            .map(|sb| TranscriptBlock {
                id: sb.id,
                kind: sb.kind,
                title: sb.title,
                subtitle: sb.subtitle,
                file_path: sb.file_path,
                body: sb.body,
                expanded: sb.kind != 2,
                running: false,
                failed: sb.failed,
                diff_added: sb.diff_added,
                diff_removed: sb.diff_removed,
                turn_id: sb.turn_id,
            })
            .collect();
        let max_tid = restored.iter().map(|b| b.turn_id).max().unwrap_or(0);
        for b in &restored {
            if b.kind == 1 && !b.running && b.turn_id > 0 {
                self.collapsed_turns.insert(b.turn_id);
            }
        }
        self.blocks = restored;
        self.current_turn_id = max_tid;
        self.artifacts = session.artifacts.clone();
        self.web_sources = session.web_sources.clone();
        self.followups = session.followups.clone();
        self.block_feedback = session.block_feedback.clone();
        if self.active_artifact_id.is_empty() {
            if let Some(last) = self.artifacts.last() {
                self.active_artifact_id = last.id.clone();
            }
        }
    }

    fn tokens_summary(&self) -> String {
        if self.last_turn_tokens == 0 {
            return String::new();
        }
        let mut parts = if self.context_window_tokens > 0 {
            vec![format!(
                "Context: {} / {}",
                self.last_turn_tokens, self.context_window_tokens
            )]
        } else {
            vec![format!("{} tokens", self.last_turn_tokens)]
        };
        if self.cached_read_tokens > 0 {
            parts.push(format!("{} cached", self.cached_read_tokens));
        }
        if self.reasoning_tokens > 0 {
            parts.push(format!("{} reason", self.reasoning_tokens));
        }
        if !self.usage_cost_label.is_empty() {
            parts.push(self.usage_cost_label.clone());
        }
        parts.join(" · ")
    }
}

struct App {
    settings: core::settings::Settings,
    store: core::sessions::SessionStore,
    active: usize,
    active_key: String,
    runtimes: BTreeMap<String, SessionRuntime>,
    open_tab_ids: Vec<String>,
    nav_history: Vec<String>,
    nav_cursor: usize,
    collapsed_projects: HashSet<String>,
    query: String,
    renaming: i32,
    work_seq: u64,
    session_paused: bool,
    daily_active_secs: u64,
    last_tick_at: Instant,
    last_daily_save_secs: u64,
    model_query: String,
    free_only: bool,
    model_efforts: std::collections::HashMap<String, Vec<ConfigOptionItem>>,
    model_efforts_rx: Option<std::sync::mpsc::Receiver<std::collections::HashMap<String, Vec<ConfigOptionItem>>>>,
    model_efforts_probed: bool,
    current_rel_dir: String,
    file_filter: String,
    changes_filter: String,
    selected_file_path: String,
    selected_file_preview: String,
    changed_files: Vec<core::workspace::ChangedFileItem>,
    /// Git state is cached here and refreshed on a worker thread: spawning
    /// `git` on the UI thread froze the window on every refresh tick.
    branch: String,
    git_branch_list: Vec<String>,
    /// Fingerprint of the last transcript that was pushed into Slint, so an
    /// unchanged transcript is not rebuilt every 80 ms.
    transcript_fingerprint: Cell<Option<u64>>,
    selected_diff_path: String,
    selected_diff_text: String,
    providers: Vec<core::opencode_info::ProviderInfo>,
    mcp_servers: Vec<core::opencode_info::McpServerInfo>,
    skills: Vec<core::opencode_info::SkillInfo>,
    right_tab: i32,
    open_right_tabs: Vec<i32>,
    aux_open: bool,
    code_chat_mode: i32,
    code_aux_open: bool,
    code_ui_mode: String,
    code_model: String,
    code_effort: String,
    chat_model: String,
    chat_effort: String,
    kilo_free_models: Vec<engine::fast_chat::KiloFreeModel>,
    cached_acp_models: Vec<ConfigOptionItem>,
    is_dictating: bool,
    shell_cwd: PathBuf,
    shell_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>>,
    shell_history: Vec<String>,
    shell_hist_idx: usize,
    prompt_history: Vec<String>,
    prompt_hist_idx: usize,
    pending_new_project_prompt: Option<String>,
    pty_session: Option<core::pty::PtySession>,
    pty_rx: Option<Receiver<core::pty::PtyEvent>>,
    pty_output: String,
    pty_running: bool,
    stderr_log: VecDeque<String>,
    notifications: VecDeque<NotificationItem>,
    unread_sessions: HashSet<String>,
    git_worktrees: Vec<core::workspace::WorktreeEntry>,
    is_worktree: bool,
    git_author: String,
    keep_awake_on: bool,
    engine_bin_path: String,
    repo_instructions_file: String,
    repo_instructions_text: String,
    settings_query: String,
    boot_engine_connected: bool,
    boot_engine_ready: bool,
    boot_env_ready: bool,
    boot_git_ready: bool,
    boot_changes_ready: bool,
    boot_completed: bool,
    boot_started_at: Instant,
    update: UpdateState,
    bg_tx: Sender<BgTaskEvent>,
    bg_rx: Receiver<BgTaskEvent>,
}

impl App {
    fn active_rt(&self) -> &SessionRuntime {
        self.runtimes
            .get(&self.active_key)
            .expect("active session runtime must exist")
    }

    fn active_rt_mut(&mut self) -> &mut SessionRuntime {
        if !self.runtimes.contains_key(&self.active_key) {
            let key = if self.active_key.trim().is_empty() {
                "boot".to_string()
            } else {
                self.active_key.clone()
            };
            self.active_key = key.clone();
            let ws = self.settings.workspace();
            self.runtimes
                .insert(key.clone(), SessionRuntime::new(key, ws, false));
        }
        self.runtimes
            .get_mut(&self.active_key)
            .expect("active session runtime inserted")
    }

    fn runtime(&self, key: &str) -> Option<&SessionRuntime> {
        self.runtimes.get(key)
    }

    fn runtime_mut(&mut self, key: &str) -> Option<&mut SessionRuntime> {
        self.runtimes.get_mut(key)
    }

    fn active_session_id(&self) -> Option<&str> {
        self.runtime(&self.active_key)
            .and_then(|rt| rt.remote_session_id())
    }

    fn session_label(&self, key: &str) -> String {
        self.store
            .sessions
            .iter()
            .find(|s| s.id == key)
            .map(|s| s.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Chat".to_string())
    }

    fn is_session_running(&self, id: &str) -> bool {
        self.runtimes.get(id).is_some_and(|rt| rt.turns.active)
    }

    fn session_has_error(&self, id: &str) -> bool {
        self.runtimes
            .get(id)
            .is_some_and(|rt| !rt.last_error.is_empty())
    }

    fn protected_session_ids(&self) -> HashSet<String> {
        let mut protected: HashSet<String> = self.open_tab_ids.iter().cloned().collect();
        if !self.active_key.is_empty() {
            protected.insert(self.active_key.clone());
        }
        for (k, rt) in &self.runtimes {
            if rt.turns.active || !rt.permissions.is_empty() || rt.engine.is_some() || rt.fast_chat.is_some() {
                protected.insert(k.clone());
            }
        }
        protected
    }

    fn reconcile_active_index(&mut self) {
        if let Some(pos) = self
            .store
            .sessions
            .iter()
            .position(|s| s.id == self.active_key)
        {
            self.active = pos;
        } else if self.active >= self.store.sessions.len() {
            self.active = self.store.sessions.len().saturating_sub(1);
        }
    }

    fn effective_chat_model(&self) -> &str {
        // Chat mode is always pinned to kilo-auto/free.
        engine::fast_chat::KILO_DEFAULT_MODEL
    }

    fn effective_chat_effort(&self) -> &str {
        let e = self.chat_effort.trim();
        if e.is_empty() {
            "minimal"
        } else {
            e
        }
    }

    fn effective_fallback_model(&self) -> &str {
        if self.code_chat_mode == 1 {
            self.effective_chat_model()
        } else {
            self.settings.model.as_str()
        }
    }

    fn session_uses_chat_mode(&self, key: &str) -> bool {
        if let Some(sess) = self.store.sessions.iter().find(|s| s.id == key) {
            if let Some(chat) = sess.resolved_workspace_mode() {
                return chat;
            }
        }
        if self
            .runtimes
            .get(key)
            .is_some_and(|rt| rt.fast_chat.is_some() || rt.active_turn_is_fast_chat)
        {
            return true;
        }
        key == self.active_key && self.code_chat_mode == 1
    }

    fn session_uses_fast_chat(&self, key: &str) -> bool {
        if let Some(rt) = self.runtimes.get(key) {
            if rt.active_turn_is_fast_chat || rt.fast_chat.is_some() {
                return true;
            }
            if rt.ui_mode == "persistent" {
                return false;
            }
        }
        self.session_uses_chat_mode(key)
            && engine::fast_chat::is_kilo_free_model(self.effective_chat_model())
    }

    fn set_session_workspace_mode(&mut self, key: &str, is_chat: bool) {
        if let Some(sess) = self.store.sessions.iter_mut().find(|s| s.id == key) {
            sess.workspace_mode = if is_chat { "chat" } else { "code" }.to_string();
        }
    }

    fn ensure_runtime_for_session(&mut self, idx: usize) -> String {
        let Some(sess) = self.store.sessions.get(idx).cloned() else {
            return self.active_key.clone();
        };
        let sid = sess.id.clone();
        if !self.runtimes.contains_key(&sid) {
            let ws = PathBuf::from(self.normalized_session_cwd(&sess));
            let mut rt = SessionRuntime::new(sid.clone(), ws, sess.is_opencode);
            rt.restore_local_blocks(&sess);
            if sess.resolved_workspace_mode() == Some(true) {
                rt.ui_mode = "chat".to_string();
                if !sess.is_opencode {
                    rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
                }
            }
            self.runtimes.insert(sid.clone(), rt);
        }
        sid
    }

    fn migrate_session_key(&mut self, old_key: &str, new_key: &str, cwd: &str) {
        let skip_fast_chat = self.session_uses_fast_chat(old_key)
            || self
                .store
                .sessions
                .iter()
                .any(|s| s.id == old_key && !s.fast_chat_history.is_empty());
        if skip_fast_chat {
            return;
        }
        let keep_engine_cwd = !cwd.trim().is_empty()
            && !core::settings::is_unassigned_workspace(Path::new(cwd))
            && self.settings.has_explicit_project();
        if old_key == new_key {
            if let Some(rt) = self.runtimes.get_mut(new_key) {
                rt.is_remote_bound = true;
            }
            if let Some(sess) = self.store.sessions.iter_mut().find(|s| s.id == new_key) {
                sess.is_opencode = true;
                if keep_engine_cwd && !sess.cwd.trim().is_empty() {
                    sess.cwd = cwd.to_string();
                }
            }
            self.reconcile_active_index();
            return;
        }

        // If `SessionsListed` already created a placeholder row with `new_key`,
        // fold any metadata cleanly and keep our slot's runtime without duplicates.
        if let Some(existing_idx) = self.store.sessions.iter().position(|s| s.id == new_key) {
            let existing = self.store.sessions[existing_idx].clone();
            if let Some(old_pos) = self.store.sessions.iter().position(|s| s.id == old_key) {
                self.store.sessions[old_pos].id = new_key.to_string();
                self.store.sessions[old_pos].is_opencode = true;
                if keep_engine_cwd && !self.store.sessions[old_pos].cwd.trim().is_empty() {
                    self.store.sessions[old_pos].cwd = cwd.to_string();
                }
                if self.store.sessions[old_pos].name == "New chat"
                    && !existing.name.trim().is_empty()
                {
                    self.store.sessions[old_pos].name = existing.name;
                }
                self.store.sessions.remove(existing_idx);
            }
        } else if let Some(old_pos) = self.store.sessions.iter().position(|s| s.id == old_key) {
            self.store.sessions[old_pos].id = new_key.to_string();
            self.store.sessions[old_pos].is_opencode = true;
            if keep_engine_cwd && !self.store.sessions[old_pos].cwd.trim().is_empty() {
                self.store.sessions[old_pos].cwd = cwd.to_string();
            }
        } else if keep_engine_cwd {
            let protected = self.protected_session_ids();
            self.store
                .upsert_opencode_protected(new_key, "New chat", cwd, 0, &protected);
        }

        let mut seen_tabs = HashSet::new();
        for tab in &mut self.open_tab_ids {
            if tab == old_key {
                *tab = new_key.to_string();
            }
        }
        self.open_tab_ids.retain(|id| seen_tabs.insert(id.clone()));

        for hist in &mut self.nav_history {
            if hist == old_key {
                *hist = new_key.to_string();
            }
        }

        if self.unread_sessions.remove(old_key) {
            self.unread_sessions.insert(new_key.to_string());
        }

        if let Some(mut rt) = self.runtimes.remove(old_key) {
            rt.session_key = new_key.to_string();
            rt.is_remote_bound = true;
            if !cwd.is_empty() {
                let p = PathBuf::from(cwd);
                if p.is_dir() {
                    rt.cwd = p;
                }
            }
            if let Some(ref mut pers) = rt.persistent {
                pers.session_key = new_key.to_string();
                let _ = pers.save_state();
            }
            self.runtimes.insert(new_key.to_string(), rt);
        }

        if self.active_key == old_key {
            self.active_key = new_key.to_string();
        }
        self.reconcile_active_index();
    }

    fn shutdown_all_engines(&mut self) {
        for rt in self.runtimes.values_mut() {
            rt.engine = None;
            rt.fast_chat = None;
        }
    }

    fn save_local_blocks_for(&mut self, key: &str) {
        let blocks_opt = self.runtimes.get(key).map(|rt| {
            rt.blocks
                .iter()
                .map(|b| core::sessions::StoredBlock {
                    id: b.id.clone(),
                    kind: b.kind,
                    title: b.title.clone(),
                    subtitle: b.subtitle.clone(),
                    file_path: b.file_path.clone(),
                    body: b.body.clone(),
                    failed: b.failed,
                    diff_added: b.diff_added,
                    diff_removed: b.diff_removed,
                    turn_id: b.turn_id,
                })
                .collect::<Vec<_>>()
        });
        let fc_history_opt = self
            .runtimes
            .get(key)
            .and_then(|rt| rt.fast_chat.as_ref().map(|fc| fc.export_history()));
        let chat_extras_opt = self.runtimes.get(key).map(|rt| {
            (
                rt.artifacts.clone(),
                rt.web_sources.clone(),
                rt.followups.clone(),
                rt.block_feedback.clone(),
            )
        });
        if let Some(session) = self.store.sessions.iter_mut().find(|s| s.id == key) {
            if let Some(stored) = blocks_opt {
                if !session.is_opencode || !stored.is_empty() {
                    session.store_blocks(&stored);
                }
            }
            if let Some(hist) = fc_history_opt {
                session.fast_chat_history = hist;
            }
            if let Some((arts, srcs, fups, fb)) = chat_extras_opt {
                session.artifacts = arts;
                session.web_sources = srcs;
                session.followups = fups;
                session.block_feedback = fb;
            }
        }
    }

    fn save_active_local_blocks(&mut self) {
        let key = self.active_key.clone();
        self.save_local_blocks_for(&key);
    }

    fn push_notification(&mut self, title: &str, detail: &str, kind: &str) {
        self.work_seq += 1;
        let id = format!("notif_{}", self.work_seq);
        let time = now_hhmm();
        self.notifications.push_front(NotificationItem {
            id,
            title: title.to_string(),
            detail: detail.to_string(),
            kind: kind.to_string(),
            time,
            unread: true,
        });
        while self.notifications.len() > 40 {
            self.notifications.pop_back();
        }
    }

    fn push_stderr(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        self.stderr_log.push_back(scrub_engine_brand_for_ui(trimmed));
        while self.stderr_log.len() > 120 {
            self.stderr_log.pop_front();
        }
    }

    fn stderr_log_text(&self) -> String {
        self.stderr_log
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// Persist settings and keep a failure visible.
    ///
    /// These writes used to be `let _ =`, so a read-only or full disk silently
    /// discarded the user's theme, model and workspace choice.
    fn persist_settings(&mut self) {
        if let Err(err) = self.settings.save() {
            self.active_rt_mut().last_error = format!("Could not save settings: {err}");
        }
    }

    fn persist_sessions(&mut self) {
        for sess in &mut self.store.sessions {
            sess.unread = self.unread_sessions.contains(&sess.id);
        }
        if let Err(err) = self.store.save() {
            self.active_rt_mut().last_error = format!("Could not save sessions: {err}");
        }
    }

    fn normalized_session_cwd(&self, session: &core::sessions::Session) -> String {
        let raw = session.cwd.trim();
        let lower = raw.to_ascii_lowercase().replace('/', "\\");
        if raw.is_empty()
            || lower.contains("\\windows")
            || lower.contains("\\system32")
            || lower.contains("\\syswow64")
        {
            self.settings.workspace().display().to_string()
        } else {
            session.cwd.clone()
        }
    }

    fn ensure_tab_open(&mut self, session_id: &str) {
        if session_id.trim().is_empty() {
            return;
        }
        if !self.open_tab_ids.iter().any(|id| id == session_id) {
            self.open_tab_ids.push(session_id.to_string());
            while self.open_tab_ids.len() > 24 {
                let evict_pos = self.open_tab_ids.iter().position(|id| {
                    id != &self.active_key
                        && id != session_id
                        && !self.is_session_running(id)
                        && !self
                            .runtime(id)
                            .is_some_and(|rt| !rt.permissions.is_empty())
                });
                if let Some(pos) = evict_pos {
                    let removed = self.open_tab_ids.remove(pos);
                    self.save_local_blocks_for(&removed);
                    self.runtimes.remove(&removed);
                } else {
                    break;
                }
            }
        }
    }

    fn record_history(&mut self, session_id: &str) {
        if session_id.trim().is_empty() {
            return;
        }
        if self.nav_history.get(self.nav_cursor).map(|s| s.as_str()) == Some(session_id) {
            return;
        }
        if self.nav_cursor + 1 < self.nav_history.len() {
            self.nav_history.truncate(self.nav_cursor + 1);
        }
        self.nav_history.push(session_id.to_string());
        if self.nav_history.len() > 24 {
            self.nav_history.remove(0);
        }
        self.nav_cursor = self.nav_history.len().saturating_sub(1);
    }

    fn project_groups(&self) -> Vec<crate::ProjectGroup> {
        let active_ws = self.settings.workspace().display().to_string();
        let needle = self.query.trim().to_lowercase();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let has_explicit_ws = !core::settings::is_unassigned_workspace(Path::new(&active_ws))
            && (!self.settings.last_workspace.trim().is_empty()
                || self
                    .settings
                    .recent_workspaces
                    .iter()
                    .any(|w| w.trim().eq_ignore_ascii_case(&active_ws)));
        if has_explicit_ws {
            counts.entry(active_ws.clone()).or_insert(0);
        }

        for session in &self.store.sessions {
            if session.archived {
                continue;
            }
            if session.resolved_workspace_mode() == Some(true) {
                continue;
            }
            if session.messages.is_empty() && session.fast_chat_history.is_empty() {
                continue;
            }
            if !needle.is_empty() && !session.name.to_lowercase().contains(&needle) {
                continue;
            }
            let raw_cwd = session.cwd.trim();
            if raw_cwd.is_empty() || core::settings::is_unassigned_workspace(Path::new(raw_cwd)) {
                continue;
            }
            let cwd = raw_cwd.to_string();
            *counts.entry(cwd).or_insert(0) += 1;
        }

        let mut list: Vec<crate::ProjectGroup> = counts
            .into_iter()
            .map(|(path, count)| {
                let name = Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| path.clone());
                let is_active = path.eq_ignore_ascii_case(&active_ws);
                crate::ProjectGroup {
                    expanded: !self.collapsed_projects.contains(&path),
                    active: is_active,
                    path: path.clone().into(),
                    name: name.into(),
                    count: count as i32,
                    pinned: self.settings.pinned_projects.iter().any(|pp| pp.eq_ignore_ascii_case(&path)),
                }
            })
            .collect();

        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then((!a.active).cmp(&(!b.active))).then(a.name.cmp(&b.name)));
        list
    }

    fn rows(&self) -> Vec<crate::SessionItem> {
        let needle = self.query.trim().to_lowercase();
        let want_chat = self.code_chat_mode == 1;
        let active_ws = self.settings.workspace().display().to_string();
        let branch_label = self.branch.clone();
        let has_git_branch = !branch_label.is_empty() && branch_label != "local";

        let mut picked: Vec<(usize, &core::sessions::Session)> = self
            .store
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| {
                let is_chat_sess = session.resolved_workspace_mode() == Some(true);
                !session.archived
                    && is_chat_sess == want_chat
                    && (needle.is_empty() || session.name.to_lowercase().contains(&needle))
            })
            .collect();
        picked.sort_by(|a, b| b.1.pinned.cmp(&a.1.pinned).then(b.1.updated_at.cmp(&a.1.updated_at)));

        let grouped = self.settings.groups_sessions();
        let banded = grouped && picked.len() > 6;

        let mut rows = Vec::with_capacity(picked.len());
        for (position, (index, session)) in picked.iter().enumerate() {
            let header = if banded && position == 0 {
                "Recent".to_string()
            } else if banded && position == 6 {
                "Earlier".to_string()
            } else {
                String::new()
            };
            let is_active = *index == self.active;
            let is_running = self.is_session_running(&session.id);
            let cwd = self.normalized_session_cwd(session);
            let proj = Path::new(&cwd)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "workspace".to_string());
            let meta = if is_running {
                "running".to_string()
            } else if cwd.eq_ignore_ascii_case(&active_ws) && has_git_branch && is_active {
                branch_label.clone()
            } else {
                String::new()
            };
            let session_has_branch = if cwd.eq_ignore_ascii_case(&active_ws) {
                has_git_branch
            } else {
                !cwd.is_empty() && Path::new(&cwd).join(".git").exists()
            };

            let mode_str = match session.resolved_workspace_mode() {
                Some(true) => "chat",
                Some(false) => "code",
                None => "",
            };
            rows.push(crate::SessionItem {
                id: *index as i32,
                name: session.name.clone().into(),
                meta: meta.into(),
                header: header.into(),
                cwd: cwd.into(),
                project: proj.into(),
                active: is_active,
                running: is_running,
                has_branch: session_has_branch && mode_str != "chat",
                unread: self.unread_sessions.contains(&session.id),
                pinned: session.pinned,
                workspace_mode: mode_str.into(),
            });
        }
        rows
    }

    fn archived_rows(&self) -> Vec<crate::SessionItem> {
        let want_chat = self.code_chat_mode == 1;
        self.store
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let is_chat_sess = s.resolved_workspace_mode() == Some(true);
                s.archived && is_chat_sess == want_chat
            })
            .map(|(index, session)| crate::SessionItem {
                id: index as i32,
                name: session.name.clone().into(),
                meta: "".into(),
                header: "".into(),
                cwd: self.normalized_session_cwd(session).into(),
                project: "".into(),
                active: index == self.active,
                running: false,
                has_branch: false,
                unread: false,
                pinned: session.pinned,
                workspace_mode: match session.resolved_workspace_mode() {
                    Some(true) => "chat",
                    Some(false) => "code",
                    None => "",
                }
                .into(),
            })
            .collect()
    }

    fn tab_rows(&self) -> Vec<crate::TabItem> {
        let active_ws = self.settings.workspace().display().to_string();
        let active_has_branch = !self.branch.is_empty() && self.branch != "local";
        let want_chat = self.code_chat_mode == 1;

        let mut tabs = Vec::new();
        for sid in &self.open_tab_ids {
            if let Some((idx, sess)) = self
                .store
                .sessions
                .iter()
                .enumerate()
                .find(|(_, s)| s.id == *sid)
            {
                let is_chat_sess = sess.resolved_workspace_mode() == Some(true);
                if is_chat_sess != want_chat {
                    continue;
                }
                let is_active = idx == self.active;
                let is_running = self.is_session_running(&sess.id);
                let has_error = self.session_has_error(&sess.id);
                let cwd = self.normalized_session_cwd(sess);
                let has_branch = if cwd.eq_ignore_ascii_case(&active_ws) {
                    active_has_branch
                } else {
                    !cwd.is_empty() && Path::new(&cwd).join(".git").exists()
                };
                tabs.push(crate::TabItem {
                    session_id: idx as i32,
                    title: sess.name.clone().into(),
                    active: is_active,
                    running: is_running,
                    failed: has_error,
                    has_branch,
                    unread: self.unread_sessions.contains(&sess.id),
                });
            }
        }
        if tabs.is_empty() {
            let active_idx = self.active.min(self.store.sessions.len().saturating_sub(1));
            let title = self.active_name();
            let active_rt = self.active_rt();
            tabs.push(crate::TabItem {
                session_id: active_idx as i32,
                title: title.into(),
                active: true,
                running: active_rt.turns.active,
                failed: !active_rt.last_error.is_empty(),
                has_branch: active_has_branch,
                unread: false,
            });
        }
        tabs
    }

    fn right_tab_rows(&self) -> Vec<crate::RightTabItem> {
        let chg_badge = if self.changed_files.is_empty() {
            String::new()
        } else {
            self.changed_files.len().to_string()
        };
        self.open_right_tabs
            .iter()
            .map(|&id| {
                let (label, badge) = match id {
                    6 => ("New tab", String::new()),
                    0 => ("Overview", String::new()),
                    1 => ("Files", String::new()),
                    2 => ("Terminal", String::new()),
                    3 => ("Changes", chg_badge.clone()),
                    4 => ("Usage", String::new()),
                    5 => ("Skills", String::new()),
                    _ => ("New tab", String::new()),
                };
                crate::RightTabItem {
                    id,
                    label: label.into(),
                    active: self.right_tab == id,
                    badge: badge.into(),
                }
            })
            .collect()
    }

    fn active_name(&self) -> String {
        self.store
            .sessions
            .get(self.active)
            .map(|session| session.name.clone())
            .unwrap_or_else(|| "New chat".to_string())
    }
}

fn format_duration(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

fn plain(text: &str) -> String {
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            trimmed
                .strip_prefix("### ")
                .or_else(|| trimmed.strip_prefix("## "))
                .or_else(|| trimmed.strip_prefix("# "))
                .unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .replace("**", "")
}

fn engine_model(settings: &core::settings::Settings) -> Option<String> {
    let model = settings.model.trim();
    if model.is_empty() {
        return Some(DEFAULT_MODEL.to_string());
    }
    if model.contains('/') {
        return Some(model.to_string());
    }
    Some(format!("opencode/{model}"))
}

fn palette_options(active: &str, is_light: bool) -> Vec<crate::OptionItem> {
    core::palette::presets()
        .iter()
        .map(|p| {
            let selected = if is_light {
                p.id == "wiggle-light"
            } else {
                p.id == active && p.id != "wiggle-light"
            };
            crate::OptionItem {
                value: p.id.into(),
                label: p.label.into(),
                description: p.description.into(),
                selected,
            }
        })
        .collect()
}

fn palette_card_rows(active: &str, is_light: bool) -> Vec<crate::PaletteCard> {
    let swatch = |(r, g, b, a): (u8, u8, u8, u8)| -> Brush {
        Brush::SolidColor(Color::from_argb_u8(a, r, g, b))
    };
    core::palette::presets()
        .iter()
        .map(|p| {
            let selected = if p.id == "wiggle-light" {
                is_light && active == "wiggle"
            } else {
                p.id == active && !(is_light && active == "wiggle")
            };
            crate::PaletteCard {
                id: p.id.into(),
                label: p.label.into(),
                description: p.description.into(),
                is_light: p.is_light,
                swatch_bg: swatch(p.swatch_bg),
                swatch_panel: swatch(p.swatch_panel),
                swatch_accent: swatch(p.swatch_accent),
                selected,
            }
        })
        .collect()
}

fn is_high_risk_operation(title: &str, detail: &str) -> bool {
    let hay = format!("{title}\n{detail}").to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "rm -rf",
        "rm -fr",
        "rmdir /s",
        "rd /s",
        "del /s",
        "del /f /q",
        "diskpart",
        "shutdown ",
        "restart-computer",
        "bcdedit",
        "reg delete",
        "git push --force",
        "git push -f",
        "git reset --hard",
        "git clean -fd",
        "drop table",
        "drop database",
        "truncate table",
        "invoke-expression",
        "set-executionpolicy",
    ];
    if PATTERNS.iter().any(|p| hay.contains(p)) {
        return true;
    }
    if hay.contains("remove-item") && hay.contains("-recurse") {
        return true;
    }
    if hay.contains("curl ") && (hay.contains("| sh") || hay.contains("| bash")) {
        return true;
    }
    if hay.contains("iwr ") && hay.contains("| iex") {
        return true;
    }
    false
}

fn parse_web_sources_from_tool_update(
    output: &str,
    locations: &[String],
) -> Vec<core::sessions::WebSource> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let lines: Vec<&str> = output.lines().collect();
    for i in 0..lines.len() {
        let line = lines[i].trim();
        let digit_len = line.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_len > 0 && line[digit_len..].starts_with(". ") {
            let trimmed_title = line[digit_len + 2..].trim();
            if let Some(next_line) = lines.get(i + 1) {
                let candidate_url = next_line.trim();
                if (candidate_url.starts_with("http://") || candidate_url.starts_with("https://"))
                    && !candidate_url.contains("duckduckgo.com/")
                    && seen.insert(candidate_url.to_string())
                {
                    out.push(core::sessions::WebSource {
                        title: trimmed_title.chars().take(120).collect(),
                        url: candidate_url.to_string(),
                        snippet: String::new(),
                    });
                }
            }
        }
    }
    for url in locations {
        let u = url.trim();
        if (u.starts_with("http://") || u.starts_with("https://"))
            && !u.contains("duckduckgo.com/")
            && seen.insert(u.to_string())
        {
            let host = u
                .split("://")
                .nth(1)
                .unwrap_or(u)
                .split('/')
                .next()
                .unwrap_or(u)
                .to_string();
            out.push(core::sessions::WebSource {
                title: host,
                url: u.to_string(),
                snippet: String::new(),
            });
        }
    }
    out
}

fn is_chat_permission_blocked(kind: &str, title: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase();
    let t = title.trim().to_ascii_lowercase();
    let looks_dangerous = t.contains("bash")
        || t.contains("shell")
        || t.contains("terminal")
        || t.contains("powershell")
        || t.contains("cmd ")
        || t.contains("run command")
        || t.contains("execute ")
        || t.contains("write ")
        || t.contains("write_file")
        || t.contains("edit ")
        || t.contains("edit_file")
        || t.contains("patch ")
        || t.contains("apply_patch")
        || t.contains("str_replace")
        || t.contains("delete ")
        || t.contains("delete_file")
        || t.contains("remove ")
        || t.contains("remove_file")
        || t.contains("rm ")
        || t.contains("del ")
        || t.contains("mkdir")
        || t.contains("chmod")
        || t.contains("chown")
        || t.contains("sudo ");
    // Explicit web lookup / thinking / artifact / follow-up kinds never touch local files or shell.
    if matches!(k.as_str(), "webfetch" | "websearch" | "think" | "artifact" | "followups" | "fetch") {
        // Still refuse if an engine mislabels a shell or filesystem mutation as one of these kinds.
        return looks_dangerous;
    }
    true
}

fn should_auto_approve_permission(
    mode: &str,
    kind: &str,
    title: &str,
    detail: &str,
    pers_auto_ok: bool,
) -> bool {
    if mode.eq_ignore_ascii_case("turbo") {
        return true;
    }
    if mode.eq_ignore_ascii_case("auto") || pers_auto_ok {
        return !is_high_risk_operation(title, detail);
    }
    // "suggest" (Request Review): only auto-approve strictly read-only operations.
    let k = kind.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "read" | "search" | "glob" | "grep" | "list" | "fetch" | "webfetch" | "websearch" | "view"
    )
}

fn kilo_api_key_from_env() -> Option<String> {
    std::env::var("KILO_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn chat_effort_options() -> Vec<ConfigOptionItem> {
    vec![
        ConfigOptionItem {
            value: "minimal".to_string(),
            name: "Instant".to_string(),
            description: "Fastest direct response, minimal reasoning".to_string(),
        },
        ConfigOptionItem {
            value: "low".to_string(),
            name: "Balanced".to_string(),
            description: "Light reasoning for general tasks".to_string(),
        },
        ConfigOptionItem {
            value: "high".to_string(),
            name: "High".to_string(),
            description: "Deeper multi-step reasoning".to_string(),
        },
        ConfigOptionItem {
            value: "max".to_string(),
            name: "Max".to_string(),
            description: "Maximum reasoning budget".to_string(),
        },
    ]
}

fn chat_prompt_needs_acp_mcp(_trimmed: &str, diff_comments: &[(String, String)]) -> bool {
    // Only route away from Fast Chat when explicit Code-mode diff comments are attached.
    // Never hijack normal chat questions mentioning "browser pane" or "terminal" without history.
    !diff_comments.is_empty()
}

fn ensure_fast_chat_handle(
    rt: &mut SessionRuntime,
    model: &str,
    effort: &str,
    approval_mode: &str,
    known_models: &[engine::fast_chat::KiloFreeModel],
    initial_history: &[engine::fast_chat::SavedChatMessage],
) {
    let norm_model = engine::fast_chat::normalize_kilo_model_id(model);
    let target_model = if norm_model.is_empty() {
        engine::fast_chat::KILO_DEFAULT_MODEL.to_string()
    } else {
        norm_model.to_string()
    };
    let target_effort = engine::fast_chat::FastChatEffort::from_str_lossy(effort);
    if rt.fast_chat.as_ref().is_some_and(|fc| !fc.is_alive()) {
        rt.fast_chat = None;
    }
    if let Some(fc) = rt.fast_chat.as_ref() {
        fc.set_workspace(rt.cwd.clone());
        fc.set_model(target_model);
        fc.set_effort(target_effort);
        fc.set_approval_mode(approval_mode.to_string());
        fc.set_api_key(kilo_api_key_from_env());
        fc.set_known_models(known_models.to_vec());
    } else {
        let cfg = engine::fast_chat::FastChatConfig {
            model: target_model,
            effort: target_effort,
            approval_mode: approval_mode.to_string(),
            api_key: kilo_api_key_from_env(),
            initial_history: initial_history.to_vec(),
            ..Default::default()
        };
        let handle = engine::fast_chat::FastChatHandle::start(rt.cwd.clone(), cfg);
        handle.set_known_models(known_models.to_vec());
        rt.fast_chat = Some(handle);
    }
}

pub(crate) fn drop_last_user_turns_from_history(
    hist: &mut Vec<engine::fast_chat::SavedChatMessage>,
    drop_turns: usize,
) {
    if drop_turns == 0 || hist.is_empty() {
        return;
    }
    let mut seen = 0usize;
    let mut cut_idx: Option<usize> = None;
    for idx in (0..hist.len()).rev() {
        let msg = &hist[idx];
        if msg.role.eq_ignore_ascii_case("user")
            && !msg.content.trim_start().starts_with("<compacted_context>")
        {
            seen += 1;
            if seen >= drop_turns {
                cut_idx = Some(idx);
                break;
            }
        }
    }
    if let Some(idx) = cut_idx {
        hist.truncate(idx);
    } else {
        hist.clear();
    }
}

pub(crate) fn set_code_chat_mode(
    state: &mut App,
    ui: &AppWindow,
    next_mode: i32,
    update_session_mode: bool,
) {
    let next_mode = if next_mode == 1 { 1 } else { 0 };
    if update_session_mode {
        let active_key = state.active_key.clone();
        state.set_session_workspace_mode(&active_key, next_mode == 1);
    }
    if state.code_chat_mode == next_mode {
        ui.set_code_chat_mode(next_mode);
        return;
    }
    if next_mode == 1 {
        state.code_aux_open = state.aux_open;
        let cur_ui_mode = state.active_rt().ui_mode.clone();
        if !cur_ui_mode.is_empty() && !cur_ui_mode.eq_ignore_ascii_case("chat") {
            state.code_ui_mode = cur_ui_mode;
        }
        let rt_model = state.active_rt().config.current_model.clone();
        if !rt_model.is_empty() && !engine::fast_chat::is_kilo_free_model(&rt_model) {
            state.code_model = rt_model;
        } else if !state.settings.model.is_empty()
            && !engine::fast_chat::is_kilo_free_model(&state.settings.model)
        {
            state.code_model = state.settings.model.clone();
        }
        let rt_effort = state.active_rt().config.current_effort.clone();
        if !rt_effort.is_empty() {
            state.code_effort = rt_effort;
        } else if !state.settings.effort.is_empty() {
            state.code_effort = state.settings.effort.clone();
        }

        if state.chat_model.trim().is_empty() {
            state.chat_model = if !state.settings.chat_model.trim().is_empty() {
                state.settings.chat_model.clone()
            } else {
                engine::fast_chat::KILO_DEFAULT_MODEL.to_string()
            };
        }
        if state.chat_effort.trim().is_empty() {
            state.chat_effort = if !state.settings.chat_effort.trim().is_empty() {
                state.settings.chat_effort.clone()
            } else {
                "minimal".to_string()
            };
        }
        state.code_chat_mode = 1;
        state.aux_open = false;
        if matches!(state.right_tab, 1 | 2 | 3 | 5) {
            state.right_tab = 0;
            ui.set_right_tab(0);
        }
        ui.set_aux_open(false);
        ui.set_code_chat_mode(1);
    } else {
        state.settings.chat_model = state.chat_model.clone();
        state.settings.chat_effort = state.chat_effort.clone();
        state.code_chat_mode = 0;
        state.aux_open = state.code_aux_open;
        ui.set_aux_open(state.aux_open);
        ui.set_code_chat_mode(0);
    }
}

fn spawn_kilo_models_refresh(tx: Sender<BgTaskEvent>) {
    std::thread::spawn(move || {
        let key = kilo_api_key_from_env();
        let models = engine::fast_chat::fetch_kilo_free_models(key.as_deref());
        let _ = tx.send(BgTaskEvent::KiloModelsLoaded(models));
    });
}

fn spawn_update_check(tx: Sender<BgTaskEvent>, manual: bool) {
    let current = env!("CARGO_PKG_VERSION").to_string();
    std::thread::spawn(move || {
        let result = wiggle_core::updater::check_for_update_blocking(&current);
        let _ = tx.send(BgTaskEvent::UpdateCheckDone { manual, result });
    });
}

fn spawn_update_download(
    tx: Sender<BgTaskEvent>,
    update: wiggle_core::updater::AvailableUpdate,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::spawn(move || {
        let tx_prog = tx.clone();
        let cancel_check = cancel.clone();
        let res = wiggle_core::updater::download_update_blocking(&update, cancel, move |prog| {
            let _ = tx_prog.send(BgTaskEvent::UpdateProgress(prog));
        });
        if let Err(err) = res {
            if !cancel_check.load(Ordering::Acquire) {
                let _ = tx.send(BgTaskEvent::UpdateProgress(
                    wiggle_core::updater::UpdateProgress::Error(err),
                ));
            }
        }
    });
}

fn begin_update_download(state: &mut App, ui: &AppWindow, open_modal: bool) {
    let Some(upd) = state.update.available.clone() else { return };
    if state.update.downloading {
        if open_modal {
            state.update.dismissed = false;
            ui.set_update_modal_open(true);
        }
        return;
    }
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    state.update.cancel_flag = Some(cancel.clone());
    state.update.downloading = true;
    state.update.downloaded_path = None;
    state.update.auto_install_at = None;
    state.update.last_countdown = 0;
    state.update.dismissed = !open_modal;
    ui.set_update_version(upd.latest_version.clone().into());
    ui.set_update_notes(upd.notes.clone().into());
    ui.set_update_release_url(upd.release_url.clone().into());
    ui.set_update_asset_name(upd.asset_name.clone().into());
    ui.set_update_progress(0);
    ui.set_update_error("".into());
    ui.set_update_countdown(0);
    ui.set_update_auto_install(true);
    let total_label = upd
        .asset
        .size
        .map(|s| format!("0 B / {}", wiggle_core::updater::format_bytes(s)))
        .unwrap_or_else(|| "Starting download…".to_string());
    ui.set_update_size_label(total_label.into());
    ui.set_update_status("downloading".into());
    if open_modal {
        ui.set_update_modal_open(true);
    }
    spawn_update_download(state.bg_tx.clone(), upd, cancel);
}

fn trigger_update_install(state: &mut App, ui: &AppWindow, quit_flag: &Rc<Cell<bool>>) {
    let Some(path) = state.update.downloaded_path.clone() else {
        ui.set_update_status("error".into());
        ui.set_update_error("No downloaded installer available.".into());
        return;
    };
    state.update.auto_install_at = None;
    state.update.last_countdown = 0;
    ui.set_update_countdown(0);
    ui.set_update_status("installing".into());
    ui.set_update_error("".into());
    match wiggle_core::updater::launch_installer_and_detach(&path) {
        Ok(should_exit) => {
            if should_exit {
                state.save_active_local_blocks();
                state.persist_sessions();
                state.settings.daily_date = today_date_str();
                state.settings.daily_secs = state.daily_active_secs;
                state.persist_settings();
                state.shutdown_all_engines();
                quit_flag.set(true);
                platform::chrome::close();
            } else {
                ui.set_update_status("ready".into());
                ui.set_update_auto_install(false);
                ui.set_settings_feedback(
                    "Opened update package — follow the prompt to finish installing.".into(),
                );
            }
        }
        Err(err) => {
            ui.set_update_status("error".into());
            ui.set_update_auto_install(false);
            ui.set_update_error(err.into());
        }
    }
}

fn strip_known_provider_prefix(raw: &str) -> &str {
    let t = raw.trim();
    for prefix in ["opencode/", "kilo/"] {
        if t.len() >= prefix.len() && t[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return &t[prefix.len()..];
        }
    }
    t
}

fn format_acp_model_item(m: &ConfigOptionItem, selected: bool) -> crate::OptionItem {
    let stripped_name = strip_known_provider_prefix(&m.name);
    let label = scrub_engine_brand_for_ui(stripped_name);
    let val_lower = m.value.to_ascii_lowercase();
    let desc = if !m.description.trim().is_empty()
        && !m.description.to_ascii_lowercase().contains("opencode")
    {
        m.description.clone()
    } else if let Some(rest) = val_lower
        .strip_prefix("opencode/")
        .map(|_| &m.value["opencode/".len()..])
    {
        format!("Built-in · {rest}")
    } else if let Some(rest) = val_lower
        .strip_prefix("kilo/")
        .map(|_| &m.value["kilo/".len()..])
    {
        format!("Kilo AI · {rest}")
    } else {
        m.value.clone()
    };
    crate::OptionItem {
        value: m.value.clone().into(),
        label: label.into(),
        description: desc.into(),
        selected,
    }
}

fn sync_model_efforts_json(ui: &AppWindow, app: &App) {
    let mut map = serde_json::Map::new();
    for (model_id, items) in &app.model_efforts {
        let arr: Vec<serde_json::Value> = items
            .iter()
            .map(|e| {
                serde_json::json!({
                    "value": e.value,
                    "label": e.name,
                    "description": e.description,
                })
            })
            .collect();
        map.insert(model_id.clone(), serde_json::Value::Array(arr));
    }
    if app.code_chat_mode == 1 {
        let chat_effs: Vec<serde_json::Value> = chat_effort_options()
            .into_iter()
            .map(|e| {
                serde_json::json!({
                    "value": e.value,
                    "label": e.name,
                    "description": e.description,
                })
            })
            .collect();
        for km in &app.kilo_free_models {
            let val = if km.supports_reasoning {
                serde_json::Value::Array(chat_effs.clone())
            } else {
                serde_json::Value::Array(Vec::new())
            };
            map.insert(km.id.clone(), val.clone());
            map.insert(format!("kilo/{}", km.id), val);
        }
        map.entry(engine::fast_chat::KILO_DEFAULT_MODEL.to_string())
            .or_insert_with(|| serde_json::Value::Array(chat_effs.clone()));
        map.entry("openrouter/free".to_string())
            .or_insert_with(|| serde_json::Value::Array(chat_effs));
    }
    let json = serde_json::to_string(&serde_json::Value::Object(map)).unwrap_or_else(|_| "{}".into());
    ui.set_model_efforts_json(json.into());
}

fn filtered_models(app: &App) -> Vec<crate::OptionItem> {
    let q = app.model_query.trim().to_lowercase();
    let cfg = &app.active_rt().config;
    let acp_models = if !cfg.models.is_empty() {
        &cfg.models
    } else {
        &app.cached_acp_models
    };

    if app.code_chat_mode == 1 {
        let active_chat_raw = if !app.chat_model.trim().is_empty() {
            app.chat_model.as_str()
        } else {
            engine::fast_chat::KILO_DEFAULT_MODEL
        };
        let active_kilo_norm = engine::fast_chat::normalize_kilo_model_id(active_chat_raw);
        let mut out: Vec<crate::OptionItem> = Vec::new();
        let mut seen_norm: HashSet<String> = HashSet::new();

        for km in &app.kilo_free_models {
            let matches_q = q.is_empty()
                || km.id.to_lowercase().contains(&q)
                || km.label.to_lowercase().contains(&q)
                || km.description.to_lowercase().contains(&q);
            if !matches_q {
                continue;
            }
            seen_norm.insert(km.id.to_ascii_lowercase());
            out.push(crate::OptionItem {
                value: km.id.clone().into(),
                label: km.label.clone().into(),
                description: km.description.clone().into(),
                selected: active_kilo_norm.eq_ignore_ascii_case(&km.id),
            });
        }

        let mut extra: Vec<&ConfigOptionItem> = acp_models
            .iter()
            .filter(|m| {
                let norm = engine::fast_chat::normalize_kilo_model_id(&m.value).to_ascii_lowercase();
                if seen_norm.contains(&norm) {
                    return false;
                }
                if app.free_only {
                    let low = m.value.to_lowercase();
                    let nm = m.name.to_lowercase();
                    if !low.contains("free") && !nm.contains("free") {
                        return false;
                    }
                }
                q.is_empty()
                    || m.name.to_lowercase().contains(&q)
                    || m.value.to_lowercase().contains(&q)
            })
            .collect();
        if q.is_empty() {
            extra.sort_by_key(|m| {
                let is_opencode_free = m.value.starts_with("opencode/") && m.value.contains("free");
                let is_opencode = m.value.starts_with("opencode/");
                (!is_opencode_free, !is_opencode, m.name.clone())
            });
        }
        for m in extra {
            if out.len() >= 150 {
                break;
            }
            out.push(format_acp_model_item(m, m.value == active_chat_raw));
        }
        return out;
    }

    let mut items: Vec<&ConfigOptionItem> = acp_models
        .iter()
        .filter(|m| {
            if app.free_only {
                let low = m.value.to_lowercase();
                let nm = m.name.to_lowercase();
                if !low.contains("free") && !nm.contains("free") {
                    return false;
                }
            }
            q.is_empty()
                || m.name.to_lowercase().contains(&q)
                || m.value.to_lowercase().contains(&q)
        })
        .collect();
    if q.is_empty() {
        items.sort_by_key(|m| {
            let is_opencode_free = m.value.starts_with("opencode/") && m.value.contains("free");
            let is_opencode = m.value.starts_with("opencode/");
            (!is_opencode_free, !is_opencode, m.name.clone())
        });
    }
    items
        .into_iter()
        .take(150)
        .map(|m| format_acp_model_item(m, m.value == cfg.current_model))
        .collect()
}

fn build_slash_commands(app: &App, filter: &str) -> Vec<crate::OptionItem> {
    let needle = filter.trim().trim_start_matches('/').to_lowercase();
    let is_chat_mode = app.code_chat_mode == 1;
    let mut all = app.active_rt().slash_commands.clone();
    for (name, desc) in [
        ("review", "Inspect git diff & suggest improvements"),
        ("persistent", "Toggle 48h+ autonomous Persistent Mode"),
        ("compact", "Summarize conversation & free context window"),
        ("undo", "Revert the last turn and restore snapshots"),
        ("redo", "Re-edit restored prompt and run or branch"),
        ("new", "Start a brand new chat session"),
        ("clear", "Clear visible transcript blocks"),
        ("model", "Open the model selector"),
        ("help", "Show keyboard shortcuts & slash commands"),
    ] {
        if !all.iter().any(|c| c.name == name) {
            all.push(SlashCommandInfo {
                name: name.to_string(),
                description: desc.to_string(),
            });
        }
    }
    all.into_iter()
        .filter(|c| {
            if is_chat_mode && matches!(c.name.as_str(), "review" | "persistent" | "undo" | "redo" | "model") {
                return false;
            }
            needle.is_empty()
                || c.name.to_lowercase().contains(&needle)
                || c.description.to_lowercase().contains(&needle)
        })
        .map(|c| crate::OptionItem {
            value: c.name.clone().into(),
            label: c.name.into(),
            description: c.description.into(),
            selected: false,
        })
        .collect()
}

fn scrub_engine_brand_for_ui(raw: &str) -> String {
    const NEEDLE: &[u8] = b"opencode";
    let pre = raw
        .replace("OpenCode Go", "a connected provider key or wait for daily reset")
        .replace("Run `opencode auth login` in the terminal", "Use Settings -> Providers / API Keys");
    let bytes = pre.as_bytes();
    if bytes.len() < NEEDLE.len() {
        return pre;
    }
    let mut out = String::with_capacity(pre.len());
    let mut i = 0;
    while i + NEEDLE.len() <= bytes.len() {
        if bytes[i..i + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            out.push_str("Wiggle Engine");
            i += NEEDLE.len();
        } else if let Some(ch) = pre[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.push_str(&pre[i..]);
    out
}

fn short_model_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Auto model".to_string();
    }
    if trimmed.eq_ignore_ascii_case("opencode") || trimmed.eq_ignore_ascii_case("kilo") {
        return "Built-in".to_string();
    }
    let stripped = strip_known_provider_prefix(trimmed);
    if let Some((_, model_part)) = stripped.split_once('/') {
        let m = model_part.trim();
        if !m.is_empty() {
            return scrub_engine_brand_for_ui(m);
        }
    }
    scrub_engine_brand_for_ui(stripped)
}

fn sync_config_to_ui(ui: &AppWindow, app: &App) {
    let cfg = &app.active_rt().config;
    let is_chat_mode = app.code_chat_mode == 1;

    if is_chat_mode {
        let active_chat = if !app.chat_model.trim().is_empty() {
            app.chat_model.as_str()
        } else {
            engine::fast_chat::KILO_DEFAULT_MODEL
        };
        let norm_chat = engine::fast_chat::normalize_kilo_model_id(active_chat);
        let kilo_match = app
            .kilo_free_models
            .iter()
            .find(|km| km.id.eq_ignore_ascii_case(norm_chat));
        let model_display = kilo_match
            .map(|km| km.label.clone())
            .or_else(|| {
                cfg.models
                    .iter()
                    .chain(app.cached_acp_models.iter())
                    .find(|m| m.value == active_chat)
                    .map(|m| short_model_display(&m.name))
            })
            .unwrap_or_else(|| short_model_display(active_chat));
        ui.set_model_label(model_display.into());

        let provider_hint = if engine::fast_chat::is_kilo_free_model(active_chat) {
            "kilo"
        } else {
            match active_chat
                .split('/')
                .next()
                .filter(|p| !p.is_empty())
            {
                Some(p) if !p.eq_ignore_ascii_case("opencode") => p,
                _ => "Built-in",
            }
        };
        ui.set_active_provider(provider_hint.into());

        if engine::fast_chat::is_kilo_free_model(active_chat) {
            let supports_reasoning = kilo_match.map(|km| km.supports_reasoning).unwrap_or_else(|| {
                let low = norm_chat.to_ascii_lowercase();
                low == "kilo-auto/free"
                    || low == "openrouter/free"
                    || low.contains("nemotron")
                    || low.contains("muse")
                    || low.contains("deepseek")
                    || low.contains("reasoning")
                    || low.contains("r1")
                    || low.contains("qwq")
                    || low.contains("thinking")
                    || low.ends_with(":free")
            });
            if supports_reasoning {
                let eff_opts = chat_effort_options();
                let active_eff = engine::fast_chat::FastChatEffort::from_str_lossy(&app.chat_effort);
                ui.set_effort_label(active_eff.label().into());
                let efforts: Vec<crate::OptionItem> = eff_opts
                    .into_iter()
                    .map(|e| crate::OptionItem {
                        selected: e.value == active_eff.as_str(),
                        value: e.value.into(),
                        label: e.name.into(),
                        description: e.description.into(),
                    })
                    .collect();
                ui.set_efforts(ModelRc::new(VecModel::from(efforts)));
            } else {
                ui.set_effort_label("".into());
                ui.set_efforts(ModelRc::new(VecModel::from(Vec::new())));
            }
        } else {
            let src_efforts: &[ConfigOptionItem] = if !cfg.efforts.is_empty() {
                &cfg.efforts
            } else if let Some(cached) = app.model_efforts.get(active_chat) {
                cached
            } else {
                &[]
            };
            let active_eff = if !app.chat_effort.trim().is_empty()
                && src_efforts.iter().any(|e| e.value == app.chat_effort)
            {
                app.chat_effort.as_str()
            } else {
                cfg.current_effort.as_str()
            };
            let effort_display = src_efforts
                .iter()
                .find(|e| e.value == active_eff)
                .map(|e| e.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Default".to_string());
            ui.set_effort_label(effort_display.into());
            let efforts: Vec<crate::OptionItem> = src_efforts
                .iter()
                .map(|e| crate::OptionItem {
                    value: e.value.clone().into(),
                    label: e.name.clone().into(),
                    description: e.description.clone().into(),
                    selected: e.value == active_eff,
                })
                .collect();
            ui.set_efforts(ModelRc::new(VecModel::from(efforts)));
        }

        ui.set_mode_id("chat".into());
        ui.set_models(ModelRc::new(VecModel::from(filtered_models(app))));
        sync_model_efforts_json(ui, app);
        ui.set_modes(ModelRc::new(VecModel::from(vec![crate::OptionItem {
            value: "chat".into(),
            label: "Chat".into(),
            description: "Fast conversational assistant".into(),
            selected: true,
        }])));
        return;
    }

    let raw_display = cfg
        .models
        .iter()
        .find(|m| m.value == cfg.current_model)
        .map(|m| m.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            if cfg.current_model.is_empty() {
                app.settings.model_label()
            } else {
                cfg.current_model.clone()
            }
        });
    let model_display = short_model_display(&raw_display);
    ui.set_model_label(model_display.into());

    let provider_hint = match cfg
        .current_model
        .split('/')
        .next()
        .filter(|p| !p.is_empty())
    {
        Some(p) if !p.eq_ignore_ascii_case("opencode") => p,
        _ => "Built-in",
    };
    ui.set_active_provider(provider_hint.into());

    let effort_display = cfg
        .efforts
        .iter()
        .find(|e| e.value == cfg.current_effort)
        .map(|e| e.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Default".to_string());
    ui.set_effort_label(effort_display.into());

    let mode_id = if !app.active_rt().ui_mode.is_empty() && !app.active_rt().ui_mode.eq_ignore_ascii_case("chat") {
        app.active_rt().ui_mode.clone()
    } else if !app.code_ui_mode.is_empty() && !app.code_ui_mode.eq_ignore_ascii_case("chat") {
        app.code_ui_mode.clone()
    } else if cfg.current_mode.is_empty() || cfg.current_mode.eq_ignore_ascii_case("chat") {
        "build".to_string()
    } else {
        cfg.current_mode.clone()
    };
    ui.set_mode_id(mode_id.clone().into());

    ui.set_models(ModelRc::new(VecModel::from(filtered_models(app))));

    let efforts: Vec<crate::OptionItem> = cfg
        .efforts
        .iter()
        .map(|e| crate::OptionItem {
            value: e.value.clone().into(),
            label: e.name.clone().into(),
            description: e.description.clone().into(),
            selected: e.value == cfg.current_effort,
        })
        .collect();
    ui.set_efforts(ModelRc::new(VecModel::from(efforts)));
    sync_model_efforts_json(ui, app);

    let mut modes: Vec<crate::OptionItem> = if cfg.modes.is_empty() {
        vec![
            crate::OptionItem {
                value: "build".into(),
                label: "Build".into(),
                description: "Execute tools".into(),
                selected: mode_id == "build",
            },
            crate::OptionItem {
                value: "plan".into(),
                label: "Plan".into(),
                description: "Read-only planning".into(),
                selected: mode_id == "plan",
            },
        ]
    } else {
        cfg
            .modes
            .iter()
            .filter(|m| !m.value.eq_ignore_ascii_case("chat"))
            .map(|m| crate::OptionItem {
                value: m.value.clone().into(),
                label: m.name.clone().into(),
                description: m.description.clone().into(),
                selected: m.value == mode_id,
            })
            .collect()
    };
    if !modes.iter().any(|m| m.value.as_str() == "persistent") {
        modes.push(crate::OptionItem {
            value: "persistent".into(),
            label: "Persistent".into(),
            description: "48h+ autonomous invention, edits & verification".into(),
            selected: mode_id == "persistent",
        });
    }
    ui.set_modes(ModelRc::new(VecModel::from(modes)));
}

fn sync_appearance_to_ui(ui: &AppWindow, settings: &core::settings::Settings) {
    let is_light = matches!(settings.theme.as_str(), "light" | "porcelain")
        || matches!(
            settings.ui_palette.as_str(),
            "catppuccin-latte" | "solarized-light" | "wiggle-light"
        )
        || settings.ui_palette.ends_with("-light");
    let is_compact = settings.density == "compact";
    let is_strong = settings.contrast == "strong";
    ui.set_is_light(is_light);
    ui.set_is_compact(is_compact);
    ui.set_is_high_contrast(is_strong);
    ui.set_approval_mode(settings.approval_mode.clone().into());
    ui.set_active_palette(settings.ui_palette.clone().into());
    ui.set_palettes(ModelRc::new(VecModel::from(palette_options(
        &settings.ui_palette,
        is_light,
    ))));
    ui.set_palette_cards(ModelRc::new(VecModel::from(palette_card_rows(
        &settings.ui_palette,
        is_light,
    ))));
}

fn spawn_git_refresh(tx: Sender<BgTaskEvent>, root: PathBuf) {
    std::thread::spawn(move || {
        let branch = core::workspace::git_branch(&root);
        let branches = if branch.is_empty() {
            Vec::new()
        } else {
            core::workspace::git_branches(&root)
        };
        let worktrees = if branch.is_empty() {
            Vec::new()
        } else {
            core::workspace::git_worktrees(&root)
        };
        let is_worktree = core::workspace::is_worktree_path(&root);
        let (author_name, author_email) = core::workspace::git_author_identity(&root);
        let git_author = if !author_name.is_empty() && !author_email.is_empty() {
            format!("{author_name} <{author_email}>")
        } else if !author_name.is_empty() {
            author_name
        } else {
            "Local Git user (not configured)".to_string()
        };
        let repo_instructions = core::workspace::read_repo_instructions(&root);
        let _ = tx.send(BgTaskEvent::GitInfo {
            root,
            branch,
            branches,
            worktrees,
            is_worktree,
            git_author,
            repo_instructions,
        });
    });
}

/// Debounced, off-thread replacement for searching on every filter keystroke.
fn spawn_file_search(tx: Sender<BgTaskEvent>, root: PathBuf, query: String) {
    let generation = FILE_SEARCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        // Coalesce a burst of keystrokes into a single filesystem walk.
        std::thread::sleep(Duration::from_millis(140));
        if FILE_SEARCH_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let files = core::workspace::search_files(&root, &query, 80);
        let _ = tx.send(BgTaskEvent::FileMatches { root, query, files });
    });
}

fn spawn_mention_search(tx: Sender<BgTaskEvent>, root: PathBuf, query: String) -> u64 {
    let generation = MENTION_SEARCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        if MENTION_SEARCH_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let files = core::workspace::search_files(&root, &query, 14);
        if MENTION_SEARCH_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let _ = tx.send(BgTaskEvent::MentionMatches {
            generation,
            root,
            files,
        });
    });
    generation
}

fn tree_rows_from_files(files: &[String]) -> Vec<crate::TreeNode> {
    files
        .iter()
        .map(|rel| {
            let name = Path::new(rel)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| rel.clone());
            crate::TreeNode {
                name: name.into(),
                rel_path: rel.clone().into(),
                meta: "match".into(),
                folder: false,
            }
        })
        .collect()
}

/// Push the cached git branch, branches, worktrees, and author metadata into the UI.
/// Never spawns `git`, so it is safe to call after a background refresh has landed.
fn apply_branch_to_ui(ui: &AppWindow, app: &App) {
    ui.set_branch(app.branch.clone().into());
    ui.set_is_worktree(app.is_worktree);
    ui.set_git_author(app.git_author.clone().into());
    ui.set_repo_instructions_file(app.repo_instructions_file.clone().into());
    ui.set_repo_instructions_preview(app.repo_instructions_text.clone().into());
    let branches: Vec<crate::OptionItem> = app
        .git_branch_list
        .iter()
        .map(|b| crate::OptionItem {
            selected: *b == app.branch,
            value: b.clone().into(),
            label: b.clone().into(),
            description: "".into(),
        })
        .collect();
    ui.set_git_branches(ModelRc::new(VecModel::from(branches)));
    let active_ws = app.settings.workspace();
    let wts: Vec<crate::WorktreeRow> = app
        .git_worktrees
        .iter()
        .map(|w| crate::WorktreeRow {
            path: w.path.clone().into(),
            name: w.name.clone().into(),
            branch: w.branch.clone().into(),
            is_main: w.is_main,
            active: Path::new(&w.path) == active_ws.as_path(),
        })
        .collect();
    ui.set_git_worktrees(ModelRc::new(VecModel::from(wts)));
}

fn sync_workspace_views(ui: &AppWindow, app: &App) {
    let has_project = app.settings.has_explicit_project();
    let root = app.settings.workspace();
    ui.set_has_active_project(has_project);
    if has_project {
        ui.set_workspace(app.settings.workspace_name().into());
        ui.set_workspace_full(root.display().to_string().into());
    } else {
        ui.set_workspace("New project".into());
        ui.set_workspace_full("".into());
    }
    apply_branch_to_ui(ui, app);
    ui.set_current_rel_dir(app.current_rel_dir.clone().into());

    // While a filter is active the file list is owned by the background search,
    // so a stray refresh must not overwrite it with the current directory.
    if app.file_filter.trim().is_empty() {
        let entries: Vec<crate::TreeNode> = core::workspace::list_dir(&root, &app.current_rel_dir)
            .into_iter()
            .map(|e| crate::TreeNode {
                name: e.name.into(),
                rel_path: e.rel_path.into(),
                meta: e.size_label.into(),
                folder: e.is_dir,
            })
            .collect();
        ui.set_files(ModelRc::new(VecModel::from(entries)));
    }
    spawn_git_refresh(app.bg_tx.clone(), root.clone());

    let recent_rows: Vec<crate::OptionItem> = {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let active_str = root.display().to_string();
        let explicit_last = app.settings.last_workspace.trim();
        let candidates = (!explicit_last.is_empty())
            .then_some(explicit_last)
            .into_iter()
            .chain(app.settings.recent_workspaces.iter().map(|s| s.as_str()));
        for p in candidates {
            let trimmed = p.trim();
            if trimmed.is_empty() || !seen.insert(trimmed.to_lowercase()) {
                continue;
            }
            if !Path::new(trimmed).is_dir() {
                continue;
            }
            let lbl = Path::new(trimmed)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| trimmed.to_string());
            out.push(crate::OptionItem {
                selected: trimmed.eq_ignore_ascii_case(&active_str),
                value: trimmed.to_string().into(),
                label: lbl.into(),
                description: "".into(),
            });
        }
        out
    };
    ui.set_recent_projects(ModelRc::new(VecModel::from(recent_rows)));
}

fn file_ext_badge(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && !ext.contains('/') => {
            ext.chars().take(4).collect::<String>().to_ascii_uppercase()
        }
        _ => "FILE".to_string(),
    }
}

fn apply_changes_to_ui(
    ui: &AppWindow,
    app: &mut App,
    items: Vec<core::workspace::ChangedFileItem>,
) {
    app.changed_files = items;
    let filter = app.changes_filter.trim().to_ascii_lowercase();
    let expanded_diffs = &app.active_rt().expanded_diff_files;
    let mut sum_adds = 0i32;
    let mut sum_dels = 0i32;
    let rows: Vec<crate::ChangedFileRow> = app
        .changed_files
        .iter()
        .filter_map(|c| {
            if !filter.is_empty() && !c.path.to_ascii_lowercase().contains(&filter) {
                return None;
            }
            let (a, d) = core::markdown::count_diff_lines(&c.diff);
            let added = a as i32;
            let removed = d as i32;
            sum_adds += added;
            sum_dels += removed;
            let norm = c.path.replace('\\', "/");
            let (dir, name) = match norm.rsplit_once('/') {
                Some((parent, file)) => (parent.to_string(), file.to_string()),
                None => (String::new(), norm),
            };
            let ext = file_ext_badge(&name);
            let expanded = expanded_diffs.contains(&c.path);
            let diff_lines = ModelRc::new(VecModel::from(split_diff_rows(&c.diff)));
            Some(crate::ChangedFileRow {
                path: c.path.clone().into(),
                dir: dir.into(),
                ext: ext.into(),
                name: name.into(),
                status: c.status.clone().into(),
                staged: c.staged,
                added,
                removed,
                diff: c.diff.clone().into(),
                expanded,
                diff_lines,
            })
        })
        .collect();
    ui.set_total_adds(sum_adds);
    ui.set_total_dels(sum_dels);
    ui.set_changed_files(ModelRc::new(VecModel::from(rows)));

    if app.selected_diff_path.is_empty() && !app.changed_files.is_empty() {
        app.selected_diff_path = app.changed_files[0].path.clone();
    }
    if !app.selected_diff_path.is_empty() {
        let diff = app
            .changed_files
            .iter()
            .find(|c| c.path == app.selected_diff_path)
            .map(|c| c.diff.clone())
            .unwrap_or_default();
        app.selected_diff_text = diff.clone();
        ui.set_selected_diff_path(app.selected_diff_path.clone().into());
        ui.set_selected_diff_lines(ModelRc::new(VecModel::from(split_diff_rows(&diff))));
        ui.set_selected_diff_text(diff.into());
    } else {
        ui.set_selected_diff_lines(ModelRc::new(VecModel::from(Vec::<crate::DiffLineRow>::new())));
        ui.set_selected_diff_text("".into());
    }
}

fn spawn_changes_refresh(tx: Sender<BgTaskEvent>, root: PathBuf) {
    std::thread::spawn(move || {
        let items = core::workspace::git_changes(&root);
        let _ = tx.send(BgTaskEvent::ChangesLoaded { root, items });
    });
}

fn spawn_env_info_refresh(tx: Sender<BgTaskEvent>, root: PathBuf) {
    std::thread::spawn(move || {
        static ENSURE_BROWSER_MCP: std::sync::Once = std::sync::Once::new();
        ENSURE_BROWSER_MCP.call_once(|| {
            core::opencode_info::ensure_default_ai_browser_mcp();
        });
        let bin = engine::acp::engine_binary();
        let (providers, mcp, skills, (_engine_bin_path, engine_version), npx_available) =
            std::thread::scope(|scope| {
                let diag_h = scope.spawn(|| core::opencode_info::opencode_diagnostic_summary(&bin));
                let prov_h = scope.spawn(|| core::opencode_info::list_providers(&bin));
                let mcp_h = scope.spawn(|| core::opencode_info::list_mcp_servers(&bin));
                let skill_h = scope.spawn(|| core::opencode_info::discover_skills(&root));
                let npx_h = scope.spawn(core::opencode_info::npx_available);
                (
                    prov_h.join().unwrap_or_default(),
                    mcp_h.join().unwrap_or_default(),
                    skill_h.join().unwrap_or_default(),
                    diag_h
                        .join()
                        .unwrap_or_else(|_| (bin.display().to_string(), "unavailable".to_string())),
                    npx_h.join().unwrap_or(false),
                )
            });
        let _ = tx.send(BgTaskEvent::EnvInfoLoaded {
            providers,
            mcp,
            skills,
            engine_version,
            npx_available,
        });
    });
}

fn sync_env_lists_to_ui(ui: &AppWindow, app: &App) {
    let provs: Vec<crate::ProviderRow> = app
        .providers
        .iter()
        .map(|p| crate::ProviderRow {
            name: p.name.clone().into(),
            account: p.account.clone().into(),
            status: p.status.clone().into(),
            stored: p.stored,
        })
        .collect();
    ui.set_providers(ModelRc::new(VecModel::from(provs)));

    let mcps: Vec<crate::McpRow> = app
        .mcp_servers
        .iter()
        .map(|m| crate::McpRow {
            name: m.name.clone().into(),
            transport: m.transport.clone().into(),
            target: m.target.clone().into(),
            status: m.status.clone().into(),
            enabled: m.enabled,
        })
        .collect();
    ui.set_mcp_servers(ModelRc::new(VecModel::from(mcps)));

    let sks: Vec<crate::SkillRow> = app
        .skills
        .iter()
        .map(|s| crate::SkillRow {
            name: s.name.clone().into(),
            scope: s.scope.clone().into(),
            description: s.description.clone().into(),
            path: s.path.clone().into(),
        })
        .collect();
    ui.set_skills(ModelRc::new(VecModel::from(sks)));
}

fn sync_usage_telemetry_to_ui(ui: &AppWindow, session_id: Option<&str>) {
    let usage = core::usage::read();
    let pct = core::usage::percent(usage.as_ref());
    ui.set_usage_remaining(pct);
    ui.set_usage_tip(core::usage::tip(usage.as_ref()).into());
    if let Some(u) = usage {
        ui.set_usage_used(u.used as i32);
        ui.set_usage_limit(u.limit as i32);
    } else {
        ui.set_usage_used(0);
        ui.set_usage_limit(core::usage::daily_limit() as i32);
    }

    let tel = core::usage::read_telemetry();
    ui.set_total_sessions_db(tel.total_sessions as i32);
    ui.set_streak_days(tel.streak_days as i32);
    let week: Vec<crate::ActivityDay> = (0..7)
        .map(|i| crate::ActivityDay {
            label: tel.week_labels[i].into(),
            count: tel.week_counts[i] as i32,
            active: tel.week_counts[i] > 0,
            today: false,
        })
        .collect();
    ui.set_week_days(ModelRc::new(VecModel::from(week)));
    let _ = session_id;
}

fn sync_boot_state(ui: &AppWindow, app: &mut App) {
    let engine_done = app.boot_engine_ready;
    let env_done = app.boot_env_ready;
    let ws_done = app.boot_git_ready && app.boot_changes_ready;
    let timed_out = app.boot_started_at.elapsed().as_secs() >= 20;
    let all_ready = app.boot_completed || (engine_done && env_done && ws_done) || timed_out;
    if all_ready {
        app.boot_completed = true;
    }

    let mut pct: i32 = 12;
    if engine_done {
        pct += 36;
    } else if app.boot_engine_connected {
        pct += 18;
    }
    if env_done {
        pct += 32;
    }
    if app.boot_git_ready {
        pct += 10;
    }
    if app.boot_changes_ready {
        pct += 10;
    }
    if all_ready {
        pct = 100;
    } else {
        pct = pct.min(96);
    }

    let skill_cnt = app.skills.len();
    let mcp_cnt = app.mcp_servers.len();
    let prov_cnt = app.providers.len();
    let label = if all_ready {
        if engine_done && env_done && ws_done {
            format!("workspace ready · {skill_cnt} skills · {mcp_cnt} mcp · {prov_cnt} providers")
        } else {
            "workspace ready".to_string()
        }
    } else if env_done && !engine_done {
        format!("loaded {skill_cnt} skills · {mcp_cnt} mcp · starting engine")
    } else if engine_done && !env_done {
        "engine ready · loading skills & mcp servers".to_string()
    } else if engine_done && env_done {
        format!("loaded {skill_cnt} skills · {mcp_cnt} mcp · indexing workspace")
    } else if app.boot_engine_connected {
        "warming acp session · loading skills & mcp".to_string()
    } else {
        "starting wiggle engine · loading skills & mcp".to_string()
    };

    ui.set_boot_engine_ready(engine_done);
    ui.set_boot_env_ready(env_done);
    ui.set_boot_workspace_ready(ws_done);
    ui.set_boot_ready(all_ready);
    ui.set_boot_stage_label(label.into());
    ui.set_boot_progress(pct);
}

fn sync_permission(ui: &AppWindow, app: &App) {
    match app.active_rt().permissions.front() {
        Some(pending) => {
            ui.set_permission_text(pending.title.clone().into());
            ui.set_permission_kind(pending.kind.clone().into());
            ui.set_permission_detail(pending.detail.clone().into());
            ui.set_permission_diff(pending.diff_preview.clone().into());
            ui.set_permission_has_always(pending.has_always);
            let opts: Vec<crate::OptionItem> = pending
                .options
                .iter()
                .filter(|o| !matches!(o.kind.as_str(), "allow_once" | "allow_always" | "reject_once" | "reject_always"))
                .map(|o| crate::OptionItem {
                    value: o.option_id.clone().into(),
                    label: o.label.clone().into(),
                    description: o.kind.clone().into(),
                    selected: false,
                })
                .collect();
            ui.set_permission_options(ModelRc::new(VecModel::from(opts)));
            ui.set_permission_pending(true);
        }
        None => {
            ui.set_permission_text("".into());
            ui.set_permission_kind("other".into());
            ui.set_permission_detail("".into());
            ui.set_permission_diff("".into());
            ui.set_permission_has_always(false);
            ui.set_permission_options(ModelRc::default());
            ui.set_permission_pending(false);
        }
    }
}

fn model_context_capacity(model: &str) -> usize {
    let lower = model.to_ascii_lowercase();
    if lower.contains("32k") {
        32_000
    } else if lower.contains("64k") {
        64_000
    } else if lower.contains("gemini") {
        1_000_000
    } else if lower.contains("claude")
        || lower.contains("sonnet")
        || lower.contains("opus")
        || lower.contains("haiku")
        || lower.contains("200k")
        || lower.contains("glm")
        || lower.contains("kimi")
        || lower.contains("minimax")
    {
        200_000
    } else {
        128_000
    }
}

fn context_usage_stats_rt(
    rt: &SessionRuntime,
    fallback_model: &str,
    kilo_models: &[engine::fast_chat::KiloFreeModel],
) -> (usize, usize, i32) {
    let start = rt.compacted_block_offset.min(rt.blocks.len());
    let char_count: usize = rt.blocks[start..]
        .iter()
        .map(|b| b.title.len() + b.body.len())
        .sum();
    let active_model = if !rt.config.current_model.is_empty() {
        rt.config.current_model.as_str()
    } else {
        fallback_model
    };
    let cap_tokens = if rt.context_window_tokens > 0 {
        (rt.context_window_tokens as usize).max(32_000)
    } else if engine::fast_chat::is_kilo_free_model(active_model) {
        engine::fast_chat::context_window_for_model(active_model, kilo_models).max(32_000)
    } else {
        model_context_capacity(active_model).max(32_000)
    };
    let est_tokens = (rt.last_turn_tokens as usize).max(char_count / 4);
    let pct = ((est_tokens * 100) / cap_tokens).min(100) as i32;
    (est_tokens, cap_tokens, pct)
}

#[cfg(test)]
fn context_usage_stats(app: &App) -> (usize, usize, i32) {
    context_usage_stats_rt(
        app.active_rt(),
        app.effective_fallback_model(),
        &app.kilo_free_models,
    )
}

fn should_auto_compact_rt(
    rt: &SessionRuntime,
    auto_compact: bool,
    auto_compact_threshold: i64,
    fallback_model: &str,
    kilo_models: &[engine::fast_chat::KiloFreeModel],
) -> bool {
    if !auto_compact || rt.compacting_turn {
        return false;
    }
    let start = rt.compacted_block_offset.min(rt.blocks.len());
    if rt.compacted_since_turn == rt.current_turn_id || !rt.blocks[start..].iter().any(|b| b.kind == 3) {
        return false;
    }
    let (_, _, pct) = context_usage_stats_rt(rt, fallback_model, kilo_models);
    pct >= auto_compact_threshold.clamp(50, 95) as i32
}

#[cfg(test)]
fn should_auto_compact(app: &App) -> bool {
    should_auto_compact_rt(
        app.active_rt(),
        app.settings.auto_compact,
        app.settings.auto_compact_threshold,
        app.effective_fallback_model(),
        &app.kilo_free_models,
    )
}

fn today_date_str() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn format_daily_hours(secs: u64) -> String {
    let mins = secs / 60;
    let h = mins / 60;
    let m = mins % 60;
    format!("{h}:{m:02}")
}

fn now_hhmm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mins = (secs / 60) % 1440;
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

fn append_pty_output(state: &mut App, chunk: &str) {
    if chunk.is_empty() {
        return;
    }
    state.pty_output.push_str(chunk);
    const MAX_PTY_BYTES: usize = 24_000;
    if state.pty_output.len() > MAX_PTY_BYTES {
        let mut cut = state.pty_output.len() - MAX_PTY_BYTES;
        while cut < state.pty_output.len() && !state.pty_output.is_char_boundary(cut) {
            cut += 1;
        }
        state.pty_output.drain(..cut);
    }
}

fn ensure_pty_started(state: &mut App, ui: &AppWindow) {
    if state.pty_session.is_some() {
        return;
    }
    let cwd = if state.shell_cwd.is_dir() {
        state.shell_cwd.clone()
    } else {
        state.settings.workspace()
    };
    let (tx, rx) = channel();
    match core::pty::PtySession::start(&cwd, tx) {
        Ok(sess) => {
            state.pty_session = Some(sess);
            state.pty_rx = Some(rx);
            state.pty_running = true;
            ui.set_pty_running(true);
            if state.pty_output.is_empty() {
                state.pty_output = format!("Interactive ConPTY shell in {}\n", cwd.display());
            }
        }
        Err(err) => {
            state.pty_running = false;
            ui.set_pty_running(false);
            append_pty_output(state, &format!("[pty unavailable: {err}]\n"));
        }
    }
}

fn restart_pty(state: &mut App, ui: &AppWindow) {
    if let Some(old) = state.pty_session.take() {
        old.kill();
    }
    state.pty_rx = None;
    state.pty_running = false;
    let cwd = if state.shell_cwd.is_dir() {
        state.shell_cwd.clone()
    } else {
        state.settings.workspace()
    };
    append_pty_output(state, &format!("\n--- Restarted shell in {} ---\n", cwd.display()));
    ensure_pty_started(state, ui);
}

/// Cheap hash of everything `build_transcript_items` reads.
///
/// `refresh()` runs on every 80 ms engine tick, and rebuilding the transcript
/// re-parses markdown, tables and diffs for every block. When nothing changed
/// the rebuild is skipped; when a block streams, only that content differs.
fn sync_active_session_bar(ui: &AppWindow, app: &App) {
    let rt = app.active_rt();
    ui.set_engine_info(rt.engine_info_label.clone().into());
    ui.set_tokens_label(rt.tokens_summary().into());
    if let Some(started) = rt.turn_started_at {
        let s = format_duration(started.elapsed().as_secs());
        if rt.compacting_turn {
            ui.set_elapsed_label(format!("Compacting · {s}").into());
        } else {
            ui.set_elapsed_label(format!("Working · {s}").into());
        }
    } else if rt.compacting_turn {
        ui.set_elapsed_label("Compacting · 0s".into());
    } else {
        ui.set_elapsed_label("".into());
    }
}

fn refresh(ui: &AppWindow, app: &App) {
    let rt = app.active_rt();
    ui.set_projects(ModelRc::new(VecModel::from(app.project_groups())));
    ui.set_sessions(ModelRc::new(VecModel::from(app.rows())));
    ui.set_archived_sessions(ModelRc::new(VecModel::from(app.archived_rows())));
    ui.set_open_tabs(ModelRc::new(VecModel::from(app.tab_rows())));
    ui.set_right_tabs(ModelRc::new(VecModel::from(app.right_tab_rows())));
    ui.set_right_tab(app.right_tab);
    ui.set_aux_open(app.aux_open);
    ui.set_has_active_project(app.settings.has_explicit_project());
    ui.set_code_chat_mode(app.code_chat_mode);
    ui.set_active_name(app.active_name().into());
    ui.set_session_count(app.store.sessions.len() as i32);
    ui.set_renaming_id(app.renaming);
    ui.set_is_busy(rt.turns.active);
    ui.set_is_dictating(app.is_dictating);
    ui.set_finished_runs(rt.finished_runs);
    ui.set_last_error(rt.last_error.clone().into());
    ui.set_can_go_back(app.nav_cursor > 0);
    ui.set_can_go_forward(app.nav_cursor + 1 < app.nav_history.len());
    ui.set_auto_compact(app.settings.auto_compact);
    ui.set_auto_compact_threshold(app.settings.auto_compact_threshold as i32);
    ui.set_persistent_max_hours(app.settings.persistent_max_hours as i32);
    ui.set_persistent_keep_awake(app.settings.persistent_keep_awake);
    ui.set_show_splash_screen(app.settings.show_splash_screen);
    if let Some(ref p) = rt.persistent {
        ui.set_persistent_active(p.status.is_live() || p.status == core::persistent::PersistentStatus::Paused);
        ui.set_persistent_status(p.status.as_str().into());
        ui.set_persistent_phase(p.phase.label().into());
        ui.set_persistent_cycle(p.cycle as i32);
        ui.set_persistent_elapsed_label(core::persistent::format_hhmm(p.total_elapsed_secs()).into());
        ui.set_persistent_horizon_label(p.horizon_label().into());
        ui.set_persistent_summary(p.last_summary.clone().into());
        ui.set_persistent_next_focus(p.last_next_focus.clone().into());
        ui.set_persistent_score(p.satisfaction_score.unwrap_or(0) as i32);
        ui.set_persistent_resume_available(false);
    } else {
        let resumable = core::persistent::PersistentRun::load_for_session(&rt.cwd, &rt.session_key)
            .is_some_and(|saved| saved.status.is_live() || saved.status == core::persistent::PersistentStatus::Paused);
        ui.set_persistent_active(false);
        ui.set_persistent_status("idle".into());
        ui.set_persistent_phase("".into());
        ui.set_persistent_cycle(0);
        ui.set_persistent_elapsed_label("".into());
        ui.set_persistent_horizon_label(
            if app.settings.persistent_max_hours <= 0 {
                "Unlimited".to_string()
            } else {
                format!("{}h", app.settings.persistent_max_hours)
            }
            .into(),
        );
        ui.set_persistent_summary("".into());
        ui.set_persistent_next_focus("".into());
        ui.set_persistent_score(0);
        ui.set_persistent_resume_available(resumable);
    }
    ui.set_daily_hours_label(format_daily_hours(app.daily_active_secs).into());
    ui.set_session_paused(app.session_paused);
    ui.set_session_stopped_banner(rt.session_stopped_banner);
    ui.set_session_timer_label(if app.session_paused { "Paused" } else { "Active" }.into());
    ui.set_diff_split_view(app.settings.diff_split_view);
    ui.set_turn_completion_badge(app.settings.notifications_badge);
    ui.set_desktop_notifications(app.settings.desktop_notifications);
    ui.set_engine_bin_path(app.engine_bin_path.clone().into());
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_stderr_log(app.stderr_log_text().into());
    ui.set_supports_steering(rt.supports_steering);
    ui.set_usage_cost_label(rt.usage_cost_label.clone().into());
    ui.set_pty_output(app.pty_output.clone().into());
    ui.set_pty_running(app.pty_running);
    let notif_rows: Vec<crate::NotificationRow> = app
        .notifications
        .iter()
        .map(|n| crate::NotificationRow {
            id: n.id.clone().into(),
            title: n.title.clone().into(),
            detail: n.detail.clone().into(),
            kind: n.kind.clone().into(),
            time: n.time.clone().into(),
            unread: n.unread,
        })
        .collect();
    let unread_cnt = app.notifications.iter().filter(|n| n.unread).count() as i32;
    ui.set_unread_count(unread_cnt);
    ui.set_notifications(ModelRc::new(VecModel::from(notif_rows)));

    let fingerprint = transcript_fingerprint_rt(rt);
    if app.transcript_fingerprint.get() != Some(fingerprint) {
        ui.set_items(ModelRc::new(VecModel::from(build_transcript_items_rt(rt))));
        app.transcript_fingerprint.set(Some(fingerprint));
    }

    let (est_tokens, cap_tokens, ctx_pct) = context_usage_stats_rt(
        rt,
        app.effective_fallback_model(),
        &app.kilo_free_models,
    );
    ui.set_context_percent(ctx_pct);
    ui.set_context_summary(
        format!(
            "~{}k / {}k tokens ({} blocks)",
            (est_tokens / 1000).max(if est_tokens > 0 { 1 } else { 0 }),
            cap_tokens / 1000,
            rt.blocks.len()
        )
        .into(),
    );

    let artifacts_json = serde_json::to_string(&rt.artifacts).unwrap_or_else(|_| "[]".to_string());
    let sources_json = serde_json::to_string(&rt.web_sources).unwrap_or_else(|_| "[]".to_string());
    ui.set_chat_artifacts_json(artifacts_json.into());
    ui.set_chat_sources_json(sources_json.into());
    ui.set_active_artifact_id(rt.active_artifact_id.clone().into());

    // Follow-up chips beneath completed response: prefer real model-generated chips in Chat mode.
    let followups: Vec<crate::FollowupChip> = if !rt.turns.active
        && rt.blocks.iter().any(|b| b.kind == 3)
    {
        if app.code_chat_mode == 1 && !rt.followups.is_empty() {
            rt.followups
                .iter()
                .map(|f| crate::FollowupChip {
                    label: f.label.clone().into(),
                    prompt: f.prompt.clone().into(),
                })
                .collect()
        } else {
            let had_err = !rt.last_error.is_empty()
                || rt.blocks.iter().any(|b| b.failed);
            core::markdown::suggested_followups(!app.changed_files.is_empty(), had_err)
                .into_iter()
                .map(|(l, p)| crate::FollowupChip {
                    label: l.into(),
                    prompt: p.into(),
                })
                .collect()
        }
    } else {
        Vec::new()
    };
    ui.set_followups(ModelRc::new(VecModel::from(followups)));

    // Queue items
    let queue_rows: Vec<crate::QueueRow> = rt
        .turns
        .waiting
        .iter()
        .enumerate()
        .map(|(idx, (txt, _))| crate::QueueRow {
            index: idx as i32,
            text: txt.clone().into(),
        })
        .collect();
    ui.set_queue_items(ModelRc::new(VecModel::from(queue_rows)));

    // Terminal entries & live preview site detection
    let mut term_texts = Vec::with_capacity(rt.terminal_entries.len());
    let term_rows: Vec<crate::TerminalEntryRow> = rt
        .terminal_entries
        .iter()
        .map(|t| {
            term_texts.push(t.output.clone());
            crate::TerminalEntryRow {
                command: t.command.clone().into(),
                output: t.output.clone().into(),
                status: t.status.clone().into(),
                running: t.running,
                failed: t.failed,
            }
        })
        .collect();
    ui.set_terminal_entries(ModelRc::new(VecModel::from(term_rows)));

    let sites: Vec<crate::PreviewSiteRow> =
        core::workspace::find_preview_targets(&rt.cwd, &term_texts)
            .into_iter()
            .map(|(label, url)| crate::PreviewSiteRow {
                label: label.into(),
                url: url.into(),
            })
            .collect();
    ui.set_preview_sites(ModelRc::new(VecModel::from(sites)));

    // Attachments
    let att_rows: Vec<crate::OptionItem> = rt
        .attachments
        .iter()
        .map(|p| {
            let label = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string());
            let is_img = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"))
                .unwrap_or(false);
            crate::OptionItem {
                value: p.display().to_string().into(),
                label: label.into(),
                description: if is_img { "image" } else { "file" }.into(),
                selected: false,
            }
        })
        .collect();
    ui.set_attachments(ModelRc::new(VecModel::from(att_rows)));

    // Diff review comments
    let dc_rows: Vec<crate::OptionItem> = rt
        .diff_comments
        .iter()
        .map(|(target, comment)| crate::OptionItem {
            value: target.clone().into(),
            label: format!("{target}: {comment}").into(),
            description: comment.clone().into(),
            selected: true,
        })
        .collect();
    ui.set_diff_comments(ModelRc::new(VecModel::from(dc_rows)));

    // Todos
    let todo_rows: Vec<crate::TodoRow> = rt
        .todos
        .iter()
        .map(|t| crate::TodoRow {
            content: t.content.clone().into(),
            status: t.status.clone().into(),
        })
        .collect();
    ui.set_todos(ModelRc::new(VecModel::from(todo_rows)));

    sync_permission(ui, app);
}

fn sync_static_lists(ui: &AppWindow, app: &App) {
    ui.set_slash_commands(ModelRc::new(VecModel::from(build_slash_commands(app, ""))));
    sync_appearance_to_ui(ui, &app.settings);
    sync_env_lists_to_ui(ui, app);
}

fn short_path(path: &str, root: &Path) -> String {
    let root_str = root.to_string_lossy().replace('\\', "/");
    let norm = path.replace('\\', "/");
    norm.strip_prefix(&root_str)
        .map(|s| s.trim_start_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(norm)
}

pub(crate) fn push_block_rt(rt: &mut SessionRuntime, block: TranscriptBlock) {
    rt.blocks.push(block);
    if rt.blocks.len() > 280 {
        let excess = rt.blocks.len() - 280;
        rt.blocks.drain(0..excess);
    }
}

fn push_block(app: &mut App, block: TranscriptBlock) {
    push_block_rt(app.active_rt_mut(), block);
}

/// `/clear` empties the transcript.
///
/// Clearing only the local blocks used to leave the engine's session context
/// intact, so the very next prompt still carried the whole conversation. Unless
/// a turn is running, the engine session is restarted as well.
fn build_enriched_engine_prompt(
    state: &App,
    browser_url: &str,
    user_trimmed: &str,
    diff_comments: &[(String, String)],
) -> String {
    let base = format_prompt_with_diff_comments(user_trimmed, diff_comments);
    if user_trimmed.starts_with('/') {
        return base;
    }

    let _ = (state, browser_url);
    base
}

pub(crate) fn perform_redo(app: &Rc<RefCell<App>>, ui: &AppWindow) {
    let (redone_turn, restored_files, restored_prompt, ws) = {
        let mut state = app.borrow_mut();
        let rt = state.active_rt_mut();
        if rt.turns.active {
            show_notice(ui, "Wait for the active turn to finish before redoing.", false);
            return;
        }
        let ws = rt.cwd.clone();
        let file_res = rt.snapshots.redo_last(&ws);
        let undone_turn = rt.undone_turns.pop();
        if file_res.is_none() && undone_turn.is_none() {
            show_notice(ui, "Nothing to redo — use /undo first to revert a turn.", false);
            return;
        }
        let mut restored_prompt = String::new();
        let mut turn_id = file_res.map(|(t, _)| t).unwrap_or(0);
        let restored_files = file_res.map(|(_, c)| c).unwrap_or(0);
        if let Some(mut undone) = undone_turn {
            turn_id = undone.turn_id.max(turn_id);
            restored_prompt = undone.prompt;
            if let Some(last) = rt.blocks.last() {
                if last.id.starts_with("rev_") && last.kind == 7 {
                    rt.blocks.pop();
                }
            }
            rt.blocks.append(&mut undone.blocks);
            rt.current_turn_id = rt.current_turn_id.max(turn_id);
            if let Some(hist) = undone.fast_chat_history.take() {
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.set_history(hist);
                }
            }
        }
        state.save_active_local_blocks();
        state.persist_sessions();
        (turn_id, restored_files, restored_prompt, ws)
    };
    if restored_files > 0 {
        spawn_changes_refresh(app.borrow().bg_tx.clone(), ws);
    }
    if !restored_prompt.is_empty() && ui.get_composer().as_str().trim() == restored_prompt.trim() {
        ui.set_composer("".into());
    }
    let msg = if restored_files > 0 {
        format!("Redid turn {redone_turn} ({restored_files} file(s) restored)")
    } else {
        format!("Redid turn {redone_turn}")
    };
    ui.set_status(msg.clone().into());
    show_notice(ui, &msg, false);
    refresh(ui, &app.borrow());
}

fn clear_transcript(app: &Rc<RefCell<App>>, ui: &AppWindow) {
    let busy = app.borrow().active_rt().turns.active;
    {
        let mut state = app.borrow_mut();
        {
            let rt = state.active_rt_mut();
            rt.blocks.clear();
            rt.collapsed_turns.clear();
            rt.block_feedback.clear();
            rt.last_error.clear();
            rt.pending_bash_commands.clear();
            if !busy {
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.clear_history();
                }
            }
        }
        if !busy {
            state.save_active_local_blocks();
            state.persist_sessions();
        }
        state.transcript_fingerprint.set(None);
    }
    if busy {
        show_notice(
            ui,
            "Transcript cleared — the running turn keeps its context.",
            false,
        );
        refresh(ui, &app.borrow());
    } else {
        ui.invoke_new_session();
    }
}

fn sync_persistent_keep_awake(state: &mut App) {
    let want = state.settings.persistent_keep_awake
        && state
            .runtimes
            .values()
            .any(|rt| rt.persistent.as_ref().is_some_and(|p| p.status.is_live()));
    if want != state.keep_awake_on {
        core::persistent::set_system_keep_awake(want);
        state.keep_awake_on = want;
    }
}

fn dispatch_persistent_cycle_turn(
    state: &mut App,
    ui: &AppWindow,
    key: &str,
    prompt: String,
    badge_title: &str,
) -> bool {
    let model = engine_model(&state.settings);
    state.work_seq += 1;
    let seq = state.work_seq;
    let is_active = state.active_key == key;
    let Some(rt) = state.runtime_mut(key) else {
        return false;
    };
    if rt.engine.is_none() {
        let ws = rt.cwd.clone();
        let init = if rt.is_remote_bound {
            engine::worker::InitialSession::Load {
                session_id: rt.session_key.clone(),
                workspace: ws,
                model,
            }
        } else {
            engine::worker::InitialSession::New {
                workspace: ws,
                model,
            }
        };
        rt.engine = Some(engine::worker::EngineWorker::start_with(init));
    }
    let outcome = rt.turns.submit(prompt.clone(), Vec::new());
    if outcome == Submit::Send {
        rt.current_turn_id += 1;
        let tid = rt.current_turn_id;
        let work_id = format!("work_{seq}");
        rt.active_working_id = Some(work_id.clone());
        rt.turn_started_at = Some(Instant::now());
        push_block_rt(
            rt,
            TranscriptBlock {
                id: work_id,
                kind: 1,
                title: badge_title.to_string(),
                subtitle: String::new(),
                file_path: String::new(),
                body: String::new(),
                expanded: true,
                running: true,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: tid,
            },
        );
        if let Some(engine) = rt.engine.as_ref() {
            engine.prompt(prompt, Vec::new());
        }
        if is_active {
            ui.set_status(badge_title.into());
            ui.set_elapsed_label("Working · 0s".into());
        }
        return true;
    }
    false
}

fn poll_persistent_runs(state: &mut App, ui: &AppWindow) -> bool {
    let now = Instant::now();
    let mut ready: Vec<(String, String, String)> = Vec::new();
    for (key, rt) in &mut state.runtimes {
        if rt.turns.active || rt.compacting_turn {
            continue;
        }
        if let Some(ref mut pers) = rt.persistent {
            if !pers.status.is_live() {
                continue;
            }
            if let (Some(due), Some(prompt)) = (pers.pending_dispatch_at, pers.pending_prompt.as_ref()) {
                if now >= due {
                    let prompt_owned = prompt.clone();
                    pers.pending_dispatch_at = None;
                    pers.pending_prompt = None;
                    pers.next_retry_at_unix = None;
                    if pers.status == core::persistent::PersistentStatus::WaitingBackoff {
                        pers.status = core::persistent::PersistentStatus::Running;
                    }
                    let title = format!("Persistent · Cycle {} ({})", pers.cycle, pers.phase.label());
                    ready.push((key.clone(), prompt_owned, title));
                }
            }
        }
    }
    let mut changed = false;
    for (key, prompt, title) in ready {
        if dispatch_persistent_cycle_turn(state, ui, &key, prompt, &title) {
            changed = true;
        }
    }
    sync_persistent_keep_awake(state);
    changed
}

fn start_prompt_turn(app: &Rc<RefCell<App>>, ui: &AppWindow, raw: &str) {
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    if trimmed == "/new" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        ui.invoke_new_session();
        return;
    }
    if trimmed == "/clear" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        clear_transcript(app, ui);
        return;
    }
    if trimmed == "/model" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        ui.set_model_picker_open(true);
        return;
    }
    if trimmed == "/help" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        ui.set_help_modal_open(true);
        return;
    }
    // If this is the first message in a chat with no chosen project, prompt
    // the user to create a project first instead of sending right away.
    {
        let state = app.borrow();
        let sess = state.store.sessions.get(state.active);
        let untouched = sess
            .map(|s| s.messages.is_empty() && s.fast_chat_history.is_empty())
            .unwrap_or(true);
        let cwd = sess.map(|s| s.cwd.clone()).unwrap_or_default();
        let chosen = !cwd.trim().is_empty()
            && !core::settings::is_unassigned_workspace(Path::new(&cwd))
            && (state
                .settings
                .recent_workspaces
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&cwd))
                || (!state.settings.last_workspace.is_empty()
                    && state.settings.last_workspace.eq_ignore_ascii_case(&cwd)));
        if untouched && !chosen && state.code_chat_mode != 1 {
            drop(state);
            let mut state = app.borrow_mut();
            state.pending_new_project_prompt = Some(trimmed.clone());
            drop(state);
            ui.set_composer("".into());
            ui.set_new_project_open(true);
            ui.set_new_project_name(SharedString::default());
            ui.set_new_project_folder(SharedString::default());
            ui.set_new_project_tab(0);
            ui.set_new_project_template(SharedString::from("web"));
            ui.set_status("Create a project to start chatting".into());
            refresh(ui, &app.borrow());
            return;
        }
    }
    if trimmed == "/compact" || trimmed.starts_with("/compact ") {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        start_compaction_turn(app, ui, false);
        return;
    }
    if trimmed == "/review" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        if app.borrow().code_chat_mode == 1 {
            show_notice(
                ui,
                "/review is available in Code mode — switch to Code mode to review git diffs.",
                false,
            );
            return;
        }
        ui.invoke_run_review();
        return;
    }
    if trimmed == "/undo" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        if app.borrow().code_chat_mode == 1 {
            show_notice(
                ui,
                "/undo is available in Code mode — switch to Code mode to rewind file changes.",
                false,
            );
            return;
        }
        let tid = app.borrow().active_rt().current_turn_id;
        if tid > 0 {
            ui.invoke_revert_turn(tid);
        } else {
            show_notice(ui, "Nothing to undo in this chat yet.", false);
        }
        return;
    }
    if trimmed == "/redo" {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        if app.borrow().code_chat_mode == 1 {
            show_notice(
                ui,
                "/redo is available in Code mode — switch to Code mode to reapply file changes.",
                false,
            );
            return;
        }
        perform_redo(app, ui);
        return;
    }
    if trimmed == "/persistent" || trimmed.starts_with("/persistent ") {
        ui.set_composer("".into());
        ui.set_slash_menu_open(false);
        if app.borrow().code_chat_mode == 1 {
            show_notice(
                ui,
                "/persistent is available in Code mode — switch to Code mode for autonomous multi-hour runs.",
                false,
            );
            return;
        }
        let arg = trimmed.strip_prefix("/persistent").unwrap_or("").trim().to_ascii_lowercase();
        match arg.as_str() {
            "pause" => {
                ui.invoke_persistent_pause_toggle();
            }
            "resume" => {
                ui.invoke_persistent_resume();
            }
            "stop" => {
                ui.invoke_persistent_stop();
            }
            _ => {
                let next_mode = if app.borrow().active_rt().ui_mode == "persistent" {
                    "build"
                } else {
                    "persistent"
                };
                ui.invoke_select_mode(next_mode.into());
            }
        }
        return;
    }
    if let Some(shell_cmd) = trimmed.strip_prefix('!') {
        // Chat mode is text-only: never run shell commands from Chat mode.
        if app.borrow().code_chat_mode == 1 {
            ui.set_composer("".into());
            ui.set_slash_menu_open(false);
            show_notice(
                ui,
                "Chat mode cannot change files or run commands. Switch to Code mode.",
                true,
            );
            ui.set_status("Chat mode cannot run commands".into());
            return;
        }
        let cmd = shell_cmd.trim().to_string();
        ui.set_slash_menu_open(false);
        if cmd.is_empty() {
            ui.set_composer("! ".into());
            ui.set_status("Type a shell command after ! (e.g. !git status)".into());
            return;
        }
        ui.set_composer("".into());
        // Clear previous turn's follow-up chips while generating the next answer.
        app.borrow_mut().active_rt_mut().followups.clear();
        {
            let mut state = app.borrow_mut();
            if !state.open_right_tabs.contains(&2) {
                state.open_right_tabs.push(2);
            }
            state.right_tab = 2;
            state.aux_open = true;
            ensure_pty_started(&mut state, ui);
            if let Some(pty) = state.pty_session.as_ref() {
                if let Err(err) = core::pty::send_line(pty, &cmd) {
                    show_notice(ui, &format!("Shell send failed: {err}"), true);
                } else {
                    append_pty_output(&mut state, &format!("\n> {cmd}\n"));
                    ui.set_status(format!("Sent to shell: {cmd}").into());
                }
            }
        }
        refresh(ui, &app.borrow());
        return;
    }

    let (attachments, diff_comments, use_fast_chat, pending_bash_for_fast_chat) = {
        let mut state = app.borrow_mut();
        let is_chat_mode = state.code_chat_mode == 1;
        let active_chat_model = state.effective_chat_model().to_string();
        let is_pers_mode = state.active_rt().ui_mode == "persistent";
        let (atts, dcs) = {
            let rt = state.active_rt_mut();
            (
                std::mem::take(&mut rt.attachments),
                std::mem::take(&mut rt.diff_comments),
            )
        };
        let use_fc = is_chat_mode
            && !is_pers_mode
            && !chat_prompt_needs_acp_mcp(&trimmed, &dcs)
            && engine::fast_chat::is_kilo_free_model(&active_chat_model);
        let bash = if use_fc {
            std::mem::take(&mut state.active_rt_mut().pending_bash_commands)
        } else {
            Vec::new()
        };
        (atts, dcs, use_fc, bash)
    };
    let mut sub_parts: Vec<String> = attachments
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    if !diff_comments.is_empty() {
        sub_parts.push(format!("{} diff comment(s)", diff_comments.len()));
    }
    let att_names = sub_parts.join(", ");
    let active_browser_url = ui.get_browser_url().to_string();
    app.borrow_mut().active_rt_mut().followups.clear();
    let mut engine_prompt = {
        let state = app.borrow();
        build_enriched_engine_prompt(&state, &active_browser_url, &trimmed, &diff_comments)
    };
    {
        let mut state = app.borrow_mut();
        if !use_fast_chat {
            state.active_rt_mut().pending_bash_commands.clear();
        }
        let max_hours = state.settings.persistent_max_hours;
        let active_key = state.active_key.clone();
        let is_pers_mode = state.active_rt().ui_mode == "persistent";
        if is_pers_mode {
            let ws = state.active_rt().cwd.clone();
            let pers_cfg = core::persistent::PersistentConfig {
                max_hours,
                ..Default::default()
            };
            let rt = state.active_rt_mut();
            let pers = core::persistent::PersistentRun::start_new(
                &active_key,
                &ws,
                &trimmed,
                pers_cfg,
            );
            engine_prompt = pers.build_initial_engine_wrap(&engine_prompt);
            rt.persistent = Some(pers);
            sync_persistent_keep_awake(&mut state);
        }
    }

    ui.set_composer("".into());
    ui.set_slash_menu_open(false);
    ui.set_mention_menu_open(false);
    ui.set_diff_comment_target("".into());
    ui.set_diff_comment_draft("".into());
    show_notice(ui, "", false);

    {
        let mut state = app.borrow_mut();
        if state.prompt_history.last() != Some(&trimmed) {
            state.prompt_history.push(trimmed.clone());
            if state.prompt_history.len() > 80 {
                let extra = state.prompt_history.len() - 80;
                state.prompt_history.drain(0..extra);
            }
        }
        state.prompt_hist_idx = state.prompt_history.len();
        state.work_seq += 1;
        let user_id = format!("u_{}", state.work_seq);
        let is_chat_mode = state.code_chat_mode == 1;
        let active_chat_model = state.effective_chat_model().to_string();
        let active_chat_effort = state.effective_chat_effort().to_string();
        let approval_mode = state.settings.approval_mode.clone();
        let known_models = state.kilo_free_models.clone();
        let active_key = state.active_key.clone();
        state.set_session_workspace_mode(&active_key, is_chat_mode);
        let saved_fc_history = state
            .store
            .sessions
            .iter()
            .find(|s| s.id == active_key)
            .map(|s| s.fast_chat_history.clone())
            .unwrap_or_default();
        let model = if is_chat_mode && !engine::fast_chat::is_kilo_free_model(&active_chat_model) {
            Some(active_chat_model.clone())
        } else if is_chat_mode {
            Some("opencode/deepseek-v4.1-flash-free".to_string())
        } else {
            engine_model(&state.settings)
        };
        let acp_supports_steering = state.active_rt().acp_supports_steering;
        {
            let rt = state.active_rt_mut();
            rt.last_error.clear();
            rt.last_user_prompt = trimmed.clone();
            rt.session_stopped_banner = false;
            rt.cancel_requested = false;
            rt.promoting_queued_turn = false;
            rt.current_turn_id += 1;
            let tid = rt.current_turn_id;
            let ws = rt.cwd.clone();
            if !use_fast_chat {
                rt.snapshots.record_turn_start(&ws, tid);
            }
            push_block_rt(
                rt,
                TranscriptBlock {
                    id: user_id,
                    kind: 0,
                    title: String::new(),
                    subtitle: att_names,
                    file_path: String::new(),
                    body: trimmed.clone(),
                    expanded: true,
                    running: false,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
            if use_fast_chat {
                ensure_fast_chat_handle(
                    rt,
                    &active_chat_model,
                    &active_chat_effort,
                    &approval_mode,
                    &known_models,
                    &saved_fc_history,
                );
                if let Some(fc) = rt.fast_chat.as_ref() {
                    for (cmd, out) in &pending_bash_for_fast_chat {
                        fc.inject_bash_context(cmd, out);
                    }
                }
                rt.ui_mode = "chat".to_string();
                rt.supports_steering = false;
                rt.config.current_model = active_chat_model.clone();
                rt.config.current_effort = active_chat_effort.clone();
                rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
            } else {
                rt.supports_steering = acp_supports_steering;
                if rt.engine.is_none() {
                    let init = if rt.is_remote_bound {
                        engine::worker::InitialSession::Load {
                            session_id: rt.session_key.clone(),
                            workspace: ws,
                            model,
                        }
                    } else {
                        engine::worker::InitialSession::New {
                            workspace: ws,
                            model,
                        }
                    };
                    let worker = engine::worker::EngineWorker::start_with(init);
                    if is_chat_mode {
                        worker.set_config("mode", "chat");
                        if !active_chat_effort.is_empty() {
                            worker.set_config("effort", active_chat_effort);
                        }
                    }
                    rt.engine = Some(worker);
                } else if is_chat_mode {
                    if let Some(engine) = rt.engine.as_ref() {
                        if rt.config.current_mode != "chat" {
                            engine.set_config("mode", "chat");
                        }
                        if let Some(m) = model.as_deref() {
                            if rt.config.current_model != m {
                                engine.set_config("model", m);
                                rt.config.current_model = m.to_string();
                            }
                        }
                        if !active_chat_effort.is_empty()
                            && rt.config.current_effort != active_chat_effort
                        {
                            engine.set_config("effort", active_chat_effort);
                        }
                    }
                }
                if is_chat_mode {
                    rt.ui_mode = "chat".to_string();
                }
            }
        }
        let active_idx = state.active;
        state.store.touch(active_idx, Some(&trimmed));
        state.save_active_local_blocks();
        state.persist_sessions();

        let (outcome, tid, work_id) = {
            state.work_seq += 1;
            let wid = format!("work_{}", state.work_seq);
            let rt = state.active_rt_mut();
            let outcome = rt.turns.submit(engine_prompt.clone(), attachments.clone());
            (outcome, rt.current_turn_id, wid)
        };
        if outcome == Submit::Send {
            let rt = state.active_rt_mut();
            rt.active_working_id = Some(work_id.clone());
            rt.turn_started_at = Some(Instant::now());
            push_block_rt(
                rt,
                TranscriptBlock {
                    id: work_id,
                    kind: 1,
                    title: "Working for 0s".to_string(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: String::new(),
                    expanded: true,
                    running: true,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
            if use_fast_chat {
                rt.active_turn_is_fast_chat = true;
                rt.pending_fast_chat_fallback = Some((engine_prompt.clone(), attachments.clone()));
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.prompt(engine_prompt, attachments);
                }
            } else {
                rt.active_turn_is_fast_chat = false;
                rt.pending_fast_chat_fallback = None;
                if let Some(engine) = rt.engine.as_ref() {
                    engine.prompt(engine_prompt, attachments);
                }
            }
            ui.set_status("Working…".into());
            ui.set_elapsed_label("Working · 0s".into());
        } else {
            ui.set_status("Queued behind active turn…".into());
        }
    }
    refresh(ui, &app.borrow());
}

fn dispatch_compaction_on_rt(
    rt: &mut SessionRuntime,
    work_seq: &mut u64,
    auto_compact_threshold: i64,
    automatic: bool,
) -> bool {
    if rt.engine.is_none() {
        return false;
    }
    rt.compacting_turn = true;
    rt.session_stopped_banner = false;
    rt.turns.active = true;
    *work_seq += 1;
    rt.current_turn_id += 1;
    let tid = rt.current_turn_id;
    let work_id = format!("work_{}", *work_seq);
    rt.active_working_id = Some(work_id.clone());
    rt.turn_started_at = Some(Instant::now());
    push_block_rt(
        rt,
        TranscriptBlock {
            id: work_id,
            kind: 1,
            title: if automatic {
                "Auto-compacting context…".to_string()
            } else {
                "Compacting context…".to_string()
            },
            subtitle: String::new(),
            file_path: String::new(),
            body: String::new(),
            expanded: true,
            running: true,
            failed: false,
            diff_added: 0,
            diff_removed: 0,
            turn_id: tid,
        },
    );
    *work_seq += 1;
    let cmp_id = format!("cmp_{}", *work_seq);
    push_block_rt(
        rt,
        TranscriptBlock {
            id: cmp_id,
            kind: 6,
            title: if automatic {
                format!("Auto-compacting context (≥{}% threshold)", auto_compact_threshold)
            } else {
                "Compacting context".to_string()
            },
            subtitle: "compact".to_string(),
            file_path: String::new(),
            body: String::new(),
            expanded: false,
            running: true,
            failed: false,
            diff_added: 0,
            diff_removed: 0,
            turn_id: tid,
        },
    );
    if let Some(engine) = rt.engine.as_ref() {
        engine.prompt(
            "/compact Summarize our conversation, modified files, decisions made, and exact next steps concisely so we can continue cleanly with reduced context.",
            Vec::new(),
        );
    }
    true
}

fn compact_fast_chat_on_rt(
    rt: &mut SessionRuntime,
    work_seq: &mut u64,
    chat_model: &str,
    chat_effort: &str,
    approval_mode: &str,
    known_models: &[engine::fast_chat::KiloFreeModel],
    saved_history: &[engine::fast_chat::SavedChatMessage],
    automatic: bool,
    auto_compact_threshold: i64,
) -> Option<bool> {
    if rt.fast_chat.is_none() && saved_history.is_empty() {
        return None;
    }
    ensure_fast_chat_handle(
        rt,
        chat_model,
        chat_effort,
        approval_mode,
        known_models,
        saved_history,
    );
    let compacted = rt.fast_chat.as_ref().is_some_and(|fc| fc.compact_history());
    if !compacted {
        return Some(false);
    }
    *work_seq += 1;
    let cmp_id = format!("cmp_{}", *work_seq);
    let tid = rt.current_turn_id;
    let kept = rt.fast_chat.as_ref().map(|fc| fc.history_len()).unwrap_or(0);
    push_block_rt(
        rt,
        TranscriptBlock {
            id: cmp_id,
            kind: 6,
            title: if automatic {
                format!(
                    "Auto-compacted context (≥{}% threshold)",
                    auto_compact_threshold
                )
            } else {
                "Compacted context".to_string()
            },
            subtitle: "compact".to_string(),
            file_path: String::new(),
            body: format!("Pruned earlier turns cleanly ({kept} messages active in Fast Chat history)."),
            expanded: false,
            running: false,
            failed: false,
            diff_added: 0,
            diff_removed: 0,
            turn_id: tid,
        },
    );
    rt.compacted_since_turn = tid;
    rt.compacted_block_offset = rt.blocks.len();
    let cap = engine::fast_chat::context_window_for_model(chat_model, known_models).max(32_000);
    rt.context_window_tokens = cap as u64;
    if let Some(fc) = rt.fast_chat.as_ref() {
        let est_chars: usize = fc.export_history().iter().map(|m| m.content.len() + 16).sum();
        rt.last_turn_tokens = ((est_chars / 4).max(512).min(cap / 2)) as u64;
    }
    Some(true)
}

fn start_compaction_turn(app: &Rc<RefCell<App>>, ui: &AppWindow, automatic: bool) {
    enum CompactOutcome {
        FastCompacted,
        FastAlreadyCompact,
        AcpStarted,
        Blocked,
    }
    let outcome = {
        let mut state = app.borrow_mut();
        if state.active_rt().turns.active {
            show_notice(ui, "Wait for active turn to finish before manual compaction.", false);
            return;
        }
        let active_key = state.active_key.clone();
        if state.session_uses_fast_chat(&active_key) {
            let chat_model = state.effective_chat_model().to_string();
            let chat_effort = state.effective_chat_effort().to_string();
            let approval_mode = state.settings.approval_mode.clone();
            let known_models = state.kilo_free_models.clone();
            let thresh = state.settings.auto_compact_threshold;
            let saved_history = state
                .store
                .sessions
                .iter()
                .find(|s| s.id == active_key)
                .map(|s| s.fast_chat_history.clone())
                .unwrap_or_default();
            let mut seq = state.work_seq;
            let res = compact_fast_chat_on_rt(
                state.active_rt_mut(),
                &mut seq,
                &chat_model,
                &chat_effort,
                &approval_mode,
                &known_models,
                &saved_history,
                automatic,
                thresh,
            );
            state.work_seq = seq;
            match res {
                Some(true) => {
                    state.save_active_local_blocks();
                    state.persist_sessions();
                    CompactOutcome::FastCompacted
                }
                Some(false) | None => CompactOutcome::FastAlreadyCompact,
            }
        } else {
            if state.active_rt().engine.is_none() {
                show_notice(ui, "Engine is not running — restart the engine or check your installation.", true);
                return;
            }
            let thresh = state.settings.auto_compact_threshold;
            let mut seq = state.work_seq;
            let ok = dispatch_compaction_on_rt(state.active_rt_mut(), &mut seq, thresh, automatic);
            state.work_seq = seq;
            if ok {
                CompactOutcome::AcpStarted
            } else {
                CompactOutcome::Blocked
            }
        }
    };
    match outcome {
        CompactOutcome::FastCompacted => {
            ui.set_status("Context compacted".into());
            show_notice(ui, "Compacted Fast Chat history to free context space.", false);
            refresh(ui, &app.borrow());
        }
        CompactOutcome::FastAlreadyCompact => {
            show_notice(ui, "Conversation is already compact — nothing to summarize.", false);
        }
        CompactOutcome::AcpStarted => {
            ui.set_status("Compacting context…".into());
            ui.set_elapsed_label("Compacting · 0s".into());
            refresh(ui, &app.borrow());
        }
        CompactOutcome::Blocked => {}
    }
}

pub(crate) fn dispatch_next_queued_turn(
    state: &mut App,
    key: &str,
    ui_opt: Option<&AppWindow>,
) -> bool {
    let is_chat_mode = state.session_uses_chat_mode(key);
    let chat_model = state.effective_chat_model().to_string();
    let chat_effort = state.effective_chat_effort().to_string();
    let approval_mode = state.settings.approval_mode.clone();
    let known_models = state.kilo_free_models.clone();
    let saved_fc_history = state
        .store
        .sessions
        .iter()
        .find(|s| s.id == key)
        .map(|s| s.fast_chat_history.clone())
        .unwrap_or_default();
    let fallback_acp_model = if is_chat_mode && !engine::fast_chat::is_kilo_free_model(&chat_model) {
        Some(chat_model.clone())
    } else if is_chat_mode {
        Some("opencode/deepseek-v4.1-flash-free".to_string())
    } else {
        engine_model(&state.settings)
    };
    let mut seq = state.work_seq;
    let mut started = false;
    let mut engine_missing = false;
    let is_active = state.active_key == key;
    if let Some(rt) = state.runtime_mut(key) {
        if let Some((next_prompt, next_att)) = rt.turns.finished() {
            seq += 1;
            rt.current_turn_id += 1;
            rt.cancel_requested = false;
            rt.promoting_queued_turn = false;
            let tid = rt.current_turn_id;
            let work_id = format!("work_{seq}");
            rt.active_working_id = Some(work_id.clone());
            rt.turn_started_at = Some(Instant::now());
            push_block_rt(
                rt,
                TranscriptBlock {
                    id: work_id,
                    kind: 1,
                    title: "Working for 0s".to_string(),
                    subtitle: String::new(),
                    file_path: String::new(),
                    body: String::new(),
                    expanded: true,
                    running: true,
                    failed: false,
                    diff_added: 0,
                    diff_removed: 0,
                    turn_id: tid,
                },
            );
            let next_use_fast_chat = is_chat_mode
                && rt.ui_mode != "persistent"
                && !chat_prompt_needs_acp_mcp(&next_prompt, &[])
                && engine::fast_chat::is_kilo_free_model(&chat_model);
            if next_use_fast_chat {
                ensure_fast_chat_handle(
                    rt,
                    &chat_model,
                    &chat_effort,
                    &approval_mode,
                    &known_models,
                    &saved_fc_history,
                );
                rt.ui_mode = "chat".to_string();
                rt.supports_steering = false;
                rt.config.current_model = chat_model;
                rt.config.current_effort = chat_effort;
                rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
                rt.active_turn_is_fast_chat = true;
                rt.pending_fast_chat_fallback = Some((next_prompt.clone(), next_att.clone()));
                if let Some(fc) = rt.fast_chat.as_ref() {
                    fc.prompt(next_prompt, next_att);
                    started = true;
                } else {
                    rt.turns.failed();
                    engine_missing = true;
                }
            } else {
                rt.active_turn_is_fast_chat = false;
                rt.pending_fast_chat_fallback = None;
                rt.supports_steering = rt.acp_supports_steering;
                if rt.engine.is_none() {
                    let ws = rt.cwd.clone();
                    let init = if rt.is_remote_bound {
                        engine::worker::InitialSession::Load {
                            session_id: rt.session_key.clone(),
                            workspace: ws,
                            model: fallback_acp_model,
                        }
                    } else {
                        engine::worker::InitialSession::New {
                            workspace: ws,
                            model: fallback_acp_model,
                        }
                    };
                    let worker = engine::worker::EngineWorker::start_with(init);
                    if is_chat_mode {
                        worker.set_config("mode", "chat");
                    }
                    rt.engine = Some(worker);
                }
                if let Some(engine) = rt.engine.as_ref() {
                    engine.prompt(next_prompt, next_att);
                    started = true;
                } else {
                    rt.turns.failed();
                    engine_missing = true;
                }
            }
        }
    }
    state.work_seq = seq;
    if let Some(ui) = ui_opt.filter(|_| is_active) {
        if started {
            ui.set_status("Working…".into());
            ui.set_elapsed_label("Working · 0s".into());
        } else if engine_missing {
            ui.set_status("Engine error".into());
        }
    }
    started
}

fn answer_permission(app: &Rc<RefCell<App>>, ui: &AppWindow, choice: PermissionChoice) {
    {
        let mut state = app.borrow_mut();
        state.work_seq += 1;
        let id = format!("perm_{}", state.work_seq);
        let rt = state.active_rt_mut();
        let Some(pending) = rt.permissions.pop_front() else {
            return;
        };
        if let Some(fc) = rt
            .fast_chat
            .as_ref()
            .filter(|fc| fc.owns_permission_request(pending.request_id))
        {
            fc.answer_permission(pending.request_id, choice);
        } else if pending.request_id < 1_000_000 {
            if let Some(engine) = rt.engine.as_ref() {
                engine.answer_permission(pending.request_id, choice);
            }
        }
        let label = match choice {
            PermissionChoice::AllowOnce => "Allowed once",
            PermissionChoice::AllowAlways => "Always allowed",
            PermissionChoice::Reject => "Rejected",
        };
        let tid = rt.current_turn_id;
        push_block_rt(
            rt,
            TranscriptBlock {
                id,
                kind: 7,
                title: String::new(),
                subtitle: String::new(),
                file_path: String::new(),
                body: format!("{label}: {}", pending.title),
                expanded: false,
                running: false,
                failed: choice == PermissionChoice::Reject,
                diff_added: 0,
                diff_removed: 0,
                turn_id: tid,
            },
        );
    }
    ui.set_status("Working…".into());
    refresh(ui, &app.borrow());
}

/// Push a notice strip into the composer footer.
///
/// `is_error` drives the colour and wrapping in the UI: failures used to be
/// rendered in the brand accent and elided at one line, which made an engine
/// crash look like a success hint with a truncated message.
fn show_notice(ui: &AppWindow, text: &str, is_error: bool) {
    ui.set_notice(text.into());
    ui.set_notice_is_error(is_error);
}

fn turn_failure_notice(app: &App, detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("not running") || lower.contains("could not start") {
        return "Engine couldn't start — check that the bundled engine executable is present.".into();
    }
    if lower.contains("rate limit") || lower.contains("429") || lower.contains("too many requests") {
        return "Provider rate limit reached — switch models or retry in a moment.".into();
    }
    if detail.trim().is_empty() {
        return "Turn failed — check your model or provider configuration.".into();
    }
    if app.settings.model.is_empty() && detail.contains("credits") {
        return "That model requires credits — click the model chip to pick a free model.".into();
    }
    format!("Turn failed: {}", scrub_engine_brand_for_ui(detail))
}

fn activate_workspace_views_only(state: &mut App, ui: &AppWindow, folder: PathBuf) {
    let prev_ws = state.settings.workspace();
    let folder_str = folder.display().to_string();
    let is_valid_project = !folder_str.trim().is_empty()
        && folder.is_dir()
        && !core::settings::is_unassigned_workspace(&folder);
    let ws_changed = is_valid_project && folder != prev_ws;
    let recent_changed = is_valid_project
        && state
            .settings
            .recent_workspaces
            .first()
            .is_none_or(|w| !w.eq_ignore_ascii_case(&folder_str));
    if ws_changed || recent_changed {
        state.settings.last_workspace = folder_str.clone();
        state
            .settings
            .recent_workspaces
            .retain(|w| !w.trim().is_empty() && !w.eq_ignore_ascii_case(&folder_str));
        state.settings.recent_workspaces.insert(0, folder_str);
        state.settings.recent_workspaces.truncate(10);
        state.persist_settings();
    }

    if folder != prev_ws {
        state.current_rel_dir.clear();
        state.file_filter.clear();
        FILE_SEARCH_GEN.fetch_add(1, Ordering::SeqCst);
        // Drop the old repository's inspector data before the new refresh lands.
        state.branch.clear();
        state.git_branch_list.clear();
        state.git_worktrees.clear();
        state.is_worktree = false;
        state.git_author.clear();
        state.repo_instructions_text.clear();
        state.changed_files.clear();
        state.selected_diff_path.clear();
        state.selected_diff_text.clear();
        ui.set_file_filter("".into());
        state.selected_file_path.clear();
        state.selected_file_preview.clear();
        ui.set_selected_file_path("".into());
        ui.set_selected_file_preview("".into());
        state.shell_cwd = folder.clone();
        ui.set_shell_cwd(folder.display().to_string().into());
        if state.pty_session.is_some() {
            restart_pty(state, ui);
        }
        sync_workspace_views(ui, state);
        spawn_changes_refresh(state.bg_tx.clone(), folder.clone());
        spawn_env_info_refresh(state.bg_tx.clone(), folder);
    }
}

fn open_new_session_in(
    state: &mut App,
    ui: &AppWindow,
    folder: PathBuf,
    status_msg: &str,
) {
    state.save_active_local_blocks();
    let is_chat_mode = state.code_chat_mode == 1;
    let is_explicit_project = !is_chat_mode
        && !folder.as_os_str().is_empty()
        && folder.is_dir()
        && !core::settings::is_unassigned_workspace(&folder)
        && state.settings.has_explicit_project();
    let session_cwd = if is_explicit_project {
        folder.display().to_string()
    } else {
        String::new()
    };
    let protected = state.protected_session_ids();
    let idx = state
        .store
        .create_in_workspace_protected(&session_cwd, &protected);
    state.active = idx;
    let sid = state
        .store
        .sessions
        .get(idx)
        .map(|s| s.id.clone())
        .unwrap_or_default();
    state.active_key = sid.clone();
    state.set_session_workspace_mode(&sid, is_chat_mode);
    let mut rt = SessionRuntime::new(sid.clone(), folder.clone(), false);
    if is_chat_mode {
        let chat_model = state.effective_chat_model().to_string();
        let chat_effort = state.effective_chat_effort().to_string();
        state.chat_model = chat_model.clone();
        state.chat_effort = chat_effort.clone();
        rt.ui_mode = "chat".to_string();
        rt.config.models = state.cached_acp_models.clone();
        rt.config.current_model = chat_model.clone();
        rt.config.current_effort = chat_effort.clone();
        if engine::fast_chat::is_kilo_free_model(&chat_model) {
            rt.supports_steering = false;
            rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
        } else {
            let worker = engine::worker::EngineWorker::start_with(
                engine::worker::InitialSession::New {
                    workspace: folder.clone(),
                    model: Some(chat_model),
                },
            );
            worker.set_config("mode", "chat");
            if !chat_effort.is_empty() {
                worker.set_config("effort", chat_effort);
            }
            rt.engine = Some(worker);
        }
    } else if is_explicit_project {
        let model = engine_model(&state.settings);
        rt.engine = Some(engine::worker::EngineWorker::start_with(
            engine::worker::InitialSession::New {
                workspace: folder.clone(),
                model,
            },
        ));
    }
    state.runtimes.insert(sid.clone(), rt);
    state.ensure_tab_open(&sid);
    state.record_history(&sid);
    state.persist_sessions();
    state.transcript_fingerprint.set(None);
    if is_explicit_project {
        activate_workspace_views_only(state, ui, folder);
    }
    sync_config_to_ui(ui, state);
    sync_active_session_bar(ui, state);
    ui.set_attachment_preview_open(false);
    ui.set_attachment_preview_title(SharedString::default());
    ui.set_attachment_preview_meta(SharedString::default());
    ui.set_attachment_preview_body(SharedString::default());
    ui.set_status(status_msg.into());
}

fn switch_to_session(state: &mut App, ui: &AppWindow, idx: usize, record_nav: bool) {
    if idx >= state.store.sessions.len() {
        return;
    }
    state.save_active_local_blocks();
    state.persist_sessions();
    state.active = idx;
    let sess_snapshot = state.store.sessions[idx].clone();
    let sid = sess_snapshot.id.clone();
    state.active_key = sid.clone();
    state.unread_sessions.remove(&sid);
    let is_oc = sess_snapshot.is_opencode;
    let cwd_str = sess_snapshot.cwd.clone();
    let has_explicit_session_ws = !cwd_str.trim().is_empty()
        && !core::settings::is_unassigned_workspace(Path::new(&cwd_str))
        && PathBuf::from(&cwd_str).is_dir();
    let ws = if has_explicit_session_ws {
        PathBuf::from(&cwd_str)
    } else {
        state.settings.workspace()
    };

    if let Some(target_chat) = sess_snapshot.resolved_workspace_mode() {
        set_code_chat_mode(state, ui, if target_chat { 1 } else { 0 }, false);
    }

    state.ensure_tab_open(&sid);
    if record_nav {
        state.record_history(&sid);
    }
    state.ensure_runtime_for_session(idx);
    state.transcript_fingerprint.set(None);
    ui.set_attachment_preview_open(false);
    ui.set_attachment_preview_title(SharedString::default());
    ui.set_attachment_preview_meta(SharedString::default());
    ui.set_attachment_preview_body(SharedString::default());
    if has_explicit_session_ws {
        activate_workspace_views_only(state, ui, PathBuf::from(cwd_str));
    }

    let is_chat_mode = state.code_chat_mode == 1;
    let chat_model = state.effective_chat_model().to_string();
    let chat_effort = state.effective_chat_effort().to_string();
    let approval_mode = state.settings.approval_mode.clone();
    let known_models = state.kilo_free_models.clone();
    let code_ui_mode = state.code_ui_mode.clone();
    let is_kilo_chat = is_chat_mode && engine::fast_chat::is_kilo_free_model(&chat_model);
    let prefer_fast_chat = is_kilo_chat
        && (!is_oc
            || sess_snapshot.workspace_mode.eq_ignore_ascii_case("chat")
            || !sess_snapshot.fast_chat_history.is_empty());

    let status_text: String;
    if prefer_fast_chat {
        let cached = state.cached_acp_models.clone();
        let saved_history = sess_snapshot.fast_chat_history.clone();
        if let Some(rt) = state.runtime_mut(&sid) {
            rt.ui_mode = "chat".to_string();
            rt.supports_steering = false;
            if rt.config.models.is_empty() {
                rt.config.models = cached;
            }
            rt.config.current_model = chat_model.clone();
            rt.config.current_effort = chat_effort.clone();
            rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
            if rt.fast_chat.is_some() || !saved_history.is_empty() {
                ensure_fast_chat_handle(
                    rt,
                    &chat_model,
                    &chat_effort,
                    &approval_mode,
                    &known_models,
                    &saved_history,
                );
            }
        }
        let rt = state.active_rt();
        status_text = if rt.compacting_turn {
            "Compacting context…".to_string()
        } else if !rt.permissions.is_empty() {
            "Waiting for approval".to_string()
        } else if rt.turns.active {
            "Working…".to_string()
        } else if !rt.last_error.is_empty() {
            "Engine error".to_string()
        } else {
            "Fast Chat ready".to_string()
        };
    } else {
        let needs_worker = state
            .runtime(&sid)
            .is_some_and(|rt| rt.engine.is_none());
        if needs_worker {
            let model = if is_chat_mode && !engine::fast_chat::is_kilo_free_model(&chat_model) {
                Some(chat_model.clone())
            } else {
                engine_model(&state.settings)
            };
            if is_oc {
                let mut has_cached = false;
                if let Some(rt) = state.runtime_mut(&sid) {
                    has_cached = !rt.blocks.is_empty();
                    rt.replaying = true;
                    rt.replay_clear_pending = has_cached;
                    if !has_cached {
                        rt.blocks.clear();
                        rt.compacted_block_offset = 0;
                        rt.current_turn_id = 0;
                    }
                    let worker = engine::worker::EngineWorker::start_with(
                        engine::worker::InitialSession::Load {
                            session_id: sid.clone(),
                            workspace: ws.clone(),
                            model: model.clone(),
                        },
                    );
                    if is_chat_mode {
                        worker.set_config("mode", "chat");
                        if !chat_effort.is_empty() {
                            worker.set_config("effort", chat_effort.clone());
                        }
                        rt.ui_mode = "chat".to_string();
                        if let Some(m) = model {
                            rt.config.current_model = m;
                        }
                    }
                    rt.engine = Some(worker);
                    rt.supports_steering = rt.acp_supports_steering;
                }
                status_text = if has_cached {
                    "Ready".to_string()
                } else {
                    "Loading session…".to_string()
                };
            } else {
                if let Some(rt) = state.runtime_mut(&sid) {
                    let worker = engine::worker::EngineWorker::start_with(
                        engine::worker::InitialSession::New {
                            workspace: ws.clone(),
                            model: model.clone(),
                        },
                    );
                    if is_chat_mode {
                        worker.set_config("mode", "chat");
                        if !chat_effort.is_empty() {
                            worker.set_config("effort", chat_effort.clone());
                        }
                        rt.ui_mode = "chat".to_string();
                        if let Some(m) = model {
                            rt.config.current_model = m;
                        }
                    }
                    rt.engine = Some(worker);
                    rt.supports_steering = rt.acp_supports_steering;
                }
                status_text = "Local chat ready".to_string();
            }
        } else {
            let code_model = state.code_model.clone();
            let code_effort = state.code_effort.clone();
            if let Some(rt) = state.runtime_mut(&sid) {
                rt.supports_steering = rt.acp_supports_steering;
                if is_chat_mode {
                    if rt.ui_mode != "chat" {
                        rt.ui_mode = "chat".to_string();
                    }
                    if let Some(engine) = rt.engine.as_ref() {
                        if rt.config.current_mode != "chat" {
                            engine.set_config("mode", "chat");
                        }
                        if !engine::fast_chat::is_kilo_free_model(&chat_model)
                            && rt.config.current_model != chat_model
                        {
                            engine.set_config("model", chat_model.clone());
                            rt.config.current_model = chat_model;
                        }
                        if !chat_effort.is_empty() && rt.config.current_effort != chat_effort {
                            engine.set_config("effort", chat_effort.clone());
                            rt.config.current_effort = chat_effort;
                        }
                    }
                } else if !is_chat_mode && rt.ui_mode == "chat" {
                    let target_mode = if code_ui_mode.is_empty() || code_ui_mode == "chat" {
                        "build".to_string()
                    } else {
                        code_ui_mode.clone()
                    };
                    let eng_mode = if target_mode == "persistent" {
                        "build".to_string()
                    } else {
                        target_mode.clone()
                    };
                    rt.ui_mode = target_mode;
                    if let Some(engine) = rt.engine.as_ref() {
                        engine.set_config("mode", eng_mode);
                        if !code_model.is_empty() {
                            engine.set_config("model", code_model);
                        }
                        if !code_effort.is_empty() {
                            engine.set_config("effort", code_effort);
                        }
                    }
                }
            }
            let rt = state.active_rt();
            status_text = if rt.compacting_turn {
                "Compacting context…".to_string()
            } else if !rt.permissions.is_empty() {
                "Waiting for approval".to_string()
            } else if rt.turns.active {
                "Working…".to_string()
            } else if !rt.last_error.is_empty() {
                "Engine error".to_string()
            } else {
                "Ready".to_string()
            };
        }
    }

    sync_config_to_ui(ui, state);
    sync_active_session_bar(ui, state);
    sync_usage_telemetry_to_ui(ui, state.active_session_id());
    ui.set_status(status_text.into());
}

fn ensure_open_right_tab(state: &mut App, tab: i32) {
    if !state.open_right_tabs.contains(&tab) {
        state.open_right_tabs.push(tab);
    }
    state.right_tab = tab;
    state.aux_open = true;
}

fn handle_ui_bridge_request(
    proc_path: &Path,
    ui: &AppWindow,
    app: &Rc<RefCell<App>>,
    browser_webview: &wry::WebView,
) {
    let raw = match std::fs::read_to_string(proc_path) {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = std::fs::remove_file(proc_path);
    let Some(bridge_dir) = proc_path.parent().map(Path::to_path_buf) else {
        return;
    };
    let Ok(req) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let id = req.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_empty() {
        return;
    }

    // Hard Rust-side Chat mode gate: refuse any mutating/terminal/browser-actuation bridge action.
    if app.borrow().code_chat_mode == 1
        && matches!(
            action,
            "terminal_run"
                | "terminal_read"
                | "terminal_echo"
                | "browser_open"
                | "browser_actuate"
                | "ui_open"
                | "memory_save"
        )
    {
        ui_bridge::write_bridge_response(
            &bridge_dir,
            &id,
            serde_json::json!({
                "ok": false,
                "error": engine::fast_chat::CHAT_MODE_BLOCKED_MESSAGE
            }),
        );
        return;
    }

    match action {
        "browser_open" => {
            let url = req.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
            let focus = req.get("focus").and_then(|v| v.as_bool()).unwrap_or(true);
            if let Err(err) = ui_bridge::validate_http_url(url) {
                ui_bridge::write_bridge_response(
                    &bridge_dir,
                    &id,
                    serde_json::json!({ "ok": false, "error": err }),
                );
                return;
            }
            if focus {
                let mut state = app.borrow_mut();
                ensure_open_right_tab(&mut state, 0);
            }
            let _ = browser_webview.load_url(url);
            ui.set_browser_url(url.into());
            refresh(ui, &app.borrow());
            ui_bridge::write_bridge_response(
                &bridge_dir,
                &id,
                serde_json::json!({ "ok": true, "url": url }),
            );
        }
        "browser_inspect" => {
            let cur_url = browser_webview.url().unwrap_or_default();
            if cur_url.is_empty() || cur_url == "about:blank" {
                ui_bridge::write_bridge_response(
                    &bridge_dir,
                    &id,
                    serde_json::json!({ "ok": true, "url": "about:blank" }),
                );
                return;
            }
            let responded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            ui_bridge::spawn_response_fallback(
                bridge_dir.clone(),
                id.clone(),
                responded.clone(),
                serde_json::json!({ "ok": false, "error": "WebView2 DOM inspection timed out" }),
                Duration::from_millis(1400),
            );
            let dir_cb = bridge_dir.clone();
            let id_cb = id.clone();
            let resp_cb = responded.clone();
            if let Err(err) = browser_webview.evaluate_script_with_callback(
                ui_bridge::build_inspect_js(),
                move |raw_json| {
                    if !resp_cb.swap(true, Ordering::AcqRel) {
                        ui_bridge::write_bridge_response(
                            &dir_cb,
                            &id_cb,
                            ui_bridge::parse_webview_eval_json(&raw_json),
                        );
                    }
                },
            ) {
                if !responded.swap(true, Ordering::AcqRel) {
                    ui_bridge::write_bridge_response(
                        &bridge_dir,
                        &id,
                        serde_json::json!({ "ok": false, "error": format!("eval error: {err}") }),
                    );
                }
            }
        }
        "browser_actuate" => {
            let cur_url = browser_webview.url().unwrap_or_default();
            if cur_url.is_empty() || cur_url == "about:blank" {
                ui_bridge::write_bridge_response(
                    &bridge_dir,
                    &id,
                    serde_json::json!({ "ok": false, "error": "Browser pane has no open HTTP page" }),
                );
                return;
            }
            let kind = req.get("kind").and_then(|v| v.as_str()).unwrap_or("click");
            let ref_id = req.get("ref_id").and_then(|v| v.as_str()).unwrap_or("");
            let selector = req.get("selector").and_then(|v| v.as_str()).unwrap_or("");
            let text = req.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let dir_arg = req.get("direction").and_then(|v| v.as_str()).unwrap_or("down");
            let js = ui_bridge::build_actuate_js(kind, ref_id, selector, text, dir_arg);

            let responded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            ui_bridge::spawn_response_fallback(
                bridge_dir.clone(),
                id.clone(),
                responded.clone(),
                serde_json::json!({ "ok": false, "error": "WebView2 actuation timed out" }),
                Duration::from_millis(1600),
            );
            let dir_cb = bridge_dir.clone();
            let id_cb = id.clone();
            let resp_cb = responded.clone();
            if let Err(err) = browser_webview.evaluate_script_with_callback(&js, move |raw_json| {
                if !resp_cb.swap(true, Ordering::AcqRel) {
                    ui_bridge::write_bridge_response(
                        &dir_cb,
                        &id_cb,
                        ui_bridge::parse_webview_eval_json(&raw_json),
                    );
                }
            }) {
                if !responded.swap(true, Ordering::AcqRel) {
                    ui_bridge::write_bridge_response(
                        &bridge_dir,
                        &id,
                        serde_json::json!({ "ok": false, "error": format!("eval error: {err}") }),
                    );
                }
            }
        }
        "terminal_read" => {
            let max_lines = req
                .get("lines")
                .and_then(|v| v.as_u64())
                .unwrap_or(80)
                .clamp(10, 400) as usize;
            let state = app.borrow();
            let all: Vec<&str> = state.pty_output.lines().collect();
            let start = all.len().saturating_sub(max_lines);
            let tail = all[start..].join("\n");
            ui_bridge::write_bridge_response(
                &bridge_dir,
                &id,
                serde_json::json!({
                    "ok": true,
                    "cwd": state.shell_cwd.display().to_string(),
                    "running": state.pty_running,
                    "output": tail
                }),
            );
        }
        "terminal_echo" => {
            let text = req.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if !text.is_empty() {
                {
                    let mut state = app.borrow_mut();
                    append_pty_output(&mut state, text);
                }
                refresh(ui, &app.borrow());
            }
            ui_bridge::write_bridge_response(&bridge_dir, &id, serde_json::json!({ "ok": true }));
        }
        "ui_open" => {
            let tab_name = req.get("tab").and_then(|v| v.as_str()).unwrap_or("");
            let file_path = req.get("file_path").and_then(|v| v.as_str()).unwrap_or("").trim();
            let url = req.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
            let mut opened_tab = None;
            {
                let mut state = app.borrow_mut();
                if let Some(tid) = ui_bridge::normalize_right_tab(tab_name) {
                    ensure_open_right_tab(&mut state, tid);
                    opened_tab = Some(tid);
                } else if !url.is_empty() {
                    ensure_open_right_tab(&mut state, 0);
                    opened_tab = Some(0);
                } else if !file_path.is_empty() {
                    ensure_open_right_tab(&mut state, 1);
                    opened_tab = Some(1);
                }
                if !file_path.is_empty() {
                    let root = state.settings.workspace();
                    let preview = core::workspace::read_file_preview(&root, file_path);
                    state.selected_file_path = file_path.to_string();
                    state.selected_file_preview = preview.clone();
                    ui.set_selected_file_path(file_path.into());
                    ui.set_selected_file_preview(preview.into());
                }
            }
            if !url.is_empty() && ui_bridge::validate_http_url(url).is_ok() {
                let _ = browser_webview.load_url(url);
                ui.set_browser_url(url.into());
            }
            refresh(ui, &app.borrow());
            ui_bridge::write_bridge_response(
                &bridge_dir,
                &id,
                serde_json::json!({ "ok": true, "tab": opened_tab }),
            );
        }
        "ui_state" => {
            let state = app.borrow();
            ui_bridge::write_bridge_response(
                &bridge_dir,
                &id,
                serde_json::json!({
                    "ok": true,
                    "browser_url": ui.get_browser_url().to_string(),
                    "right_tab": state.right_tab,
                    "aux_open": state.aux_open,
                    "selected_file_path": state.selected_file_path,
                    "selected_diff_path": state.selected_diff_path,
                    "branch": state.branch,
                    "code_chat_mode": state.code_chat_mode
                }),
            );
        }
        _ => {
            ui_bridge::write_bridge_response(
                &bridge_dir,
                &id,
                serde_json::json!({ "ok": false, "error": format!("unknown bridge action: {action}") }),
            );
        }
    }
}

fn engine_selftest() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn AttachConsole(dwProcessId: u32) -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    use engine::acp::Engine;
    use std::time::Duration;

    let settings = core::settings::Settings::load();
    let workspace = settings.workspace();
    let prompt = std::env::args()
        .skip_while(|arg| arg != "--acp-selftest")
        .nth(1)
        .unwrap_or_else(|| "Reply with exactly: ACP OK".to_string());

    println!("engine binary: {}", engine::acp::engine_binary().display());
    let mut engine = Engine::start(&workspace)?;
    let (session, cfg) = engine.new_session(&workspace)?;
    println!("session: {session} (models={}, modes={})", cfg.models.len(), cfg.modes.len());
    if let Some(model) = engine_model(&settings) {
        let _ = engine.set_model(&model);
        println!("model: {model}");
    }
    engine.prompt(&prompt)?;
    println!("prompt: {prompt}");

    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        match engine.wait_event(Duration::from_millis(500)) {
            Some(EngineEvent::Ready { agent, version, .. }) => println!("ready: {agent} {version}"),
            Some(EngineEvent::Update(u)) => println!("update: {u:?}"),
            Some(EngineEvent::TurnDone { ok, detail, .. }) => {
                println!("turn done: ok={ok} {detail}");
                break;
            }
            Some(EngineEvent::Failed(err)) => {
                println!("engine error: {err}");
                break;
            }
            Some(EngineEvent::Exited) => break,
            _ => {}
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--wiggle-mcp") {
        if let Err(err) = mcp_server::run_stdio_from_args() {
            eprintln!("wiggle-mcp error: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--acp-selftest") {
        return engine_selftest();
    }

    // Remove leftover suspicious temp copies of the app exe that older builds
    // or antivirus heuristics may have flagged (memory feature runs in-process).
    if let Ok(tmp) = std::env::temp_dir().read_dir() {
        for entry in tmp.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let is_suspicious = (name.starts_with("wiggle_memmory-")
                || name.starts_with("wiggle_memory-")
                || name.starts_with("wiggle-memmory-")
                || name.starts_with("wiggle-memory-"))
                && name.ends_with(".exe");
            if is_suspicious {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    // Disable Chromium/WebView2 elastic overscroll bounce so trackpad scrolling stays locked to app bounds.
    let existing_wv_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
    if !existing_wv_args.contains("ElasticOverscroll") {
        let next_args = if existing_wv_args.trim().is_empty() {
            "--disable-features=ElasticOverscroll".to_string()
        } else {
            format!("{existing_wv_args} --disable-features=ElasticOverscroll")
        };
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", next_args);
    }

    let mut settings = core::settings::Settings::load();
    // The workbench has a single shell now; the legacy theme value is kept only
    // so an old settings.json still loads cleanly.
    if settings.ui_theme != "modern" {
        settings.ui_theme = "modern".to_string();
    }
    let mut store = core::sessions::SessionStore::load();
    let unread_init: std::collections::HashSet<String> =
        store.sessions.iter().filter(|s| s.unread).map(|s| s.id.clone()).collect();
    let collapsed_init: std::collections::HashSet<String> =
        settings.collapsed_projects.iter().cloned().collect();
    let (bg_tx, bg_rx) = channel::<BgTaskEvent>();
    let today = today_date_str();
    let restored_daily_secs = if settings.daily_date == today {
        settings.daily_secs
    } else {
        0
    };
    let initial_ws = settings.workspace();
    let initial_ws_str = if settings.has_explicit_project() {
        initial_ws.display().to_string()
    } else {
        String::new()
    };

    let (initial_active_idx, initial_key) = if let Some(pos) = store
        .sessions
        .iter()
        .position(|s| {
            !s.archived
                && s.messages.is_empty()
                && s.fast_chat_history.is_empty()
                && (!s.is_opencode || s.name.trim() == "New chat")
        })
    {
        (pos, store.sessions[pos].id.clone())
    } else {
        let pos = store.create_in_workspace(&initial_ws_str);
        let id = store.sessions[pos].id.clone();
        (pos, id)
    };
    let initial_tab_ids = vec![initial_key.clone()];
    let initial_history = initial_tab_ids.clone();
    let mut initial_runtimes = BTreeMap::new();
    initial_runtimes.insert(
        initial_key.clone(),
        SessionRuntime::new(initial_key.clone(), initial_ws.clone(), false),
    );

    let initial_code_model = settings.model.clone();
    let initial_code_effort = settings.effort.clone();
    let initial_chat_model = if settings.chat_model.trim().is_empty() {
        engine::fast_chat::KILO_DEFAULT_MODEL.to_string()
    } else {
        settings.chat_model.clone()
    };
    let initial_chat_effort = if settings.chat_effort.trim().is_empty() {
        "minimal".to_string()
    } else {
        settings.chat_effort.clone()
    };

    let app = Rc::new(RefCell::new(App {
        settings,
        store,
        active: initial_active_idx,
        active_key: initial_key,
        runtimes: initial_runtimes,
        open_tab_ids: initial_tab_ids,
        nav_history: initial_history,
        nav_cursor: 0,
        collapsed_projects: collapsed_init,
        query: String::new(),
        renaming: -1,
        work_seq: 0,
        session_paused: false,
        daily_active_secs: restored_daily_secs,
        last_tick_at: Instant::now(),
        last_daily_save_secs: restored_daily_secs,
        model_query: String::new(),
        free_only: false,
        model_efforts: std::collections::HashMap::new(),
        model_efforts_rx: None,
        model_efforts_probed: false,
        current_rel_dir: String::new(),
        file_filter: String::new(),
        changes_filter: String::new(),
        selected_file_path: String::new(),
        selected_file_preview: String::new(),
        changed_files: Vec::new(),
        branch: String::new(),
        git_branch_list: Vec::new(),
        transcript_fingerprint: Cell::new(None),
        selected_diff_path: String::new(),
        selected_diff_text: String::new(),
        providers: Vec::new(),
        mcp_servers: Vec::new(),
        skills: Vec::new(),
        right_tab: 6,
        open_right_tabs: vec![6],
        aux_open: true,
        code_chat_mode: 0,
        code_aux_open: true,
        code_ui_mode: "build".to_string(),
        code_model: initial_code_model,
        code_effort: initial_code_effort,
        chat_model: initial_chat_model,
        chat_effort: initial_chat_effort,
        kilo_free_models: engine::fast_chat::verified_kilo_free_models(),
        cached_acp_models: Vec::new(),
        is_dictating: false,
        bg_tx,
        bg_rx,
        shell_cwd: initial_ws,
        shell_pid: std::sync::Arc::new(std::sync::Mutex::new(None)),
        shell_history: Vec::new(),
        shell_hist_idx: 0,
        prompt_history: Vec::new(),
        prompt_hist_idx: 0,
        pending_new_project_prompt: None,
        pty_session: None,
        pty_rx: None,
        pty_output: String::new(),
        pty_running: false,
        stderr_log: VecDeque::new(),
        notifications: VecDeque::new(),
        unread_sessions: unread_init,
        git_worktrees: Vec::new(),
        is_worktree: false,
        git_author: String::new(),
        keep_awake_on: false,
        engine_bin_path: "Bundled AI Engine (initializing…)".to_string(),
        repo_instructions_file: "WIGGLE.md".to_string(),
        repo_instructions_text: String::new(),
        settings_query: String::new(),
        boot_engine_connected: false,
        boot_engine_ready: false,
        boot_env_ready: false,
        boot_git_ready: false,
        boot_changes_ready: false,
        boot_completed: false,
        boot_started_at: Instant::now(),
        update: UpdateState::default(),
    }));

    let ui = AppWindow::new()?;
    let mut startup_warning: Option<String> = None;
    let bridge_dir = mcp_server::create_gui_bridge_dir();
    if let Some(dir) = bridge_dir.as_ref() {
        engine::worker::register_bridge_dir(dir.clone());
    }

    {
        let (workspace, model, auto_compact, compact_pct) = {
            let state = app.borrow();
            (
                state.settings.workspace(),
                engine_model(&state.settings),
                state.settings.auto_compact,
                state.settings.auto_compact_threshold,
            )
        };
        if let Err(err) =
            core::opencode_info::sync_opencode_compaction_config(auto_compact, compact_pct)
        {
            startup_warning = Some(format!(
                "Could not update the engine compaction config: {err}"
            ));
        }
        let worker = engine::worker::EngineWorker::start(workspace, model);
        app.borrow_mut().active_rt_mut().engine = Some(worker);
    }

    {
        let mut state = app.borrow_mut();
        core::palette::apply(&ui, &state.settings);
        sync_workspace_views(&ui, &state);
        sync_config_to_ui(&ui, &state);
        sync_static_lists(&ui, &state);
        spawn_changes_refresh(state.bg_tx.clone(), state.settings.workspace());
        spawn_env_info_refresh(state.bg_tx.clone(), state.settings.workspace());
        spawn_kilo_models_refresh(state.bg_tx.clone());
        state.update.checking = true;
        spawn_update_check(state.bg_tx.clone(), false);
        ui.set_update_status("checking".into());
            ui.set_shell_cwd(state.shell_cwd.display().to_string().into());
            ui.set_shell_running(false);
            ui.set_status("Starting Engine…".into());
            ui.set_engine_info("Wiggle ACP".into());
        }
        refresh(&ui, &app.borrow());
        sync_usage_telemetry_to_ui(&ui, app.borrow().active_session_id());
        sync_boot_state(&ui, &mut app.borrow_mut());
        if let Some(warning) = startup_warning {
            show_notice(&ui, &warning, true);
        }

        // --- Window handlers (see `wiring`) ---
        wiring::wire_navigation(&ui, &app);
        wiring::wire_sessions(&ui, &app);
        wiring::wire_composer(&ui, &app);
        wiring::wire_mentions(&ui, &app);
        wiring::wire_model(&ui, &app);
        wiring::wire_files(&ui, &app);
        wiring::wire_settings(&ui, &app);
        wiring::wire_permissions(&ui, &app);

        ui.on_start_drag(platform::chrome::begin_drag);
        ui.on_minimize(platform::chrome::minimize);
        ui.on_toggle_maximize(platform::chrome::toggle_maximize);
    let quit_flag = Rc::new(Cell::new(false));
    {
        let app = app.clone();
        let quit_flag = quit_flag.clone();
        ui.on_close_app(move || {
            {
                let mut state = app.borrow_mut();
                state.save_active_local_blocks();
                state.persist_sessions();
                state.settings.daily_date = today_date_str();
                state.settings.daily_secs = state.daily_active_secs;
                state.persist_settings();
                state.shutdown_all_engines();
            }
            quit_flag.set(true);
            platform::chrome::close();
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        ui.on_check_for_updates(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            if state.update.checking || state.update.downloading {
                return;
            }
            state.update.checking = true;
            ui.set_update_status("checking".into());
            ui.set_update_error("".into());
            ui.set_settings_feedback("Checking GitHub latest.json for updates…".into());
            spawn_update_check(state.bg_tx.clone(), true);
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        ui.on_start_update_download(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            begin_update_download(&mut state, &ui, true);
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        ui.on_cancel_update_download(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            if let Some(flag) = state.update.cancel_flag.take() {
                flag.store(true, Ordering::Release);
            }
            state.update.downloading = false;
            state.update.auto_install_at = None;
            state.update.last_countdown = 0;
            ui.set_update_countdown(0);
            ui.set_update_auto_install(false);
            if state.update.available.is_some() {
                ui.set_update_status("available".into());
            } else {
                ui.set_update_status("idle".into());
            }
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        let qf = quit_flag.clone();
        ui.on_install_update_now(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            trigger_update_install(&mut state, &ui, &qf);
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        ui.on_dismiss_update_modal(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            state.update.dismissed = true;
            state.update.auto_install_at = None;
            state.update.last_countdown = 0;
            ui.set_update_countdown(0);
            ui.set_update_auto_install(false);
            ui.set_update_modal_open(false);
        });
    }
    {
        let app_c = app.clone();
        let weak = ui.as_weak();
        ui.on_open_update_modal(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = app_c.borrow_mut();
            if state.update.available.is_some() || state.update.downloaded_path.is_some() {
                state.update.dismissed = false;
                ui.set_update_modal_open(true);
            }
        });
    }

    let frame = {
        let state = app.borrow();
        let palette = core::palette::resolve(&state.settings);
        platform::chrome::FrameColors::from_palette(&palette)
    };

    #[derive(Debug)]
    enum UserEvent {
        Tick,
        UsageTick,
        Ipc(String),
        BrowserNav(String),
        BrowserOpenUrl(String),
        BridgeRequest(PathBuf),
    }

    let event_loop = tao::event_loop::EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = tao::window::WindowBuilder::new()
        .with_title("wigglecode")
        .with_decorations(false)
        .with_inner_size(tao::dpi::LogicalSize::new(1360.0, 860.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(920.0, 620.0))
        .with_visible(false)
        .build(&event_loop)?;

    #[cfg(not(target_os = "windows"))]
    platform::chrome::attach_window(&window);

    #[cfg(target_os = "windows")]
    let hwnd_raw: isize = {
        use tao::platform::windows::WindowExtWindows;
        window.hwnd()
    };
    #[cfg(not(target_os = "windows"))]
    let hwnd_raw: isize = 0;

    let ipc_proxy = event_loop.create_proxy();
    let shell_url = if cfg!(target_os = "windows") {
        "http://wiggle.localhost/index.html"
    } else {
        "wiggle://localhost/index.html"
    };
    let webview = wry::WebViewBuilder::new()
        .with_background_color((3, 3, 4, 255))
        .with_custom_protocol("wiggle".into(), move |_webview_id, req| {
            assets::handle_protocol_request(req)
        })
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.into_body()));
        })
        .with_url(shell_url)
        .build(&window)?;

    let browser_profile_dir = if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local)
            .join("TervixaWiggle")
            .join("browser-profile")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("TervixaWiggle")
            .join("browser-profile")
    } else {
        std::env::temp_dir()
            .join("TervixaWiggle")
            .join("browser-profile")
    };
    let _ = std::fs::create_dir_all(&browser_profile_dir);
    let mut browser_web_ctx = wry::WebContext::new(Some(browser_profile_dir));
    let nav_proxy = event_loop.create_proxy();
    let pop_proxy = event_loop.create_proxy();
    let browser_webview = std::rc::Rc::new(
        wry::WebViewBuilder::new_with_web_context(&mut browser_web_ctx)
            .with_background_color((255, 255, 255, 255))
            .with_visible(false)
            .with_bounds(wry::Rect {
                position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(0.0, 0.0)),
                size: wry::dpi::Size::Logical(wry::dpi::LogicalSize::new(400.0, 400.0)),
            })
            .with_navigation_handler(move |url| {
                if url.starts_with("http://")
                    || url.starts_with("https://")
                    || url.starts_with("about:")
                {
                    let _ = nav_proxy.send_event(UserEvent::BrowserNav(url));
                    true
                } else {
                    false
                }
            })
            .with_new_window_req_handler(move |url, _features| {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let _ = pop_proxy.send_event(UserEvent::BrowserOpenUrl(url));
                }
                wry::NewWindowResponse::Deny
            })
            .with_url("about:blank")
            .build_as_child(&window)?,
    );

    {
        let bw = browser_webview.clone();
        ui.on_browser_navigate(move |url| {
            let u = url.trim();
            if u.is_empty() {
                let _ = bw.load_url("about:blank");
            } else {
                let _ = bw.load_url(u);
            }
        });
    }
    {
        let bw = browser_webview.clone();
        ui.on_browser_back(move || {
            let _ = bw.evaluate_script("window.history.back()");
        });
    }
    {
        let bw = browser_webview.clone();
        ui.on_browser_forward(move || {
            let _ = bw.evaluate_script("window.history.forward()");
        });
    }
    {
        let bw = browser_webview.clone();
        ui.on_browser_reload(move || {
            let _ = bw.evaluate_script("window.location.reload()");
        });
    }
    {
        let bw = browser_webview.clone();
        ui.on_browser_open_devtools(move || {
            bw.open_devtools();
        });
    }
    {
        let bw = browser_webview.clone();
        ui.on_browser_sync_rect(move |raw| {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw.as_str()) {
                let visible = v.get("visible").and_then(|x| x.as_bool()).unwrap_or(false);
                let x = v.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let y = v.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let w = v.get("w").and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0);
                let h = v.get("h").and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0);
                if visible && w >= 24.0 && h >= 24.0 {
                    let _ = bw.set_bounds(wry::Rect {
                        position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(x, y)),
                        size: wry::dpi::Size::Logical(wry::dpi::LogicalSize::new(w, h)),
                    });
                    let _ = bw.set_visible(true);
                } else {
                    let _ = bw.set_visible(false);
                }
            }
        });
    }

    platform::chrome::install(hwnd_raw, ui.as_weak(), frame);
    #[cfg(not(target_os = "windows"))]
    window.set_visible(true);

    // Main UI poll tick closure (drains OpenCode ACP events + background shell/picker/env events + live timer)
    let mut tick_ui: Box<dyn FnMut()> = {
        let app = app.clone();
        let weak = ui.as_weak();
        let tick_quit_flag = quit_flag.clone();
        Box::new(move || {
            let Some(ui) = weak.upgrade() else { return };

            // 1. Update live working elapsed clock & active daily hours counter
            let (elapsed_str, daily_label) = {
                let mut state = app.borrow_mut();
                    let mut daily_updated = None;
                    if !state.session_paused && state.last_tick_at.elapsed().as_secs() >= 1 {
                        let secs = state.last_tick_at.elapsed().as_secs();
                        state.daily_active_secs += secs;
                        state.last_tick_at = Instant::now();
                        daily_updated = Some(format_daily_hours(state.daily_active_secs));
                        if state
                            .daily_active_secs
                            .saturating_sub(state.last_daily_save_secs)
                            >= 30
                        {
                            state.settings.daily_date = today_date_str();
                            state.settings.daily_secs = state.daily_active_secs;
                            state.last_daily_save_secs = state.daily_active_secs;
                            state.persist_settings();
                        }
                    } else if state.session_paused {
                        state.last_tick_at = Instant::now();
                    }
                    let mut active_el = None;
                    let active_key = state.active_key.clone();
                    for (rt_key, rt) in &state.runtimes {
                        if let (Some(started), Some(_wid)) =
                            (rt.turn_started_at, rt.active_working_id.as_ref())
                        {
                            let s = format_duration(started.elapsed().as_secs());
                            if rt_key == &active_key {
                                active_el = Some(if rt.compacting_turn {
                                    format!("Compacting · {s}")
                                } else {
                                    format!("Working · {s}")
                                });
                            }
                        }
                    }
                    (active_el, daily_updated)
                };
                if let Some(el) = elapsed_str {
                    ui.set_elapsed_label(el.into());
                }
                if let Some(dl) = daily_label {
                    ui.set_daily_hours_label(dl.into());
                }

                // 2. Drain background UI tasks
                let bg_events: Vec<BgTaskEvent> = {
                    let state = app.borrow();
                    let mut list = Vec::new();
                    while let Ok(ev) = state.bg_rx.try_recv() {
                        list.push(ev);
                    }
                    list
                };
                let mut changed_ui = false;
                for ev in bg_events {
                    changed_ui = true;
                    match ev {
                        BgTaskEvent::PickedFolder(folder) => {
                            let mut state = app.borrow_mut();
                            open_new_session_in(&mut state, &ui, folder, "Switched workspace");
                        }
                        BgTaskEvent::PickedNewProjectFolder(folder) => {
                            ui.set_new_project_folder(folder.display().to_string().into());
                        }
                        BgTaskEvent::PickedFile(file) => {
                            let mut state = app.borrow_mut();
                            let rt = state.active_rt_mut();
                            if !rt.attachments.contains(&file) {
                                rt.attachments.push(file);
                            }
                        }
                        BgTaskEvent::ShellChunk { id, line } => {
                            let mut state = app.borrow_mut();
                            if let Some(entry) =
                                state.active_rt_mut().terminal_entries.iter_mut().find(|t| t.id == id)
                            {
                                if !entry.output.is_empty() {
                                    entry.output.push('\n');
                                }
                                entry.output.push_str(&line);
                            }
                        }
                        BgTaskEvent::ShellDone { id, ok, output, next_cwd } => {
                            let mut state = app.borrow_mut();
                            if let Some(next) = next_cwd {
                                if next.is_dir() {
                                    state.shell_cwd = next.clone();
                                    ui.set_shell_cwd(next.display().to_string().into());
                                }
                            }
                            if let Some(entry) =
                                state.active_rt_mut().terminal_entries.iter_mut().find(|t| t.id == id)
                            {
                                entry.running = false;
                                entry.failed = !ok;
                                entry.status = if ok { "done".into() } else { "failed".into() };
                                entry.output = output;
                            }
                            let still_running = state.active_rt().terminal_entries.iter().any(|t| t.running);
                            ui.set_shell_running(still_running);
                            spawn_changes_refresh(state.bg_tx.clone(), state.settings.workspace());
                        }
                        BgTaskEvent::ChangesLoaded { root, items } => {
                            let mut state = app.borrow_mut();
                            state.boot_changes_ready = true;
                            if root == state.settings.workspace() {
                                apply_changes_to_ui(&ui, &mut state, items);
                            }
                        }
                        BgTaskEvent::GitInfo {
                            root,
                            branch,
                            branches,
                            worktrees,
                            is_worktree,
                            git_author,
                            repo_instructions,
                        } => {
                            let mut state = app.borrow_mut();
                            state.boot_git_ready = true;
                            if root == state.settings.workspace() {
                                state.branch = branch;
                                state.git_branch_list = branches;
                                state.git_worktrees = worktrees;
                                state.is_worktree = is_worktree;
                                state.git_author = git_author;
                                if let Some((fname, content)) = repo_instructions {
                                    state.repo_instructions_file = fname;
                                    state.repo_instructions_text = content;
                                } else {
                                    state.repo_instructions_file = "WIGGLE.md".to_string();
                                    state.repo_instructions_text.clear();
                                }
                                apply_branch_to_ui(&ui, &state);
                            }
                        }
                        BgTaskEvent::FileMatches { root, query, files } => {
                            let state = app.borrow();
                            if root == state.settings.workspace()
                                && state.file_filter.trim() == query
                            {
                                ui.set_files(ModelRc::new(VecModel::from(tree_rows_from_files(
                                    &files,
                                ))));
                            }
                        }
                        BgTaskEvent::MentionMatches {
                            generation,
                            root,
                            files,
                        } => {
                            let state = app.borrow();
                            if generation == MENTION_SEARCH_GEN.load(Ordering::SeqCst)
                                && root == state.settings.workspace()
                            {
                                let rows: Vec<crate::OptionItem> = files
                                    .into_iter()
                                    .map(|f| crate::OptionItem {
                                        value: f.clone().into(),
                                        label: f.into(),
                                        description: "".into(),
                                        selected: false,
                                    })
                                    .collect();
                                ui.set_mention_files(ModelRc::new(VecModel::from(rows)));
                                ui.set_mention_menu_open(true);
                            }
                        }
                        BgTaskEvent::SaveFileDone { label, result } => match result {
                            Ok(Some(path)) => {
                                ui.set_status(format!("Saved {label} to {}", path.display()).into());
                            }
                            Ok(None) => {}
                            Err(err) => {
                                show_notice(&ui, &format!("Failed to save {label}: {err}"), true);
                            }
                        },
                        BgTaskEvent::DictationDone(res) => {
                            let mut state = app.borrow_mut();
                            state.is_dictating = false;
                            ui.set_is_dictating(false);
                            match res {
                                Ok(spoken) => {
                                    let existing = ui.get_composer().to_string();
                                    let combined = if existing.trim().is_empty() {
                                        spoken
                                    } else {
                                        format!("{} {spoken}", existing.trim_end())
                                    };
                                    ui.set_composer(combined.into());
                                    ui.set_status("Dictated into composer".into());
                                }
                                Err(msg) => {
                                    show_notice(&ui, &msg, true);
                                    ui.set_status("Dictation stopped".into());
                                }
                            }
                        }
                        BgTaskEvent::EnvInfoLoaded {
                            providers,
                            mcp,
                            skills,
                            engine_version,
                            npx_available,
                        } => {
                            let mut state = app.borrow_mut();
                            state.boot_env_ready = true;
                            state.providers = providers;
                            state.mcp_servers = mcp;
                            state.skills = skills;
                            state.engine_bin_path = if engine_version != "unavailable" {
                                format!("Bundled AI Engine · {engine_version}")
                            } else {
                                "Bundled AI Engine · not found (check installation)".to_string()
                            };
                            ui.set_npx_available(npx_available);
                            sync_env_lists_to_ui(&ui, &state);
                        }
                        BgTaskEvent::KiloModelsLoaded(models) => {
                            let mut state = app.borrow_mut();
                            if !models.is_empty() {
                                state.kilo_free_models = models.clone();
                                for rt in state.runtimes.values() {
                                    if let Some(fc) = rt.fast_chat.as_ref() {
                                        fc.set_known_models(models.clone());
                                    }
                                }
                                if state.code_chat_mode == 1 {
                                    sync_config_to_ui(&ui, &state);
                                }
                            }
                        }
                        BgTaskEvent::UpdateCheckDone { manual, result } => {
                            let mut state = app.borrow_mut();
                            state.update.checking = false;
                            match result {
                                Ok(wiggle_core::updater::UpdateCheckResult::UpdateAvailable(upd)) => {
                                    let ver = upd.latest_version.clone();
                                    let already_same = state
                                        .update
                                        .available
                                        .as_ref()
                                        .is_some_and(|cur| cur.latest_version == ver);
                                    let already_ready = already_same && state.update.downloaded_path.is_some();
                                    state.update.available = Some(upd.clone());
                                    ui.set_update_version(ver.clone().into());
                                    ui.set_update_notes(upd.notes.clone().into());
                                    ui.set_update_release_url(upd.release_url.clone().into());
                                    ui.set_update_asset_name(upd.asset_name.clone().into());
                                    ui.set_update_error("".into());
                                    if manual {
                                        ui.set_settings_feedback(
                                            format!("Update v{ver} found — downloading automatically…").into(),
                                        );
                                    }
                                    state.push_notification(
                                        &format!("Update v{ver} available"),
                                        "Downloading automatically from GitHub releases.",
                                        "info",
                                    );
                                    if already_ready {
                                        state.update.dismissed = false;
                                        ui.set_update_status("ready".into());
                                        ui.set_update_progress(100);
                                        ui.set_update_modal_open(true);
                                    } else {
                                        begin_update_download(&mut state, &ui, true);
                                    }
                                }
                                Ok(wiggle_core::updater::UpdateCheckResult::UpToDate {
                                    current_version,
                                    latest_version,
                                }) => {
                                    ui.set_update_status("up_to_date".into());
                                    ui.set_update_version(latest_version.into());
                                    ui.set_update_error("".into());
                                    if manual {
                                        ui.set_settings_feedback(
                                            format!("You're up to date (v{current_version}).").into(),
                                        );
                                    }
                                }
                                Ok(wiggle_core::updater::UpdateCheckResult::ManifestUnavailable) => {
                                    ui.set_update_status("unavailable".into());
                                    ui.set_update_error("".into());
                                    if manual {
                                        ui.set_settings_feedback(
                                            format!(
                                                "No latest.json manifest published yet (current: v{}).",
                                                env!("CARGO_PKG_VERSION")
                                            )
                                            .into(),
                                        );
                                    }
                                }
                                Err(err) => {
                                    ui.set_update_status("error".into());
                                    ui.set_update_error(err.clone().into());
                                    if manual {
                                        ui.set_settings_feedback(
                                            format!("Update check failed: {err}").into(),
                                        );
                                    }
                                }
                            }
                        }
                        BgTaskEvent::UpdateProgress(prog) => {
                            let mut state = app.borrow_mut();
                            match prog {
                                wiggle_core::updater::UpdateProgress::Started { total_bytes } => {
                                    let lbl = if total_bytes > 0 {
                                        format!("0 B / {}", wiggle_core::updater::format_bytes(total_bytes))
                                    } else {
                                        "Downloading…".to_string()
                                    };
                                    ui.set_update_status("downloading".into());
                                    ui.set_update_progress(0);
                                    ui.set_update_size_label(lbl.into());
                                    ui.set_update_error("".into());
                                }
                                wiggle_core::updater::UpdateProgress::Chunk {
                                    downloaded,
                                    total_bytes,
                                    percent,
                                } => {
                                    let lbl = if total_bytes > 0 {
                                        format!(
                                            "{} / {}",
                                            wiggle_core::updater::format_bytes(downloaded),
                                            wiggle_core::updater::format_bytes(total_bytes)
                                        )
                                    } else {
                                        wiggle_core::updater::format_bytes(downloaded)
                                    };
                                    ui.set_update_status("downloading".into());
                                    ui.set_update_progress(percent.clamp(0, 100));
                                    ui.set_update_size_label(lbl.into());
                                }
                                wiggle_core::updater::UpdateProgress::Verifying => {
                                    ui.set_update_status("verifying".into());
                                    ui.set_update_progress(100);
                                    ui.set_update_size_label("Verifying checksum…".into());
                                }
                                wiggle_core::updater::UpdateProgress::Ready {
                                    file_path,
                                    sha256: _,
                                    total_bytes,
                                } => {
                                    state.update.downloading = false;
                                    state.update.cancel_flag = None;
                                    state.update.downloaded_path = Some(file_path);
                                    let total_fmt = wiggle_core::updater::format_bytes(total_bytes);
                                    ui.set_update_progress(100);
                                    ui.set_update_size_label(
                                        format!("{total_fmt} / {total_fmt}").into(),
                                    );
                                    ui.set_update_status("ready".into());
                                    ui.set_update_error("".into());
                                    if ui.get_update_auto_install() && !state.update.dismissed {
                                        state.update.auto_install_at =
                                            Some(Instant::now() + Duration::from_secs(3));
                                        state.update.last_countdown = 3;
                                        ui.set_update_countdown(3);
                                        ui.set_update_modal_open(true);
                                    } else {
                                        state.update.auto_install_at = None;
                                        state.update.last_countdown = 0;
                                        ui.set_update_countdown(0);
                                    }
                                }
                                wiggle_core::updater::UpdateProgress::Cancelled => {
                                    state.update.downloading = false;
                                    state.update.cancel_flag = None;
                                    state.update.auto_install_at = None;
                                    state.update.last_countdown = 0;
                                    ui.set_update_countdown(0);
                                    ui.set_update_auto_install(false);
                                    ui.set_update_status("available".into());
                                }
                                wiggle_core::updater::UpdateProgress::Error(err) => {
                                    state.update.downloading = false;
                                    state.update.cancel_flag = None;
                                    state.update.auto_install_at = None;
                                    state.update.last_countdown = 0;
                                    ui.set_update_countdown(0);
                                    ui.set_update_auto_install(false);
                                    ui.set_update_status("error".into());
                                    ui.set_update_error(err.into());
                                    if !state.update.dismissed {
                                        ui.set_update_modal_open(true);
                                    }
                                }
                            }
                        }
                    }
                }

                // 2a. Auto-install countdown once update download is verified
                {
                    let action = {
                        let state = app.borrow();
                        state.update.auto_install_at.map(|deadline| {
                            let now = Instant::now();
                            if now >= deadline {
                                (true, 0)
                            } else {
                                let rem = deadline.saturating_duration_since(now).as_secs_f32().ceil() as i32;
                                (false, rem.max(1))
                            }
                        })
                    };
                    if let Some((install_now, rem)) = action {
                        if install_now {
                            let mut state = app.borrow_mut();
                            trigger_update_install(&mut state, &ui, &tick_quit_flag);
                            changed_ui = true;
                        } else {
                            let mut state = app.borrow_mut();
                            if state.update.last_countdown != rem {
                                state.update.last_countdown = rem;
                                ui.set_update_countdown(rem);
                                changed_ui = true;
                            }
                        }
                    }
                }

                // 2b. Drain persistent interactive ConPTY stream
                {
                    let mut state = app.borrow_mut();
                    let mut pty_evs = Vec::new();
                    if let Some(rx) = state.pty_rx.as_ref() {
                        while let Ok(ev) = rx.try_recv() {
                            pty_evs.push(ev);
                        }
                    }
                    if !pty_evs.is_empty() {
                        changed_ui = true;
                        for ev in pty_evs {
                            match ev {
                                core::pty::PtyEvent::Output(chunk) => {
                                    append_pty_output(&mut state, &chunk);
                                }
                                core::pty::PtyEvent::Exited(code) => {
                                    state.pty_running = false;
                                    state.pty_session = None;
                                    state.pty_rx = None;
                                    if let Some(c) = code {
                                        append_pty_output(&mut state, &format!("\n[shell exited ({c})]\n"));
                                    } else {
                                        append_pty_output(&mut state, "\n[shell exited]\n");
                                    }
                                }
                            }
                        }
                    }
                }

                // 3. Drain OpenCode ACP + Kilo Fast Chat engine events from all live parallel workers
                let drained: Vec<(String, bool, Vec<EngineEvent>)> = {
                    let state = app.borrow();
                    let mut list = Vec::new();
                    for (key, rt) in &state.runtimes {
                        if let Some(e) = rt.engine.as_ref() {
                            let evs = e.drain();
                            if !evs.is_empty() {
                                list.push((key.clone(), false, evs));
                            }
                        }
                        if let Some(fc) = rt.fast_chat.as_ref() {
                            let evs = fc.drain();
                            if !evs.is_empty() {
                                list.push((key.clone(), true, evs));
                            }
                        }
                    }
                    list
                };
                if drained.is_empty() {
                    let mut pers_changed = false;
                    {
                        let mut state = app.borrow_mut();
                        if !state.boot_completed {
                            sync_boot_state(&ui, &mut state);
                            pers_changed = true;
                        }
                        if poll_persistent_runs(&mut state, &ui) {
                            pers_changed = true;
                        }
                        if let Some(rx) = state.model_efforts_rx.as_ref() {
                            if let Ok(map) = rx.try_recv() {
                                for (k, v) in map {
                                    state.model_efforts.insert(k, v);
                                }
                                state.model_efforts_rx = None;
                                sync_model_efforts_json(&ui, &state);
                                changed_ui = true;
                            }
                        }
                    }
                    if changed_ui || pers_changed {
                        refresh(&ui, &app.borrow());
                    }
                    return;
                }

                let mut status: Option<String> = None;
                let mut notice: Option<(String, bool)> = None;
                let mut refresh_config = false;
                let mut refresh_git = false;
                let mut refresh_todos = false;

                {
                    let mut state = app.borrow_mut();
                    for (worker_key, from_fast_chat, events) in drained {
                        let mut current_key = worker_key;
                        for event in events {
                            let is_active = current_key == state.active_key;
                            match event {
                                EngineEvent::Ready {
                                    agent,
                                    version,
                                    supports_steering,
                                } => {
                                    state.boot_engine_connected = true;
                                    let display_agent = if agent.to_ascii_lowercase().contains("opencode") {
                                        "Wiggle Engine"
                                    } else {
                                        agent.as_str()
                                    };
                                    let info = format!("{display_agent} {version} · ACP");
                                    let uses_fc = state.session_uses_fast_chat(&current_key);
                                    let mut rt_busy = false;
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.acp_supports_steering = supports_steering;
                                        rt_busy = rt.turns.active || !rt.permissions.is_empty();
                                        if !uses_fc {
                                            rt.supports_steering = supports_steering;
                                            rt.engine_info_label = info.clone();
                                        } else {
                                            rt.supports_steering = false;
                                            rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
                                        }
                                    }
                                    if is_active && !uses_fc {
                                        ui.set_engine_info(info.into());
                                        if !rt_busy {
                                            status = Some(format!("{display_agent} {version} · ready"));
                                        }
                                    }
                                }
                                EngineEvent::SessionReady {
                                    session_id,
                                    config,
                                    replayed,
                                } => {
                                    state.boot_engine_ready = true;
                                    let effort_pref = state.settings.effort.trim().to_string();
                                    let is_chat_mode = state.session_uses_chat_mode(&current_key);
                                    let uses_fc = state.session_uses_fast_chat(&current_key);
                                    let chat_model = state.effective_chat_model().to_string();
                                    let chat_effort = state.effective_chat_effort().to_string();
                                    let rt_cwd = state
                                        .runtime(&current_key)
                                        .map(|rt| rt.cwd.display().to_string())
                                        .unwrap_or_else(|| state.settings.workspace().display().to_string());
                                    let mut probed_seed: Option<(String, Vec<ConfigOptionItem>, Vec<String>)> = None;
                                    let mut cached_models_update: Option<Vec<ConfigOptionItem>> = None;
                                    let mut rt_busy = false;
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.replaying = false;
                                        rt.replay_clear_pending = false;
                                        rt_busy = rt.turns.active || !rt.permissions.is_empty();
                                        if !config.models.is_empty()
                                            || !config.efforts.is_empty()
                                            || !config.modes.is_empty()
                                        {
                                            let cur_m = config.current_model.clone();
                                            let cur_effs = config.efforts.clone();
                                            let all_ids: Vec<String> = config.models.iter().map(|m| m.value.clone()).collect();
                                            if !config.models.is_empty() {
                                                cached_models_update = Some(config.models.clone());
                                            }
                                            if uses_fc {
                                                if !config.models.is_empty() {
                                                    rt.config.models = config.models;
                                                }
                                                if !config.modes.is_empty() {
                                                    rt.config.modes = config.modes;
                                                }
                                                rt.ui_mode = "chat".to_string();
                                                rt.supports_steering = false;
                                                rt.engine_info_label = "Fast Chat · Kilo Free".to_string();
                                            } else {
                                                rt.config = config;
                                            }
                                            probed_seed = Some((cur_m, cur_effs, all_ids));
                                            if is_active {
                                                refresh_config = true;
                                            }
                                        }
                                        if !uses_fc && is_chat_mode {
                                            rt.ui_mode = "chat".to_string();
                                            if rt.config.current_mode != "chat" {
                                                if let Some(engine) = rt.engine.as_ref() {
                                                    engine.set_config("mode", "chat");
                                                }
                                            }
                                            if !engine::fast_chat::is_kilo_free_model(&chat_model)
                                                && rt.config.current_model != chat_model
                                            {
                                                rt.config.current_model = chat_model.clone();
                                                if let Some(engine) = rt.engine.as_ref() {
                                                    engine.set_config("model", chat_model);
                                                }
                                            }
                                            if !chat_effort.is_empty() {
                                                let matched_eff = rt
                                                    .config
                                                    .efforts
                                                    .iter()
                                                    .find(|e| {
                                                        e.value.eq_ignore_ascii_case(&chat_effort)
                                                            || e.name.eq_ignore_ascii_case(&chat_effort)
                                                    })
                                                    .map(|e| e.value.clone())
                                                    .unwrap_or_else(|| chat_effort.clone());
                                                if rt.config.current_effort != matched_eff {
                                                    rt.config.current_effort = matched_eff.clone();
                                                    if let Some(engine) = rt.engine.as_ref() {
                                                        engine.set_config("effort", matched_eff);
                                                    }
                                                }
                                            }
                                            if is_active {
                                                refresh_config = true;
                                            }
                                        } else if !uses_fc && !effort_pref.is_empty() {
                                            if let Some(found) = rt.config.efforts.iter().find(|e| {
                                                e.value.eq_ignore_ascii_case(&effort_pref)
                                                    || e.name.eq_ignore_ascii_case(&effort_pref)
                                            }) {
                                                let target_val = found.value.clone();
                                                if rt.config.current_effort != target_val {
                                                    rt.config.current_effort = target_val.clone();
                                                    if let Some(engine) = rt.engine.as_ref() {
                                                        engine.set_config("effort", target_val);
                                                    }
                                                    if is_active {
                                                        refresh_config = true;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if let Some(models) = cached_models_update {
                                        state.cached_acp_models = models;
                                    }
                                    if let Some((cur_m, cur_effs, all_ids)) = probed_seed {
                                        if !cur_m.is_empty() {
                                            state.model_efforts.insert(cur_m, cur_effs);
                                        }
                                        if !state.model_efforts_probed && !all_ids.is_empty() {
                                            state.model_efforts_probed = true;
                                            let (tx, rx) = std::sync::mpsc::channel();
                                            state.model_efforts_rx = Some(rx);
                                            let probe_cwd = std::path::PathBuf::from(&rt_cwd);
                                            std::thread::spawn(move || {
                                                let probed = crate::engine::acp::probe_all_model_efforts(&probe_cwd, &all_ids);
                                                let _ = tx.send(probed);
                                            });
                                        }
                                    }
                                    if !uses_fc {
                                        if !replayed {
                                            state.migrate_session_key(&current_key, &session_id, &rt_cwd);
                                            current_key = session_id.clone();
                                            state.ensure_tab_open(&current_key);
                                            if state.active_key == current_key {
                                                state.record_history(&current_key);
                                            }
                                            state.persist_sessions();
                                        } else {
                                            if let Some(rt) = state.runtime_mut(&current_key) {
                                                rt.is_remote_bound = true;
                                                for b in &rt.blocks {
                                                    if b.kind == 1 && !b.running && b.turn_id > 0 {
                                                        rt.collapsed_turns.insert(b.turn_id);
                                                    }
                                                }
                                            }
                                            state.save_local_blocks_for(&current_key);
                                            state.persist_sessions();
                                            state.ensure_tab_open(&current_key);
                                            if is_active {
                                                refresh_todos = true;
                                            }
                                        }
                                        if current_key == state.active_key && !rt_busy {
                                            state.unread_sessions.remove(&current_key);
                                            status = Some("Ready".to_string());
                                        }
                                    }
                                }
                                EngineEvent::ConfigUpdated(config) => {
                                    let mut effort_cache_entry: Option<(String, Vec<ConfigOptionItem>)> = None;
                                    let mut cached_models_update: Option<Vec<ConfigOptionItem>> = None;
                                    let uses_fc = state.session_uses_fast_chat(&current_key);
                                    let is_chat_mode = state.session_uses_chat_mode(&current_key);
                                    let chat_model = state.effective_chat_model().to_string();
                                    let chat_effort = state.effective_chat_effort().to_string();
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        if !config.models.is_empty() {
                                            cached_models_update = Some(config.models.clone());
                                            rt.config.models = config.models;
                                        }
                                        if !config.modes.is_empty() {
                                            rt.config.modes = config.modes;
                                        }
                                        if uses_fc {
                                            if !config.current_model.is_empty() && !config.efforts.is_empty() {
                                                effort_cache_entry = Some((
                                                    config.current_model,
                                                    config.efforts,
                                                ));
                                            }
                                        } else {
                                            if !config.current_model.is_empty() {
                                                rt.config.current_model = config.current_model;
                                            }
                                            rt.config.efforts = config.efforts;
                                            rt.config.current_effort = config.current_effort;
                                            if is_chat_mode && !engine::fast_chat::is_kilo_free_model(&chat_model) {
                                                if rt.config.current_model != chat_model {
                                                    rt.config.current_model = chat_model;
                                                }
                                                if !chat_effort.is_empty()
                                                    && rt.config.efforts.iter().any(|e| e.value == chat_effort)
                                                {
                                                    rt.config.current_effort = chat_effort;
                                                }
                                            }
                                            if !rt.config.current_model.is_empty() {
                                                effort_cache_entry = Some((
                                                    rt.config.current_model.clone(),
                                                    rt.config.efforts.clone(),
                                                ));
                                            }
                                            if !config.current_mode.is_empty() {
                                                rt.config.current_mode = config.current_mode;
                                            }
                                        }
                                    }
                                    if let Some(models) = cached_models_update {
                                        state.cached_acp_models = models;
                                    }
                                    if let Some((model_id, effs)) = effort_cache_entry {
                                        state.model_efforts.insert(model_id, effs);
                                    }
                                    if is_active {
                                        refresh_config = true;
                                    }
                                }
                                EngineEvent::CommandsUpdated(cmds) => {
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.slash_commands = cmds;
                                    }
                                    if is_active {
                                        ui.set_slash_commands(ModelRc::new(VecModel::from(
                                            build_slash_commands(&state, ""),
                                        )));
                                    }
                                }
                                EngineEvent::SessionsListed(remote_sessions) => {
                                    // Never resurrect deleted or fallback folders (e.g. Downloads / home dir)
                                    // as ghost projects when no explicit project matches.
                                    if !state.settings.has_explicit_project() {
                                        continue;
                                    }
                                    let explicit_projects: Vec<String> = state
                                        .settings
                                        .recent_workspaces
                                        .iter()
                                        .chain(std::iter::once(&state.settings.last_workspace))
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty() && !core::settings::is_unassigned_workspace(Path::new(s)))
                                        .collect();
                                    let protected = state.protected_session_ids();
                                    for rs in remote_sessions.into_iter().take(24) {
                                        let rs_cwd = rs.cwd.trim();
                                        let matches_explicit = !rs_cwd.is_empty()
                                            && explicit_projects
                                                .iter()
                                                .any(|p| p.eq_ignore_ascii_case(rs_cwd));
                                        if !matches_explicit {
                                            continue;
                                        }
                                        let tracked_nonempty = state
                                            .store
                                            .sessions
                                            .iter()
                                            .any(|s| s.id == rs.session_id && !s.messages.is_empty());
                                        if core::sessions::is_auto_placeholder_title(&rs.title)
                                            && !protected.contains(&rs.session_id)
                                            && !tracked_nonempty
                                        {
                                            continue;
                                        }
                                        let stamp =
                                            core::sessions::iso_to_epoch_millis(&rs.updated_at)
                                                .unwrap_or(0);
                                        state.store.upsert_opencode_protected(
                                            &rs.session_id,
                                            &rs.title,
                                            &rs.cwd,
                                            stamp,
                                            &protected,
                                        );
                                    }
                                    state.store.prune_auto_placeholders(&protected);
                                    state.reconcile_active_index();
                                    state.persist_sessions();
                                }
                                EngineEvent::PlanUpdated(items) => {
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.todos = items;
                                    }
                                    if is_active {
                                        refresh_todos = false;
                                    }
                                }
                                EngineEvent::SessionInfoUpdate { title, retry } => {
                                    if let Some(t) = title {
                                        if let Some(pos) = state
                                            .store
                                            .sessions
                                            .iter()
                                            .position(|s| s.id == current_key)
                                        {
                                            state.store.rename(pos, &t);
                                            state.persist_sessions();
                                        }
                                    }
                                    if is_active {
                                        if let Some(r) = retry {
                                            status = Some(r);
                                        }
                                    }
                                }
                                EngineEvent::SessionLoadFailed(err) => {
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.replaying = false;
                                        rt.replay_clear_pending = false;
                                        rt.last_error = err.clone();
                                    }
                                    if is_active {
                                        notice = Some((format!("Could not reload remote session: {err}"), true));
                                        status = Some("Local view ready".to_string());
                                    }
                                }
                                EngineEvent::ModeUpdated(mode) => {
                                    if !mode.is_empty() {
                                        let is_chat_mode = state.session_uses_chat_mode(&current_key);
                                        let uses_fc = state.session_uses_fast_chat(&current_key);
                                        if !uses_fc {
                                            if let Some(rt) = state.runtime_mut(&current_key) {
                                                rt.config.current_mode = mode.clone();
                                                if rt.ui_mode != "persistent"
                                                    && ((!is_chat_mode && !mode.eq_ignore_ascii_case("chat"))
                                                        || (is_chat_mode && mode.eq_ignore_ascii_case("chat")))
                                                {
                                                    rt.ui_mode = rt.config.current_mode.clone();
                                                }
                                            }
                                            if is_active {
                                                refresh_config = true;
                                            }
                                        }
                                    }
                                }
                                EngineEvent::StderrLine(line) => {
                                    if is_active {
                                        state.push_stderr(&line);
                                    } else {
                                        let tag = state.session_label(&current_key);
                                        state.push_stderr(&format!("[{tag}] {line}"));
                                    }
                                }
                                EngineEvent::Update(mut upd) => {
                                    let mut open_artifact_tab = false;
                                    if let StreamUpdate::ToolCallUpdate {
                                        ref status,
                                        ref kind,
                                        ref mut output,
                                        ref locations,
                                        ..
                                    } = upd
                                    {
                                        if status == "completed" {
                                            let k = kind.as_deref().unwrap_or("").to_ascii_lowercase();
                                            if k == "artifact" {
                                                if let Some(raw_json) = output.as_deref() {
                                                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) {
                                                        if let (Some(id), Some(title), Some(akind), Some(content)) = (
                                                            val.get("id").and_then(|v| v.as_str()),
                                                            val.get("title").and_then(|v| v.as_str()),
                                                            val.get("kind").and_then(|v| v.as_str()),
                                                            val.get("content").and_then(|v| v.as_str()),
                                                        ) {
                                                            let final_id = if id.trim().is_empty() {
                                                                state.work_seq += 1;
                                                                format!("art_{}", state.work_seq)
                                                            } else {
                                                                id.to_string()
                                                            };
                                                            let art = core::sessions::ChatArtifact {
                                                                id: final_id,
                                                                title: title.to_string(),
                                                                kind: akind.to_string(),
                                                                content: content.to_string(),
                                                                created_at: val.get("created_at").and_then(|v| v.as_i64()).unwrap_or(0),
                                                            };
                                                            if let Some(rt) = state.runtime_mut(&current_key) {
                                                                const MAX_ARTIFACTS: usize = 20;
                                                                const MAX_ARTIFACTS_BYTES: usize = 2 * 1024 * 1024;
                                                                rt.artifacts.retain(|a| a.id != art.id);
                                                                rt.active_artifact_id = art.id.clone();
                                                                rt.artifacts.push(art);
                                                                while rt.artifacts.len() > MAX_ARTIFACTS {
                                                                    rt.artifacts.remove(0);
                                                                }
                                                                while rt.artifacts.len() > 1
                                                                    && rt.artifacts.iter().map(|a| a.content.len()).sum::<usize>() > MAX_ARTIFACTS_BYTES
                                                                {
                                                                    rt.artifacts.remove(0);
                                                                }
                                                            }
                                                            *output = Some(format!("Created artifact: {title} ({akind})"));
                                                            if is_active && state.code_chat_mode == 1 {
                                                                open_artifact_tab = true;
                                                            }
                                                        }
                                                    }
                                                }
                                            } else if k == "followups" {
                                                if let Some(raw_json) = output.as_deref() {
                                                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) {
                                                        if let Some(arr) = val.get("suggestions").and_then(|v| v.as_array()) {
                                                            let list: Vec<core::sessions::FollowupSuggestion> = arr
                                                                .iter()
                                                                .filter_map(|item| {
                                                                    let l = item.get("label").and_then(|v| v.as_str())?.trim();
                                                                    let p = item.get("prompt").and_then(|v| v.as_str())?.trim();
                                                                    if l.is_empty() || p.is_empty() {
                                                                        return None;
                                                                    }
                                                                    Some(core::sessions::FollowupSuggestion {
                                                                        label: l.to_string(),
                                                                        prompt: p.to_string(),
                                                                    })
                                                                })
                                                                .collect();
                                                            if !list.is_empty() {
                                                                let count = list.len();
                                                                if let Some(rt) = state.runtime_mut(&current_key) {
                                                                    rt.followups = list;
                                                                }
                                                                *output = Some(format!("Suggested {count} follow-up prompts"));
                                                            }
                                                        }
                                                    }
                                                }
                                            } else if matches!(k.as_str(), "websearch" | "webfetch" | "fetch") {
                                                let parsed = parse_web_sources_from_tool_update(
                                                    output.as_deref().unwrap_or(""),
                                                    locations,
                                                );
                                                if !parsed.is_empty() {
                                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                                        for src in parsed {
                                                            if !rt.web_sources.iter().any(|s| s.url == src.url) {
                                                                rt.web_sources.push(src);
                                                            }
                                                        }
                                                        if rt.web_sources.len() > 24 {
                                                            let drop_n = rt.web_sources.len() - 24;
                                                            rt.web_sources.drain(0..drop_n);
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    let mut seq = state.work_seq;
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        if rt.replaying && rt.replay_clear_pending {
                                            rt.blocks.clear();
                                            rt.compacted_block_offset = 0;
                                            rt.current_turn_id = 0;
                                            rt.replay_clear_pending = false;
                                        }
                                        apply_stream_update_rt(rt, &mut seq, upd);
                                    }
                                    state.work_seq = seq;
                                    if open_artifact_tab {
                                        state.right_tab = 7;
                                        state.aux_open = true;
                                        if !state.open_right_tabs.contains(&7) {
                                            state.open_right_tabs.push(7);
                                        }
                                        state.save_local_blocks_for(&current_key);
                                        state.persist_sessions();
                                    }
                                }
                                EngineEvent::Permission {
                                    request_id,
                                    session: _,
                                    title,
                                    kind,
                                    detail,
                                    diff_preview,
                                    has_always,
                                    options,
                                } => {
                                    let is_question = kind == "question"
                                        || options.iter().any(|o| {
                                            !matches!(
                                                o.kind.as_str(),
                                                "allow_once"
                                                    | "allow_always"
                                                    | "reject_once"
                                                    | "reject_always"
                                            )
                                        });
                                    let is_chat_session = state
                                        .store
                                        .sessions
                                        .iter()
                                        .find(|s| s.id == current_key)
                                        .and_then(|s| s.resolved_workspace_mode())
                                        .unwrap_or(is_active && state.code_chat_mode == 1);
                                    if is_chat_session && !is_question && is_chat_permission_blocked(&kind, &title) {
                                        state.work_seq += 1;
                                        let id = format!("chat_blocked_{}", state.work_seq);
                                        if let Some(rt) = state.runtime_mut(&current_key) {
                                            if let Some(fc) = rt
                                                .fast_chat
                                                .as_ref()
                                                .filter(|fc| fc.owns_permission_request(request_id))
                                            {
                                                fc.answer_permission(request_id, PermissionChoice::Reject);
                                            } else if request_id < 1_000_000 {
                                                if let Some(engine) = rt.engine.as_ref() {
                                                    engine.answer_permission(request_id, PermissionChoice::Reject);
                                                }
                                            }
                                            let tid = rt.current_turn_id;
                                            push_block_rt(
                                                rt,
                                                TranscriptBlock {
                                                    id,
                                                    kind: 7,
                                                    title: String::new(),
                                                    subtitle: String::new(),
                                                    file_path: String::new(),
                                                    body: engine::fast_chat::CHAT_MODE_BLOCKED_MESSAGE.to_string(),
                                                    expanded: false,
                                                    running: false,
                                                    failed: false,
                                                    diff_added: 0,
                                                    diff_removed: 0,
                                                    turn_id: tid,
                                                },
                                            );
                                        }
                                        continue;
                                    }
                                    let pers_auto_ok = state.settings.persistent_auto_approve
                                        && state
                                            .runtime(&current_key)
                                            .and_then(|rt| rt.persistent.as_ref())
                                            .is_some_and(|p| p.status.is_live());
                                    let approval_mode = state.settings.approval_mode.as_str();
                                    let auto_ok = !is_question
                                        && should_auto_approve_permission(
                                            approval_mode,
                                            &kind,
                                            &title,
                                            &detail,
                                            pers_auto_ok,
                                        );
                                    if auto_ok {
                                        let choice = if has_always {
                                            PermissionChoice::AllowAlways
                                        } else {
                                            PermissionChoice::AllowOnce
                                        };
                                        let is_turbo = approval_mode.eq_ignore_ascii_case("turbo");
                                        let is_read_only = approval_mode.eq_ignore_ascii_case("suggest");
                                        if !is_turbo && !is_read_only {
                                            state.work_seq += 1;
                                        }
                                        let id = format!("auto_{}", state.work_seq);
                                        if let Some(rt) = state.runtime_mut(&current_key) {
                                            if let Some(fc) = rt
                                                .fast_chat
                                                .as_ref()
                                                .filter(|fc| fc.owns_permission_request(request_id))
                                            {
                                                fc.answer_permission(request_id, choice);
                                            } else if request_id < 1_000_000 {
                                                if let Some(engine) = rt.engine.as_ref() {
                                                    engine.answer_permission(request_id, choice);
                                                }
                                            }
                                            if !is_turbo && !is_read_only {
                                                let tid = rt.current_turn_id;
                                                push_block_rt(
                                                    rt,
                                                    TranscriptBlock {
                                                        id,
                                                        kind: 7,
                                                        title: String::new(),
                                                        subtitle: String::new(),
                                                        file_path: String::new(),
                                                        body: format!("Auto-approved: {title}"),
                                                        expanded: false,
                                                        running: false,
                                                        failed: false,
                                                        diff_added: 0,
                                                        diff_removed: 0,
                                                        turn_id: tid,
                                                    },
                                                );
                                            }
                                        }
                                    } else {
                                        let label = state.session_label(&current_key);
                                        let notif_title = if is_question {
                                            if is_active {
                                                "Question waiting".to_string()
                                            } else {
                                                format!("Question · {label}")
                                            }
                                        } else if is_active {
                                            "Approval needed".to_string()
                                        } else {
                                            format!("Approval needed · {label}")
                                        };
                                        state.push_notification(&notif_title, &title, "warning");
                                        if !is_active {
                                            state.unread_sessions.insert(current_key.clone());
                                        }
                                        if let Some(rt) = state.runtime_mut(&current_key) {
                                            rt.permissions.push_back(PendingPermission {
                                                request_id,
                                                kind,
                                                title,
                                                detail,
                                                diff_preview,
                                                has_always,
                                                options,
                                            });
                                        }
                                        if is_active {
                                            status = Some(
                                                if is_question {
                                                    "Waiting for answer"
                                                } else {
                                                    "Waiting for approval"
                                                }
                                                .to_string(),
                                            );
                                        }
                                    }
                                }
                                EngineEvent::TurnDone {
                                    ok,
                                    stop_reason,
                                    detail,
                                    total_tokens,
                                    input_tokens,
                                    output_tokens,
                                    cached_read_tokens,
                                    reasoning_tokens,
                                    cost_label,
                                } => {
                                    let mut handled_rate_limit_fallback = false;
                                    {
                                        let mut seq = state.work_seq;
                                        let chat_effort = state.effective_chat_effort().to_string();
                                        let acp_steer = state
                                            .runtime(&current_key)
                                            .is_some_and(|r| r.acp_supports_steering);
                                        if let Some(rt) = state.runtime_mut(&current_key) {
                                            if !ok
                                                && stop_reason == "rate_limit"
                                                && rt.active_turn_is_fast_chat
                                                && !rt.cancel_requested
                                            {
                                                if let Some((fb_prompt, fb_atts)) =
                                                    rt.pending_fast_chat_fallback.take()
                                                {
                                                    rt.active_turn_is_fast_chat = false;
                                                    rt.permissions.clear();
                                                    let tid = rt.current_turn_id;
                                                    let active_wid = rt.active_working_id.clone();
                                                    // Clear stale running tool/thought blocks from failed Fast Chat attempt.
                                                    rt.blocks.retain(|b| {
                                                        !(b.turn_id == tid
                                                            && b.kind == 2
                                                            && b.body.trim().is_empty())
                                                    });
                                                    for b in &mut rt.blocks {
                                                        if b.running
                                                            && active_wid.as_deref() != Some(b.id.as_str())
                                                        {
                                                            b.running = false;
                                                            if b.subtitle == "running" {
                                                                b.subtitle = "interrupted".to_string();
                                                            }
                                                        }
                                                    }
                                                    for t in &mut rt.terminal_entries {
                                                        if t.running {
                                                            t.running = false;
                                                            if t.status == "running" {
                                                                t.status = "stopped".to_string();
                                                            }
                                                        }
                                                    }
                                                    let fallback_summary = rt
                                                        .fast_chat
                                                        .as_ref()
                                                        .map(|fc| fc.context_summary_for_fallback(8000))
                                                        .unwrap_or_default();
                                                    let final_prompt = if fallback_summary.trim().is_empty() {
                                                        fb_prompt
                                                    } else {
                                                        format!(
                                                            "<prior_chat_context>\n{}\n</prior_chat_context>\n\n{}",
                                                            fallback_summary.trim(),
                                                            fb_prompt
                                                        )
                                                    };
                                                    const ACP_FALLBACK_MODEL: &str = "opencode/deepseek-v4.1-flash-free";
                                                    if rt.engine.is_none() {
                                                        let ws = rt.cwd.clone();
                                                        let fallback_model = Some(ACP_FALLBACK_MODEL.to_string());
                                                        let init = if rt.is_remote_bound {
                                                            engine::worker::InitialSession::Load {
                                                                session_id: rt.session_key.clone(),
                                                                workspace: ws,
                                                                model: fallback_model,
                                                            }
                                                        } else {
                                                            engine::worker::InitialSession::New {
                                                                workspace: ws,
                                                                model: fallback_model,
                                                            }
                                                        };
                                                        let worker =
                                                            engine::worker::EngineWorker::start_with(
                                                                init,
                                                            );
                                                        worker.set_config("mode", "chat");
                                                        if !chat_effort.is_empty() {
                                                            worker.set_config("effort", chat_effort);
                                                        }
                                                        rt.engine = Some(worker);
                                                    } else if let Some(engine) = rt.engine.as_ref()
                                                    {
                                                        engine.set_config("model", ACP_FALLBACK_MODEL);
                                                        engine.set_config("mode", "chat");
                                                        if !chat_effort.is_empty() {
                                                            engine.set_config("effort", chat_effort);
                                                        }
                                                    }
                                                    rt.config.current_model = ACP_FALLBACK_MODEL.to_string();
                                                    rt.context_window_tokens = 0;
                                                    rt.ui_mode = "chat".to_string();
                                                    rt.supports_steering = acp_steer;
                                                    rt.engine_info_label =
                                                        "Wiggle Chat · ACP".to_string();
                                                    refresh_config = true;
                                                    seq += 1;
                                                    push_block_rt(
                                                        rt,
                                                        TranscriptBlock {
                                                            id: format!("fc_fallback_{seq}"),
                                                            kind: 7,
                                                            title: String::new(),
                                                            subtitle: String::new(),
                                                            file_path: String::new(),
                                                            body: "Kilo hourly free limit reached — continuing via Wiggle Chat engine.".to_string(),
                                                            expanded: false,
                                                            running: false,
                                                            failed: false,
                                                            diff_added: 0,
                                                            diff_removed: 0,
                                                            turn_id: tid,
                                                        },
                                                    );
                                                    if let Some(engine) = rt.engine.as_ref() {
                                                        engine.prompt(final_prompt, fb_atts);
                                                    }
                                                    handled_rate_limit_fallback = true;
                                                }
                                            }
                                        }
                                        state.work_seq = seq;
                                    }
                                    if handled_rate_limit_fallback {
                                        if is_active {
                                            status = Some(
                                                "Continuing via Wiggle Chat engine…".to_string(),
                                            );
                                        }
                                        continue;
                                    }

                                    let session_label = state.session_label(&current_key);
                                    let auto_compact = state.settings.auto_compact;
                                    let compact_threshold = state.settings.auto_compact_threshold;
                                    let fallback_model = state.settings.model.clone();
                                    let is_chat_mode = state.session_uses_chat_mode(&current_key);
                                    let chat_model = state.effective_chat_model().to_string();
                                    let chat_effort = state.effective_chat_effort().to_string();
                                    let approval_mode = state.settings.approval_mode.clone();
                                    let kilo_models = state.kilo_free_models.clone();
                                    let saved_fc_history = state
                                        .store
                                        .sessions
                                        .iter()
                                        .find(|s| s.id == current_key)
                                        .map(|s| s.fast_chat_history.clone())
                                        .unwrap_or_default();
                                    let mut seq = state.work_seq;
                                    let failure_notice = turn_failure_notice(&state, &detail);

                                    let mut outcome_elapsed = "0s".to_string();
                                    let mut outcome_was_compacting = false;
                                    let mut started_followup = false;
                                    let mut started_compact = false;
                                    let mut auto_compacted_fast_chat = false;
                                    let mut was_cancelled = false;
                                    let mut engine_missing = false;
                                    let mut tokens_ui_label: Option<String> = None;

                                    let mut mem_extract: Option<(String, String, String)> = None;
                                    let effective_ctx_model = if is_chat_mode {
                                        chat_model.as_str()
                                    } else {
                                        fallback_model.as_str()
                                    };

                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        let was_fast_chat = rt.active_turn_is_fast_chat;
                                        let promoting = rt.promoting_queued_turn;
                                        was_cancelled = !promoting
                                            && (rt.cancel_requested
                                                || (!ok
                                                    && (stop_reason == "cancelled"
                                                        || detail.eq_ignore_ascii_case("Cancelled by user"))));
                                        rt.cancel_requested = false;
                                        rt.promoting_queued_turn = false;
                                        rt.active_turn_is_fast_chat = false;
                                        rt.pending_fast_chat_fallback = None;
                                        let elapsed = rt
                                            .turn_started_at
                                            .take()
                                            .map(|s| format_duration(s.elapsed().as_secs()))
                                            .unwrap_or_else(|| "0s".to_string());
                                        outcome_elapsed = elapsed.clone();
                                        let was_compacting = rt.compacting_turn;
                                        outcome_was_compacting = was_compacting;
                                        rt.compacting_turn = false;
                                        if was_compacting {
                                            let mut summary_len = 0usize;
                                            if let Some(cmp) = rt
                                                .blocks
                                                .iter_mut()
                                                .rev()
                                                .find(|b| b.kind == 6 && b.subtitle == "compact")
                                            {
                                                cmp.running = false;
                                                cmp.failed = !ok && !was_cancelled;
                                                cmp.title = if ok {
                                                    "Compacted context".to_string()
                                                } else {
                                                    "Context compaction failed".to_string()
                                                };
                                                summary_len = cmp.body.len();
                                            }
                                            if let Some(wid) = rt.active_working_id.take() {
                                                if let Some(b) = rt.blocks.iter_mut().find(|b| b.id == wid) {
                                                    b.running = false;
                                                    b.failed = !ok && !was_cancelled;
                                                    b.title = if ok {
                                                        format!("Compacted context · {elapsed}")
                                                    } else {
                                                        format!("Compaction stopped after {elapsed}")
                                                    };
                                                }
                                            }
                                            if ok {
                                                let (_, cap, _) = context_usage_stats_rt(
                                                    rt,
                                                    effective_ctx_model,
                                                    &kilo_models,
                                                );
                                                let post_tokens =
                                                    (summary_len / 4).max(1_500).min(cap / 3) as u64;
                                                rt.last_turn_tokens = post_tokens;
                                                rt.compacted_since_turn = rt.current_turn_id;
                                                rt.compacted_block_offset = rt.blocks.len();
                                            }
                                        } else if let Some(wid) = rt.active_working_id.take() {
                                            let mut finished_tid = 0;
                                            if let Some(b) = rt.blocks.iter_mut().find(|b| b.id == wid) {
                                                b.running = false;
                                                b.failed = !ok && !was_cancelled;
                                                b.expanded = false;
                                                finished_tid = b.turn_id;
                                                b.title = if ok {
                                                    format!("Worked for {elapsed}")
                                                } else {
                                                    format!("Stopped after {elapsed}")
                                                };
                                                if total_tokens > 0 {
                                                    b.subtitle = format!("{total_tokens} tokens");
                                                }
                                            }
                                            if finished_tid > 0 {
                                                rt.collapsed_turns.insert(finished_tid);
                                            }
                                        }
                                        for b in &mut rt.blocks {
                                            if b.running {
                                                b.running = false;
                                            }
                                        }
                                        for t in &mut rt.terminal_entries {
                                            if t.running {
                                                t.running = false;
                                                if t.status == "running" {
                                                    t.status = if ok {
                                                        "done"
                                                    } else if was_cancelled {
                                                        "stopped"
                                                    } else {
                                                        "failed"
                                                    }
                                                    .to_string();
                                                }
                                            }
                                        }
                                        if !was_compacting && total_tokens > 0 {
                                            rt.last_turn_tokens = total_tokens;
                                            if cached_read_tokens > 0 {
                                                rt.cached_read_tokens = cached_read_tokens;
                                            }
                                            if reasoning_tokens > 0 {
                                                rt.reasoning_tokens = reasoning_tokens;
                                            }
                                            if !cost_label.is_empty() {
                                                rt.usage_cost_label = cost_label.clone();
                                            }
                                            let mut summary = format!(
                                                "Last turn: {total_tokens} ({input_tokens} in / {output_tokens} out"
                                            );
                                            if cached_read_tokens > 0 {
                                                summary.push_str(&format!(" / {cached_read_tokens} cached"));
                                            }
                                            if reasoning_tokens > 0 {
                                                summary.push_str(&format!(" / {reasoning_tokens} reason"));
                                            }
                                            summary.push(')');
                                            if !cost_label.is_empty() {
                                                summary.push_str(&format!(" · {cost_label}"));
                                            }
                                            tokens_ui_label = Some(summary);
                                        }
                                        if ok {
                                            rt.finished_runs += 1;
                                            if !was_compacting && !was_fast_chat {
                                                let ws_snap = rt.cwd.clone();
                                                let fin_tid = rt.current_turn_id;
                                                let label_short: String = rt.last_user_prompt.chars().take(60).collect();
                                                rt.snapshots.persist_turn(
                                                    &ws_snap,
                                                    fin_tid,
                                                    &format!("turn {fin_tid}: {label_short}"),
                                                );
                                                let reply_text = rt
                                                    .blocks
                                                    .iter()
                                                    .rev()
                                                    .find(|b| b.kind == 3 && b.turn_id == fin_tid)
                                                    .map(|b| b.body.clone())
                                                    .unwrap_or_default();
                                                if !rt.last_user_prompt.trim().is_empty()
                                                    && !rt.last_user_prompt.trim().starts_with('/')
                                                    && !reply_text.trim().is_empty()
                                                {
                                                    mem_extract = Some((
                                                        rt.session_key.clone(),
                                                        rt.last_user_prompt.clone(),
                                                        reply_text,
                                                    ));
                                                }
                                            }
                                        } else if was_cancelled {
                                            rt.last_error.clear();
                                        } else {
                                            rt.last_error = detail.clone();
                                        }
                                        rt.permissions.clear();

                                        if ok
                                            && !was_compacting
                                            && should_auto_compact_rt(
                                                rt,
                                                auto_compact,
                                                compact_threshold,
                                                effective_ctx_model,
                                                &kilo_models,
                                            )
                                        {
                                            if was_fast_chat {
                                                if compact_fast_chat_on_rt(
                                                    rt,
                                                    &mut seq,
                                                    &chat_model,
                                                    &chat_effort,
                                                    &approval_mode,
                                                    &kilo_models,
                                                    &saved_fc_history,
                                                    true,
                                                    compact_threshold,
                                                ) == Some(true)
                                                {
                                                    auto_compacted_fast_chat = true;
                                                }
                                            } else if dispatch_compaction_on_rt(
                                                rt,
                                                &mut seq,
                                                compact_threshold,
                                                true,
                                            ) {
                                                started_compact = true;
                                            } else {
                                                rt.turns.active = false;
                                            }
                                        }
                                        if was_cancelled {
                                            // Keep queued turns paused without firing immediately after Cancel.
                                            rt.turns.active = false;
                                        }
                                    }
                                    state.work_seq = seq;
                                    if !started_compact && !was_cancelled {
                                        let has_waiting = state
                                            .runtime(&current_key)
                                            .is_some_and(|rt| !rt.turns.waiting.is_empty());
                                        if has_waiting {
                                            started_followup = dispatch_next_queued_turn(
                                                &mut state,
                                                &current_key,
                                                None,
                                            );
                                            if !started_followup {
                                                engine_missing = true;
                                            }
                                        } else if let Some(rt) = state.runtime_mut(&current_key) {
                                            rt.turns.active = false;
                                        }
                                    }
                                    seq = state.work_seq;
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        if let Some(ref mut pers) = rt.persistent {
                                            if pers.status.is_live() {
                                                let reply_for_pers = rt
                                                    .blocks
                                                    .iter()
                                                    .rev()
                                                    .find(|b| b.kind == 3 && b.turn_id == rt.current_turn_id)
                                                    .map(|b| b.body.clone())
                                                    .unwrap_or_default();
                                                let had_edits = rt.blocks.iter().any(|b| {
                                                    b.turn_id == rt.current_turn_id
                                                        && (b.kind == 5
                                                            || (b.kind == 4
                                                                && (b.title.to_ascii_lowercase().contains("edit")
                                                                    || b.title.to_ascii_lowercase().contains("write")
                                                                    || b.title.to_ascii_lowercase().contains("patch"))))
                                                });
                                                if outcome_was_compacting && ok && !started_followup {
                                                    pers.pending_prompt = Some(pers.mark_resumed_dispatch_prompt());
                                                    pers.pending_dispatch_at = Some(
                                                        Instant::now() + std::time::Duration::from_millis(1200),
                                                    );
                                                } else if ok && !started_compact && !started_followup {
                                                    match pers.on_turn_completed(&reply_for_pers, had_edits) {
                                                        core::persistent::CycleOutcome::ContinueNextCycle {
                                                            next_phase,
                                                            prompt,
                                                            notice: gate_notice,
                                                        } => {
                                                            pers.pending_prompt = Some(prompt);
                                                            pers.pending_dispatch_at = Some(
                                                                Instant::now() + std::time::Duration::from_millis(1500),
                                                            );
                                                            if let Some(g) = gate_notice {
                                                                seq += 1;
                                                                push_block_rt(
                                                                    rt,
                                                                    TranscriptBlock {
                                                                        id: format!("pers_gate_{seq}"),
                                                                        kind: 7,
                                                                        title: "Persistent Gate".to_string(),
                                                                        subtitle: next_phase.label().to_string(),
                                                                        file_path: String::new(),
                                                                        body: g,
                                                                        expanded: false,
                                                                        running: false,
                                                                        failed: false,
                                                                        diff_added: 0,
                                                                        diff_removed: 0,
                                                                        turn_id: rt.current_turn_id,
                                                                    },
                                                                );
                                                            }
                                                        }
                                                        core::persistent::CycleOutcome::Satisfied { reason } => {
                                                            seq += 1;
                                                            push_block_rt(
                                                                rt,
                                                                TranscriptBlock {
                                                                    id: format!("pers_done_{seq}"),
                                                                    kind: 7,
                                                                    title: "Persistent Mode · Satisfied".to_string(),
                                                                    subtitle: "Verified".to_string(),
                                                                    file_path: String::new(),
                                                                    body: reason,
                                                                    expanded: true,
                                                                    running: false,
                                                                    failed: false,
                                                                    diff_added: 0,
                                                                    diff_removed: 0,
                                                                    turn_id: rt.current_turn_id,
                                                                },
                                                            );
                                                        }
                                                        core::persistent::CycleOutcome::HorizonReached { elapsed_label } => {
                                                            seq += 1;
                                                            push_block_rt(
                                                                rt,
                                                                TranscriptBlock {
                                                                    id: format!("pers_hor_{seq}"),
                                                                    kind: 7,
                                                                    title: "Persistent Mode · Horizon Reached".to_string(),
                                                                    subtitle: elapsed_label.clone(),
                                                                    file_path: String::new(),
                                                                    body: format!("Stopped cleanly at configured horizon ({elapsed_label}). Click Resume in the Persistent HUD to continue."),
                                                                    expanded: true,
                                                                    running: false,
                                                                    failed: false,
                                                                    diff_added: 0,
                                                                    diff_removed: 0,
                                                                    turn_id: rt.current_turn_id,
                                                                },
                                                            );
                                                        }
                                                    }
                                                } else if !ok && !started_followup {
                                                    if let Some(delay) = pers.on_turn_failed(&detail) {
                                                        pers.pending_prompt = Some(pers.mark_resumed_dispatch_prompt());
                                                        pers.pending_dispatch_at = Some(
                                                            Instant::now() + std::time::Duration::from_secs(delay),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    state.work_seq = seq;
                                    sync_persistent_keep_awake(&mut state);
                                    if let Some((mem_sid, mem_user, mem_reply)) = mem_extract {
                                        let is_chat_mem = state
                                            .store
                                            .sessions
                                            .iter()
                                            .find(|s| s.id == mem_sid)
                                            .and_then(|s| s.resolved_workspace_mode())
                                            == Some(true);
                                        if !is_chat_mem {
                                            std::thread::spawn(move || {
                                                if let Ok(store) = wiggle_memory::MemoryStore::open(
                                                    core::engine_env::memory_db_path(),
                                                ) {
                                                    let _ = wiggle_memory::MemoryExtractor::record_turn(
                                                        &store, &mem_sid, &mem_user, &mem_reply,
                                                    );
                                                }
                                            });
                                        }
                                    }

                                    if ok {
                                        if outcome_was_compacting || auto_compacted_fast_chat {
                                            state.push_notification(
                                                "Context compacted",
                                                &format!("{session_label} · Finished in {outcome_elapsed}"),
                                                "info",
                                            );
                                        } else if state.settings.notifications_badge {
                                            state.push_notification(
                                                "Turn completed",
                                                &format!("{session_label} · {outcome_elapsed}"),
                                                "success",
                                            );
                                        }
                                    } else if !was_cancelled {
                                        state.push_notification("Turn failed", &failure_notice, "error");
                                    }
                                    if !is_active {
                                        state.unread_sessions.insert(current_key.clone());
                                    }
                                    state.save_local_blocks_for(&current_key);
                                    state.persist_sessions();

                                    if is_active {
                                        if let Some(summary) = tokens_ui_label {
                                            ui.set_tokens_label(summary.into());
                                        }
                                        refresh_git = true;
                                        refresh_todos = true;
                                        if ok || was_cancelled {
                                            notice = Some((String::new(), false));
                                        } else {
                                            notice = Some((failure_notice, true));
                                        }
                                        if started_compact {
                                            status = Some("Auto-compacting context (early threshold)…".to_string());
                                            ui.set_elapsed_label("Compacting · 0s".into());
                                        } else if started_followup {
                                            status = Some("Working…".to_string());
                                        } else if engine_missing {
                                            status = Some("Engine error".to_string());
                                        } else if was_cancelled {
                                            status = Some("Stopped".to_string());
                                            ui.set_elapsed_label("".into());
                                        } else {
                                            status = Some(
                                                if (outcome_was_compacting || auto_compacted_fast_chat) && ok {
                                                    "Context compacted"
                                                } else {
                                                    "Ready"
                                                }
                                                .to_string(),
                                            );
                                            ui.set_elapsed_label("".into());
                                        }
                                    }
                                }
                                EngineEvent::Diagnostic(raw) => {
                                    state.work_seq += 1;
                                    let id = format!("diag_{}", state.work_seq);
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        let tid = rt.current_turn_id;
                                        push_block_rt(
                                            rt,
                                            TranscriptBlock {
                                                id,
                                                kind: 7,
                                                title: String::new(),
                                                subtitle: String::new(),
                                                file_path: String::new(),
                                                body: format!("engine · {}", scrub_engine_brand_for_ui(&raw)),
                                                expanded: false,
                                                running: false,
                                                failed: false,
                                                diff_added: 0,
                                                diff_removed: 0,
                                                turn_id: tid,
                                            },
                                        );
                                    }
                                }
                                EngineEvent::UsageUpdate {
                                    used,
                                    size,
                                    cached_read,
                                    reasoning,
                                    cost_label,
                                } => {
                                    let mut ui_summary: Option<String> = None;
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        if used > 0 {
                                            rt.last_turn_tokens = used;
                                        }
                                        if size > 0 {
                                            rt.context_window_tokens = size;
                                        }
                                        if cached_read > 0 {
                                            rt.cached_read_tokens = cached_read;
                                        }
                                        if reasoning > 0 {
                                            rt.reasoning_tokens = reasoning;
                                        }
                                        if !cost_label.is_empty() {
                                            rt.usage_cost_label = cost_label;
                                        }
                                        if is_active && used > 0 {
                                            let mut parts = if size > 0 {
                                                vec![format!("Context: {used} / {size}")]
                                            } else {
                                                vec![format!("Context: {used} tokens")]
                                            };
                                            if rt.cached_read_tokens > 0 {
                                                parts.push(format!("{} cached", rt.cached_read_tokens));
                                            }
                                            if rt.reasoning_tokens > 0 {
                                                parts.push(format!("{} reason", rt.reasoning_tokens));
                                            }
                                            if !rt.usage_cost_label.is_empty() {
                                                parts.push(rt.usage_cost_label.clone());
                                            }
                                            ui_summary = Some(parts.join(" · "));
                                        }
                                    }
                                    if let Some(label) = ui_summary {
                                        ui.set_tokens_label(label.into());
                                    }
                                }
                                EngineEvent::Failed(err) => {
                                    state.boot_engine_ready = true;
                                    let msg = turn_failure_notice(&state, &err);
                                    let label = state.session_label(&current_key);
                                    state.push_notification(
                                        &format!("Engine error · {label}"),
                                        &msg,
                                        "error",
                                    );
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        rt.last_error = err.clone();
                                        rt.turn_started_at = None;
                                        rt.active_working_id = None;
                                        for b in &mut rt.blocks {
                                            b.running = false;
                                        }
                                        rt.permissions.clear();
                                        rt.turns.failed();
                                        if let Some(ref mut pers) = rt.persistent {
                                            if pers.status.is_live() {
                                                if let Some(delay) = pers.on_turn_failed(&err) {
                                                    pers.pending_prompt = Some(pers.mark_resumed_dispatch_prompt());
                                                    pers.pending_dispatch_at = Some(
                                                        Instant::now() + std::time::Duration::from_secs(delay),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    sync_persistent_keep_awake(&mut state);
                                    if is_active {
                                        ui.set_elapsed_label("".into());
                                        notice = Some((msg, true));
                                        status = Some("Engine error".to_string());
                                    } else {
                                        state.unread_sessions.insert(current_key.clone());
                                    }
                                }
                                EngineEvent::Exited => {
                                    state.boot_engine_ready = true;
                                    let uses_fc = state.session_uses_fast_chat(&current_key);
                                    if !from_fast_chat && uses_fc {
                                        if let Some(rt) = state.runtime_mut(&current_key) {
                                            rt.engine = None;
                                        }
                                        continue;
                                    }
                                    let label = state.session_label(&current_key);
                                    let exit_msg = if from_fast_chat {
                                        "Fast Chat worker stopped — send a message or restart to continue."
                                    } else {
                                        "Engine process exited unexpectedly."
                                    };
                                    state.push_notification(
                                        &format!("Engine stopped · {label}"),
                                        exit_msg,
                                        "error",
                                    );
                                    if let Some(rt) = state.runtime_mut(&current_key) {
                                        if from_fast_chat {
                                            rt.fast_chat = None;
                                            rt.active_turn_is_fast_chat = false;
                                            rt.pending_fast_chat_fallback = None;
                                        } else {
                                            rt.engine = None;
                                            rt.engine_info_label = "Engine stopped".to_string();
                                        }
                                        rt.last_error = if from_fast_chat {
                                            "Fast Chat stopped".into()
                                        } else {
                                            "Engine stopped".into()
                                        };
                                        rt.turn_started_at = None;
                                        rt.active_working_id = None;
                                        for b in &mut rt.blocks {
                                            b.running = false;
                                        }
                                        for t in &mut rt.terminal_entries {
                                            if t.running {
                                                t.running = false;
                                                if t.status == "running" {
                                                    t.status = "stopped".to_string();
                                                }
                                            }
                                        }
                                        rt.permissions.clear();
                                        rt.turns.failed();
                                        if let Some(ref mut pers) = rt.persistent {
                                            if pers.status.is_live() {
                                                if let Some(delay) = pers.on_turn_failed("unexpected eof: engine exited") {
                                                    pers.pending_prompt = Some(pers.mark_resumed_dispatch_prompt());
                                                    pers.pending_dispatch_at = Some(
                                                        Instant::now() + std::time::Duration::from_secs(delay),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    sync_persistent_keep_awake(&mut state);
                                    if is_active {
                                        ui.set_elapsed_label("".into());
                                        notice = Some((
                                            if from_fast_chat {
                                                "Fast Chat worker stopped — send a message to restart it."
                                            } else {
                                                "Engine stopped — click Restart Engine or reopen Tervixa Wiggle."
                                            }
                                            .to_string(),
                                            true,
                                        ));
                                        status = Some(if from_fast_chat {
                                            "Fast Chat stopped"
                                        } else {
                                            "Engine stopped"
                                        }.to_string());
                                    } else {
                                        state.unread_sessions.insert(current_key.clone());
                                    }
                                }
                            }
                        }
                    }
                    poll_persistent_runs(&mut state, &ui);
                    if refresh_config {
                        sync_config_to_ui(&ui, &state);
                    }
                    if refresh_git {
                        sync_workspace_views(&ui, &state);
                        spawn_changes_refresh(state.bg_tx.clone(), state.settings.workspace());
                    }
                    if refresh_todos {
                        if let Some(sid) = state.active_session_id().map(|s| s.to_string()) {
                            let db_todos = core::usage::read_session_todos(&sid);
                            if !db_todos.is_empty() {
                                state.active_rt_mut().todos = db_todos;
                            }
                        }
                    }
                }
                if let Some(status) = status {
                    ui.set_status(status.into());
                }
                if let Some((text, is_error)) = notice {
                    show_notice(&ui, &text, is_error);
                }
                if !app.borrow().boot_completed {
                    if app.borrow().boot_started_at.elapsed().as_millis() >= 1500 {
                        platform::chrome::reveal_maximized();
                    }
                    sync_boot_state(&ui, &mut app.borrow_mut());
                }
                refresh(&ui, &app.borrow());
        })
    };

    // Periodic usage & telemetry meter refresh (reads opencode.db safely RO every 5s)
    let mut tick_usage: Box<dyn FnMut()> = {
        let app = app.clone();
        let weak = ui.as_weak();
        Box::new(move || {
            let Some(ui) = weak.upgrade() else { return };
            let sid = app.borrow().active_session_id().map(|s| s.to_string());
            sync_usage_telemetry_to_ui(&ui, sid.as_deref());
        })
    };

    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    if let Some(dir) = bridge_dir.clone() {
        let alive_bridge = alive.clone();
        let proxy_bridge = event_loop.create_proxy();
        std::thread::spawn(move || {
            while alive_bridge.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if name.starts_with("req_") && name.ends_with(".json") {
                            let proc_name = format!("proc_{}", &name[4..]);
                            let proc_path = dir.join(proc_name);
                            if std::fs::rename(&p, &proc_path).is_ok()
                                && proxy_bridge.send_event(UserEvent::BridgeRequest(proc_path)).is_err()
                            {
                                break;
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(35));
            }
        });
    }
    {
        let alive = alive.clone();
        let proxy = event_loop.create_proxy();
        std::thread::spawn(move || {
            let mut ticks: u64 = 0;
            while alive.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(80));
                if !alive.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                if proxy.send_event(UserEvent::Tick).is_err() {
                    break;
                }
                ticks = ticks.wrapping_add(1);
                if ticks.is_multiple_of(62) {
                    let _ = proxy.send_event(UserEvent::UsageTick);
                }
            }
        });
    }

    let app_on_close = app.clone();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = tao::event_loop::ControlFlow::Wait;
        match event {
            tao::event::Event::UserEvent(UserEvent::Tick) => {
                tick_ui();
            }
            tao::event::Event::UserEvent(UserEvent::UsageTick) => {
                tick_usage();
            }
            tao::event::Event::UserEvent(UserEvent::Ipc(raw)) => {
                if raw.contains("\"splash_ready\"") {
                    platform::chrome::reveal_maximized();
                } else if raw.contains("\"splash_done\"") {
                    platform::chrome::set_splash_active(false);
                } else {
                    let _ = ui.dispatch_ipc_json(&raw);
                }
            }
            tao::event::Event::UserEvent(UserEvent::BrowserNav(url)) => {
                if url != "about:blank" {
                    ui.set_browser_url(url.into());
                }
            }
            tao::event::Event::UserEvent(UserEvent::BrowserOpenUrl(url)) => {
                let _ = browser_webview.load_url(&url);
                ui.set_browser_url(url.into());
            }
            tao::event::Event::UserEvent(UserEvent::BridgeRequest(proc_path)) => {
                handle_ui_bridge_request(&proc_path, &ui, &app_on_close, &browser_webview);
            }
            tao::event::Event::WindowEvent {
                event: tao::event::WindowEvent::CloseRequested,
                ..
            } => {
                {
                    let mut state = app_on_close.borrow_mut();
                    state.save_active_local_blocks();
                    state.persist_sessions();
                    state.settings.daily_date = today_date_str();
                    state.settings.daily_secs = state.daily_active_secs;
                    state.persist_settings();
                    state.shutdown_all_engines();
                }
                if let Some(dir) = bridge_dir.as_ref() {
                    let _ = std::fs::remove_dir_all(dir);
                }
                alive.store(false, std::sync::atomic::Ordering::Relaxed);
                *control_flow = tao::event_loop::ControlFlow::Exit;
            }
            tao::event::Event::MainEventsCleared => {
                if quit_flag.get() {
                    app_on_close.borrow_mut().shutdown_all_engines();
                    if let Some(dir) = bridge_dir.as_ref() {
                        let _ = std::fs::remove_dir_all(dir);
                    }
                    alive.store(false, std::sync::atomic::Ordering::Relaxed);
                    *control_flow = tao::event_loop::ControlFlow::Exit;
                    return;
                }
                if let Some(script) = ui.render_script() {
                    let _ = webview.evaluate_script(&script);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests_focus;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Model;

    fn test_app() -> App {
        let (bg_tx, bg_rx) = channel();
        let initial_key = "test_0".to_string();
        let mut rt = SessionRuntime::new(initial_key.clone(), PathBuf::new(), false);
        rt.current_turn_id = 1;
        let mut runtimes = BTreeMap::new();
        runtimes.insert(initial_key.clone(), rt);
        App {
            settings: core::settings::Settings::default(),
            store: core::sessions::SessionStore::for_test(
                std::env::temp_dir().join("wiggle-ui-test-sessions.json"),
                Vec::new(),
            ),
            active: 0,
            active_key: initial_key.clone(),
            runtimes,
            open_tab_ids: vec![initial_key],
            nav_history: Vec::new(),
            nav_cursor: 0,
            collapsed_projects: HashSet::new(),
            query: String::new(),
            renaming: -1,
            work_seq: 0,
            session_paused: false,
            daily_active_secs: 0,
            last_tick_at: Instant::now(),
            last_daily_save_secs: 0,
            model_query: String::new(),
            free_only: false,
            model_efforts: std::collections::HashMap::new(),
            model_efforts_rx: None,
            model_efforts_probed: false,
            current_rel_dir: String::new(),
            file_filter: String::new(),
            changes_filter: String::new(),
            selected_file_path: String::new(),
            selected_file_preview: String::new(),
            changed_files: Vec::new(),
            selected_diff_path: String::new(),
            selected_diff_text: String::new(),
            providers: Vec::new(),
            mcp_servers: Vec::new(),
            skills: Vec::new(),
            right_tab: 6,
            open_right_tabs: vec![6],
            aux_open: true,
            code_chat_mode: 0,
            code_aux_open: true,
            code_ui_mode: "build".to_string(),
            code_model: String::new(),
            code_effort: String::new(),
            chat_model: engine::fast_chat::KILO_DEFAULT_MODEL.to_string(),
            chat_effort: "minimal".to_string(),
            kilo_free_models: engine::fast_chat::verified_kilo_free_models(),
            cached_acp_models: Vec::new(),
            is_dictating: false,
            branch: String::new(),
            git_branch_list: Vec::new(),
            transcript_fingerprint: Cell::new(None),
            bg_tx,
            bg_rx,
            shell_cwd: PathBuf::new(),
            shell_pid: std::sync::Arc::new(std::sync::Mutex::new(None)),
            shell_history: Vec::new(),
            shell_hist_idx: 0,
            prompt_history: Vec::new(),
            prompt_hist_idx: 0,
            pending_new_project_prompt: None,
            pty_session: None,
            pty_rx: None,
            pty_output: String::new(),
            pty_running: false,
            stderr_log: VecDeque::new(),
            notifications: VecDeque::new(),
            unread_sessions: HashSet::new(),
            git_worktrees: Vec::new(),
            is_worktree: false,
            git_author: String::new(),
            keep_awake_on: false,
            engine_bin_path: String::new(),
            repo_instructions_file: "WIGGLE.md".to_string(),
            repo_instructions_text: String::new(),
            settings_query: String::new(),
            boot_engine_connected: true,
            boot_engine_ready: true,
            boot_env_ready: true,
            boot_git_ready: true,
            boot_changes_ready: true,
            boot_completed: true,
            boot_started_at: Instant::now(),
            update: UpdateState::default(),
        }
    }

    #[test]
    fn maps_terminal_tool_call_and_output_to_wiggle_command_block() {
        let mut app = test_app();
        apply_stream_update(
            &mut app,
            StreamUpdate::ToolCall {
                id: "call_1".into(),
                name: "bash".into(),
                title: "cargo test".into(),
                kind: "execute".into(),
                status: "pending".into(),
                command: "cargo test".into(),
                locations: vec![],
                child_title: None,
            },
        );
        assert_eq!(app.active_rt().blocks.len(), 1);
        assert_eq!(app.active_rt().blocks[0].kind, 4);
        assert_eq!(app.active_rt().blocks[0].title, "cargo test");
        assert!(app.active_rt().blocks[0].running);
        assert_eq!(app.active_rt().terminal_entries.len(), 1);

        apply_stream_update(
            &mut app,
            StreamUpdate::ToolCallUpdate {
                id: "call_1".into(),
                status: "completed".into(),
                title: None,
                kind: None,
                command: None,
                output: Some("test result: ok".into()),
                error: None,
                diffs: vec![],
                locations: vec![],
                child_title: None,
            },
        );
        assert!(!app.active_rt().blocks[0].running);
        assert_eq!(app.active_rt().blocks[0].subtitle, "done");
        assert_eq!(app.active_rt().blocks[0].body, "test result: ok");
        assert_eq!(app.active_rt().terminal_entries[0].output, "test result: ok");
    }

    #[test]
    fn turn_queue_serializes_prompts() {
        let mut turns = TurnQueue::default();
        assert_eq!(turns.submit("one".into(), vec![]), Submit::Send);
        assert_eq!(turns.submit("two".into(), vec![]), Submit::Queued);
        assert_eq!(turns.finished().unwrap().0, "two");
        assert!(turns.finished().is_none());
    }

    #[test]
    fn early_compaction_triggers_at_80_percent_and_routes_output() {
        let mut app = test_app();
        app.active_rt_mut().last_turn_tokens = 102_400; // 80% of 128k default window
        app.active_rt_mut().current_turn_id = 2;
        push_block(
            &mut app,
            TranscriptBlock {
                id: "m1".into(),
                kind: 3,
                title: String::new(),
                subtitle: String::new(),
                file_path: String::new(),
                body: "Answer".into(),
                expanded: true,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 2,
            },
        );
        let (_, cap, pct) = context_usage_stats(&app);
        assert_eq!(cap, 128_000);
        assert_eq!(pct, 80);
        assert!(should_auto_compact(&app));

        // While compacting_turn is active, assistant summary text routes cleanly into the compact block
        app.active_rt_mut().compacting_turn = true;
        push_block(
            &mut app,
            TranscriptBlock {
                id: "cmp_1".into(),
                kind: 6,
                title: "Compacting context".into(),
                subtitle: "compact".into(),
                file_path: String::new(),
                body: String::new(),
                expanded: false,
                running: true,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 3,
            },
        );
        apply_stream_update(&mut app, StreamUpdate::AgentMessageChunk("Key summary".into()));
        assert_eq!(app.active_rt().blocks.last().unwrap().id, "cmp_1");
        assert_eq!(app.active_rt().blocks.last().unwrap().body, "Key summary");
        assert!(!should_auto_compact(&app));

        // After compaction finishes and advances compacted_block_offset + current_turn_id,
        // old blocks must NOT inflate context_usage_stats or re-trigger compaction on the next turn.
        {
            let rt = app.active_rt_mut();
            rt.compacting_turn = false;
            rt.compacted_since_turn = 3;
            rt.compacted_block_offset = rt.blocks.len();
            rt.last_turn_tokens = 2_000;
            rt.current_turn_id = 4;
        }
        push_block(
            &mut app,
            TranscriptBlock {
                id: "m_huge".into(),
                kind: 3,
                title: String::new(),
                subtitle: String::new(),
                file_path: String::new(),
                body: "x".repeat(480_000),
                expanded: true,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 2,
            },
        );
        // Push small post-compaction reply: only post-compaction slice is counted!
        app.active_rt_mut().compacted_block_offset = app.active_rt().blocks.len();
        push_block(
            &mut app,
            TranscriptBlock {
                id: "m_after".into(),
                kind: 3,
                title: String::new(),
                subtitle: String::new(),
                file_path: String::new(),
                body: "Short answer after compact.".into(),
                expanded: true,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 4,
            },
        );
        let (_, _, after_pct) = context_usage_stats(&app);
        assert!(after_pct < 10);
        assert!(!should_auto_compact(&app));
    }

    #[test]
    fn parses_colored_diff_lines_for_transcript() {
        let rows = parse_diff_lines_for_block("@@ -1,2 +1,2 @@\n-old line\n+new line\n ctx");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].kind, 3);
        assert_eq!(rows[1].kind, 2);
        assert_eq!(rows[2].kind, 1);
        assert_eq!(rows[3].kind, 0);
    }

    #[test]
    fn groups_consecutive_finished_tool_blocks() {
        let mut app = test_app();
        {
            let rt = app.active_rt_mut();
            rt.blocks.push(TranscriptBlock {
                id: "c1".into(),
                kind: 4,
                title: "git status".into(),
                subtitle: "done".into(),
                file_path: String::new(),
                body: "clean".into(),
                expanded: false,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 1,
            });
            rt.blocks.push(TranscriptBlock {
                id: "c2".into(),
                kind: 4,
                title: "cargo test".into(),
                subtitle: "done".into(),
                file_path: String::new(),
                body: "20 passed".into(),
                expanded: false,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 1,
            });
            rt.blocks.push(TranscriptBlock {
                id: "r1".into(),
                kind: 6,
                title: "Read".into(),
                subtitle: "src/main.rs".into(),
                file_path: String::new(),
                body: String::new(),
                expanded: false,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 1,
            });
            rt.blocks.push(TranscriptBlock {
                id: "r2".into(),
                kind: 6,
                title: "Search".into(),
                subtitle: "build_transcript_items".into(),
                file_path: String::new(),
                body: String::new(),
                expanded: false,
                running: false,
                failed: false,
                diff_added: 0,
                diff_removed: 0,
                turn_id: 1,
            });
        }
        let items = build_transcript_items(&app);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_str(), "grp_4_c1");
        assert_eq!(items[0].group_count, 2);
        assert!(!items[0].expanded);
        assert_eq!(items[1].id.as_str(), "grp_6_r1");
        assert_eq!(items[1].title.as_str(), "Explored 2 items");

        app.active_rt_mut().expanded_tool_groups.insert("grp_4_c1".into());
        let expanded_items = build_transcript_items(&app);
        assert!(expanded_items[0].expanded);
    }

    #[test]
    fn prepends_diff_comments_to_prompt_and_renders_table_rows() {
        let prompt = format_prompt_with_diff_comments(
            "Fix this",
            &[("main.rs:12 | +foo()".into(), "Use bar() instead".into())],
        );
        assert!(prompt.starts_with("Inline diff review comments:\n- main.rs:12 | +foo(): Use bar() instead\n\nFix this"));

        let mut app = test_app();
        app.active_rt_mut().blocks.push(TranscriptBlock {
            id: "m_tbl".into(),
            kind: 3,
            title: String::new(),
            subtitle: String::new(),
            file_path: String::new(),
            body: "| Col A | Col B |\n| --- | --- |\n| 1 | 2 |".into(),
            expanded: true,
            running: false,
            failed: false,
            diff_added: 0,
            diff_removed: 0,
            turn_id: 1,
        });
        let items = build_transcript_items(&app);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].table_rows.row_count(), 2);
    }

    #[test]
    fn supports_twelve_parallel_sessions_across_projects_and_migrates_keys_safely() {
        let mut app = test_app();
        app.store.sessions.clear();
        app.runtimes.clear();
        app.open_tab_ids.clear();

        let mut seq = 0u64;
        for i in 0..12 {
            let proj = format!("C:\\proj\\app_{i}");
            let idx = app.store.create_in_workspace_protected(&proj, &app.protected_session_ids());
            let sid = app.store.sessions[idx].id.clone();
            let mut rt = SessionRuntime::new(sid.clone(), PathBuf::from(&proj), false);
            rt.turns.active = true;
            rt.turn_started_at = Some(Instant::now());
            rt.config.current_model = if i % 2 == 0 {
                "opencode/beam-free".to_string()
            } else {
                "opencode/gpt-5-nano".to_string()
            };
            apply_stream_update_rt(
                &mut rt,
                &mut seq,
                StreamUpdate::AgentMessageChunk(format!("Parallel chunk from project {i}")),
            );
            app.runtimes.insert(sid.clone(), rt);
            app.ensure_tab_open(&sid);
        }

        // All 12 tabs stay open and active simultaneously (exceeding the old 8-tab cap)
        assert_eq!(app.open_tab_ids.len(), 12);
        app.active = 11;
        app.active_key = app.store.sessions[11].id.clone();

        // Sidebar and tab rows report `running == true` for all 12 chats even when unfocused
        let tabs = app.tab_rows();
        assert_eq!(tabs.len(), 12);
        assert!(tabs.iter().all(|t| t.running));
        assert_eq!(tabs.iter().filter(|t| t.active).count(), 1);

        let rows = app.rows();
        assert_eq!(rows.len(), 12);
        assert!(rows.iter().all(|r| r.running));

        // Background stream updates route strictly into the owning session's runtime
        let bg_id = app.store.sessions[2].id.clone();
        apply_stream_update_rt(
            app.runtime_mut(&bg_id).expect("bg runtime"),
            &mut seq,
            StreamUpdate::AgentMessageChunk(" · still streaming".into()),
        );
        assert_eq!(
            app.runtime(&bg_id).unwrap().blocks[0].body,
            "Parallel chunk from project 2 · still streaming"
        );
        assert_eq!(
            app.active_rt().blocks[0].body,
            "Parallel chunk from project 11"
        );

        // Atomic migration upgrades a local background key to its remote `ses_...` ID
        // while keeping its live transcript, model, project cwd, and active foreground focus intact
        app.migrate_session_key(&bg_id, "ses_remote_2", "C:\\proj\\app_2");
        assert!(app.runtime("ses_remote_2").is_some());
        assert!(app.runtime(&bg_id).is_none());
        assert!(app.open_tab_ids.iter().any(|id| id == "ses_remote_2"));
        assert!(!app.open_tab_ids.iter().any(|id| id == &bg_id));
        assert_eq!(app.active, 11);
        assert_eq!(app.active_key, app.store.sessions[11].id);
        assert!(app.is_session_running("ses_remote_2"));

        // Eviction in `ensure_tab_open` never drops running tabs even beyond 24 tabs
        for i in 12..26 {
            let sid = format!("idle_{i}");
            app.open_tab_ids.push(sid.clone());
        }
        app.ensure_tab_open("ses_extra");
        assert!(app.open_tab_ids.iter().any(|id| id == "ses_remote_2"));
    }

    #[test]
    fn hides_internal_engine_brand_from_ui_strings_and_models() {
        assert_eq!(short_model_display("opencode/beam-free"), "beam-free");
        assert_eq!(short_model_display("opencode"), "Built-in");
        assert_eq!(
            short_model_display("OpenCode Beam Free"),
            "Wiggle Engine Beam Free"
        );
        assert_eq!(
            scrub_engine_brand_for_ui("OpenCode ACP error from OPENCODE worker"),
            "Wiggle Engine ACP error from Wiggle Engine worker"
        );
        assert_eq!(
            scrub_engine_brand_for_ui("✓ clean UTF-8 · opencode check"),
            "✓ clean UTF-8 · Wiggle Engine check"
        );
        assert!(scrub_engine_brand_for_ui("subscribe to OpenCode Go").contains("connected provider"));
    }

    #[test]
    fn enriched_prompt_sends_only_user_prompt() {
        let mut app = test_app();
        app.branch = "main".to_string();
        app.repo_instructions_file = "WIGGLE.md".to_string();
        app.repo_instructions_text = "Always run cargo clippy.".to_string();
        app.skills.push(core::opencode_info::SkillInfo {
            name: "browser-qa".to_string(),
            scope: "Bundled".to_string(),
            description: "Inspect localhost web pages and console errors.".to_string(),
            path: "bundled-skills/browser-qa/SKILL.md".to_string(),
            prompt_body: String::new(),
        });

        let out = build_enriched_engine_prompt(
            &app,
            "http://localhost:3000",
            "Check localhost in browser for console errors",
            &[],
        );
        assert!(!out.contains("<wiggle_context"));
        assert!(!out.contains("<workspace_instructions"));
        assert!(!out.contains("<matched_skills"));
        assert!(!out.contains("<recalled_memory"));
        assert!(!out.contains("<workbench"));
        assert!(out.contains("Check localhost in browser for console errors"));
    }

    #[test]
    fn sync_boot_state_tracks_engine_skills_mcp_and_workspace() {
        let ui = AppWindow::new().expect("AppWindow");
        let mut app = test_app();
        app.boot_engine_connected = false;
        app.boot_engine_ready = false;
        app.boot_env_ready = false;
        app.boot_git_ready = false;
        app.boot_changes_ready = false;
        app.boot_completed = false;
        sync_boot_state(&ui, &mut app);
        assert!(!ui.get_boot_ready());
        assert_eq!(ui.get_boot_progress(), 12);

        app.boot_engine_connected = true;
        app.boot_env_ready = true;
        sync_boot_state(&ui, &mut app);
        assert!(!ui.get_boot_ready());
        assert!(ui.get_boot_env_ready());
        assert!(!ui.get_boot_engine_ready());
        assert_eq!(ui.get_boot_progress(), 62);

        app.boot_engine_ready = true;
        app.boot_git_ready = true;
        app.boot_changes_ready = true;
        sync_boot_state(&ui, &mut app);
        assert!(ui.get_boot_ready());
        assert!(ui.get_boot_engine_ready());
        assert!(ui.get_boot_workspace_ready());
        assert_eq!(ui.get_boot_progress(), 100);
        assert!(ui.get_boot_stage_label().as_str().contains("workspace ready"));
    }

    #[test]
    fn chat_mode_skips_heavy_workspace_boilerplate_and_decouples_aux_open() {
        let ui = AppWindow::new().expect("AppWindow");
        let mut app = test_app();
        app.code_chat_mode = 1;
        app.aux_open = true; // Manually opened panel in Chat mode must not flip code_chat_mode back to 0!
        refresh(&ui, &app);
        assert!(ui.get_aux_open());
        assert_eq!(ui.get_code_chat_mode(), 1);

        app.branch = "main".to_string();
        app.repo_instructions_file = "WIGGLE.md".to_string();
        app.repo_instructions_text = "Always run cargo clippy.".to_string();
        let out = build_enriched_engine_prompt(
            &app,
            "http://localhost:3000",
            "Check @src/main.rs and explain the flow",
            &[],
        );
        assert!(!out.contains("<workspace_instructions"));
        assert!(!out.contains("<workbench"));
        assert!(out.contains("@src/main.rs"));

        // Chat mode exposes Kilo free models and Code mode excludes "chat" from modes
        let chat_models = filtered_models(&app);
        assert!(chat_models.iter().any(|m| m.value.as_str() == "kilo-auto/free"));

        app.code_chat_mode = 0;
        app.active_rt_mut().config.modes = vec![
            ConfigOptionItem {
                value: "build".into(),
                name: "Build".into(),
                description: "Execute tools".into(),
            },
            ConfigOptionItem {
                value: "plan".into(),
                name: "Plan".into(),
                description: "Read-only planning".into(),
            },
            ConfigOptionItem {
                value: "chat".into(),
                name: "Chat".into(),
                description: "Chat agent".into(),
            },
        ];
        sync_config_to_ui(&ui, &app);
        let code_modes = ui.get_modes();
        assert!(!code_modes.iter().any(|m| m.value.as_str() == "chat"));
        assert!(code_modes.iter().any(|m| m.value.as_str() == "build"));
        assert!(code_modes.iter().any(|m| m.value.as_str() == "plan"));
        assert!(code_modes.iter().any(|m| m.value.as_str() == "persistent"));
    }

    #[test]
    fn fast_chat_runtime_guards_history_prompts_prefixes_efforts_and_context() {
        let ui = AppWindow::new().expect("AppWindow");
        let mut app = test_app();

        // 1. Both opencode/ and kilo/ prefixes are stripped case-insensitively.
        assert_eq!(strip_known_provider_prefix("OpenCode/beam-free"), "beam-free");
        assert_eq!(strip_known_provider_prefix("Kilo/kilo-auto/free"), "kilo-auto/free");
        assert_eq!(short_model_display("kilo/kilo-auto/free"), "free");
        assert_eq!(short_model_display("Kilo/nvidia/nemotron-3.5-lightning:free"), "nemotron-3.5-lightning:free");

        // 2. Chat mode gates dev-only slash commands (/review, /persistent).
        app.code_chat_mode = 1;
        let chat_cmds = build_slash_commands(&app, "");
        assert!(!chat_cmds.iter().any(|c| c.value.as_str() == "review"));
        assert!(!chat_cmds.iter().any(|c| c.value.as_str() == "persistent"));
        assert!(chat_cmds.iter().any(|c| c.value.as_str() == "compact"));
        assert!(chat_cmds.iter().any(|c| c.value.as_str() == "clear"));

        // 3. Chat mode skips <recalled_memory> + workspace boilerplate, while preserving <user_terminal_commands>.
        app.repo_instructions_file = "WIGGLE.md".to_string();
        app.repo_instructions_text = "Repo rule should not leak in chat.".to_string();
        app.branch = "main".to_string();
        app.active_rt_mut()
            .pending_bash_commands
            .push(("git status -s".to_string(), "M src/main.rs".to_string()));
        let chat_prompt = build_enriched_engine_prompt(&app, "", "Explain this diff", &[]);
        assert!(!chat_prompt.contains("<wiggle_context"));
        assert!(!chat_prompt.contains("<recalled_memory"));
        assert!(!chat_prompt.contains("<workspace_instructions"));
        assert!(!chat_prompt.contains("<user_terminal_commands>"));
        assert!(chat_prompt.contains("Explain this diff"));

        // 4. sync_config_to_ui exposes clean Chat efforts & effort_label for openrouter/free & kilo-auto/free.
        app.chat_model = "kilo-auto/free".to_string();
        app.chat_effort = "instant".to_string();
        app.settings.chat_model = "kilo-auto/free".to_string();
        app.settings.chat_effort = "instant".to_string();
        app.active_rt_mut().config.current_model = "kilo-auto/free".to_string();
        app.active_rt_mut().config.current_effort = "instant".to_string();
        sync_config_to_ui(&ui, &app);
        assert_eq!(ui.get_effort_label().as_str(), "Instant");
        let efforts = ui.get_efforts();
        let effort_labels: Vec<String> = efforts.iter().map(|e| e.label.to_string()).collect();
        assert_eq!(effort_labels, vec!["Instant", "Balanced", "High", "Max"]);

        app.chat_model = "openrouter/free".to_string();
        sync_config_to_ui(&ui, &app);
        assert_eq!(ui.get_efforts().row_count(), 4);

        // 5. context_usage_stats_rt resolves Kilo free model windows via context_window_for_model.
        let mut fc_rt = SessionRuntime::new("fc_ctx".into(), PathBuf::new(), false);
        fc_rt.last_turn_tokens = 128_000;
        let (_, cap_kilo_auto, pct_kilo_auto) =
            context_usage_stats_rt(&fc_rt, "kilo-auto/free", &app.kilo_free_models);
        assert_eq!(cap_kilo_auto, 256_000);
        assert_eq!(pct_kilo_auto, 50);

        let (_, cap_or_free, _) =
            context_usage_stats_rt(&fc_rt, "openrouter/free", &app.kilo_free_models);
        assert_eq!(cap_or_free, 200_000);

        // 6. migrate_session_key refuses to flip an active Fast Chat session onto ACP is_opencode.
        app.code_chat_mode = 1;
        app.chat_model = "kilo-auto/free".to_string();
        app.settings.chat_model = "kilo-auto/free".to_string();
        let idx = app
            .store
            .create_in_workspace_protected("C:\\ws", &HashSet::new());
        let fc_id = app.store.sessions[idx].id.clone();
        app.store.sessions[idx].workspace_mode = "chat".to_string();
        app.store.sessions[idx].is_opencode = false;
        app.active = idx;
        app.active_key = fc_id.clone();
        app.ensure_runtime_for_session(idx);
        app.migrate_session_key(&fc_id, "ses_acp_should_not_hijack", "C:\\ws");
        assert_eq!(app.store.sessions[idx].id, fc_id);
        assert!(!app.store.sessions[idx].is_opencode);
        assert!(app.runtime(&fc_id).is_some());
        assert!(app.runtime("ses_acp_should_not_hijack").is_none());

        // 7. drop_last_user_turns_from_history respects <compacted_context> when reverting/editing.
        use engine::fast_chat::SavedChatMessage;
        let mut hist = vec![
            SavedChatMessage::user("<compacted_context>\nPrior summary\n</compacted_context>"),
            SavedChatMessage::user("Turn 1"),
            SavedChatMessage::assistant("Answer 1"),
            SavedChatMessage::user("Turn 2"),
            SavedChatMessage::assistant("Answer 2"),
        ];
        drop_last_user_turns_from_history(&mut hist, 1);
        assert_eq!(hist.len(), 3);
        assert!(hist[0].content.starts_with("<compacted_context>"));
        assert_eq!(hist[2].content, "Answer 1");
    }

    #[test]
    fn chat_permission_gate_blocks_mutating_and_allows_read_only() {
        for (kind, title) in [
            ("read", "Read README.md"),
            ("list", "List workspace files"),
            ("search", "Search workspace files"),
            ("edit", "Edit main.rs"),
            ("write", "Write notes.txt"),
            ("execute", "Run cargo build"),
            ("bash", "rm -rf tmp"),
            ("delete", "Delete foo.rs"),
            ("move", "Move a.rs to b.rs"),
            ("other", "Unknown tool"),
            ("fetch", "Run bash command"),
        ] {
            assert!(
                is_chat_permission_blocked(kind, title),
                "expected ({kind}, {title}) to be blocked in chat mode"
            );
        }
        for (kind, title) in [
            ("fetch", "Fetch public docs"),
            ("webfetch", "Fetch https://example.com/README.md"),
            ("websearch", "reddit thread on rust async"),
            ("think", "Thinking"),
            ("artifact", "Interactive chart"),
            ("followups", "Follow-ups"),
        ] {
            assert!(
                !is_chat_permission_blocked(kind, title),
                "expected ({kind}, {title}) to be allowed in chat mode"
            );
        }
    }

    #[test]
    fn parses_real_web_sources_and_skips_ddg() {
        let out = "Web search results for 'rust':\n\n1. The Rust Book\n   https://doc.rust-lang.org/book/\n\n2. DDG\n   https://duckduckgo.com/?q=rust\n";
        let srcs = parse_web_sources_from_tool_update(
            out,
            &[
                "https://doc.rust-lang.org/book/".to_string(),
                "https://www.rust-lang.org/".to_string(),
            ],
        );
        let urls: Vec<&str> = srcs.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(urls, vec!["https://doc.rust-lang.org/book/", "https://www.rust-lang.org/"]);
        assert_eq!(srcs[0].title, "The Rust Book");
    }

    #[test]
    fn chat_mode_does_not_hijack_normal_prompts_to_acp() {
        assert!(!chat_prompt_needs_acp_mcp("how do I open in browser pane?", &[]));
        assert!(!chat_prompt_needs_acp_mcp("explain terminal pane shortcuts", &[]));
        assert!(chat_prompt_needs_acp_mcp(
            "fix this",
            &[("src/main.rs:10".to_string(), "check".to_string())]
        ));
    }
}
