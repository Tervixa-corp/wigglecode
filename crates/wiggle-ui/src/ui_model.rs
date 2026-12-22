//! JSON-serializable state bridge and callback registry replacing the Slint runtime.
//!
//! Preserves the exact `AppWindow`, `ModelRc`, `VecModel`, `SharedString`, `Weak`,
//! and row struct surface consumed by `main.rs`, `wiring.rs`, and `transcript.rs`,
//! while pushing incremental diffs to the Edge WebView2 frontend via JSON IPC.

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::{Rc, Weak as StdWeak};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Core compatibility primitives (replacing Slint runtime types)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SharedString(pub String);

impl SharedString {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for SharedString {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<str> for SharedString {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SharedString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for SharedString {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl From<String> for SharedString {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<&String> for SharedString {
    fn from(s: &String) -> Self {
        Self(s.clone())
    }
}

impl From<Box<str>> for SharedString {
    fn from(s: Box<str>) -> Self {
        Self(s.into_string())
    }
}

impl From<SharedString> for String {
    fn from(s: SharedString) -> Self {
        s.0
    }
}

impl PartialEq<str> for SharedString {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for SharedString {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for SharedString {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn from_argb_u8(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn from_rgb_u8(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn red(self) -> u8 {
        self.r
    }

    pub const fn green(self) -> u8 {
        self.g
    }

    pub const fn blue(self) -> u8 {
        self.b
    }

    pub const fn alpha(self) -> u8 {
        self.a
    }

    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({},{},{},{:.3})",
                self.r,
                self.g,
                self.b,
                self.a as f32 / 255.0
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    SolidColor(Color),
}

impl Default for Brush {
    fn default() -> Self {
        Self::SolidColor(Color::from_rgb_u8(15, 15, 15))
    }
}

impl Serialize for Brush {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Brush::SolidColor(c) => serializer.serialize_str(&c.to_css()),
        }
    }
}

impl<'de> Deserialize<'de> for Brush {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        let hex = s.trim().trim_start_matches('#');
        if hex.len() >= 6 && hex.is_char_boundary(2) && hex.is_char_boundary(4) && hex.is_char_boundary(6) {
            let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(15);
            let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(15);
            let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(15);
            return Ok(Brush::SolidColor(Color::from_rgb_u8(r, g, b)));
        }
        Ok(Brush::default())
    }
}

pub trait Model {
    type Data;
    fn row_count(&self) -> usize;
    fn row_data(&self, row: usize) -> Option<Self::Data>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VecModel<T>(Vec<T>);

impl<T> VecModel<T> {
    pub fn from(items: Vec<T>) -> Self {
        Self(items)
    }

    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
}

impl<T: Clone> Model for VecModel<T> {
    type Data = T;
    fn row_count(&self) -> usize {
        self.0.len()
    }
    fn row_data(&self, row: usize) -> Option<Self::Data> {
        self.0.get(row).cloned()
    }
}

#[derive(Clone, Debug)]
pub struct ModelRc<T>(Rc<Vec<T>>);

impl<T> Default for ModelRc<T> {
    fn default() -> Self {
        Self(Rc::new(Vec::new()))
    }
}

impl<T: PartialEq> PartialEq for ModelRc<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<T> ModelRc<T> {
    pub fn new(model: VecModel<T>) -> Self {
        Self(Rc::new(model.0))
    }

    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<T: Clone> ModelRc<T> {
    pub fn iter(&self) -> std::vec::IntoIter<T> {
        (*self.0).clone().into_iter()
    }
}

impl<T: Clone> Model for ModelRc<T> {
    type Data = T;
    fn row_count(&self) -> usize {
        self.0.len()
    }
    fn row_data(&self, row: usize) -> Option<Self::Data> {
        self.0.get(row).cloned()
    }
}

impl<T: Serialize> Serialize for ModelRc<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for ModelRc<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = Vec::<T>::deserialize(deserializer)?;
        Ok(Self(Rc::new(v)))
    }
}

pub trait ComponentHandle: Sized {
    fn as_weak(&self) -> Weak<Self>;
    fn show(&self) -> Result<(), String> {
        Ok(())
    }
}

pub struct Weak<T>(
    StdWeak<RefCell<UiInner>>,
    std::marker::PhantomData<fn() -> T>,
);

impl<T> Clone for Weak<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), std::marker::PhantomData)
    }
}

impl<T> Default for Weak<T> {
    fn default() -> Self {
        Self(StdWeak::new(), std::marker::PhantomData)
    }
}

impl Weak<AppWindow> {
    pub fn upgrade(&self) -> Option<AppWindow> {
        self.0.upgrade().map(|inner| AppWindow { inner })
    }
}

pub mod slint {
    pub use super::{Brush, Color, ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
}

// ---------------------------------------------------------------------------
// Data structs matching `ui/theme.slint` & frontend JSON contract
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionItem {
    pub id: i32,
    pub name: SharedString,
    pub meta: SharedString,
    pub header: SharedString,
    pub cwd: SharedString,
    pub project: SharedString,
    pub active: bool,
    pub running: bool,
    pub has_branch: bool,
    pub unread: bool,
    pub pinned: bool,
    #[serde(default)]
    pub workspace_mode: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGroup {
    pub path: SharedString,
    pub name: SharedString,
    pub expanded: bool,
    pub active: bool,
    pub count: i32,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabItem {
    pub session_id: i32,
    pub title: SharedString,
    pub active: bool,
    pub running: bool,
    pub failed: bool,
    pub has_branch: bool,
    pub unread: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RightTabItem {
    pub id: i32,
    pub label: SharedString,
    pub active: bool,
    pub badge: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLine {
    pub role: i32,
    pub text: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLineRow {
    pub kind: i32,
    pub line_num: i32,
    pub text: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRowItem {
    pub header: bool,
    pub cells: ModelRc<SharedString>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineSpanItem {
    pub kind: i32,
    pub text: SharedString,
    pub url: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptItem {
    pub id: SharedString,
    pub kind: i32,
    pub title: SharedString,
    pub subtitle: SharedString,
    pub file_path: SharedString,
    pub body: SharedString,
    pub inline_spans: ModelRc<InlineSpanItem>,
    pub code_lang: SharedString,
    pub code_body: SharedString,
    pub diff_lines: ModelRc<DiffLineRow>,
    pub table_rows: ModelRc<TableRowItem>,
    pub is_heading: bool,
    pub heading_level: i32,
    pub lead_code: SharedString,
    pub link_url: SharedString,
    pub expanded: bool,
    pub running: bool,
    pub failed: bool,
    pub diff_added: i32,
    pub diff_removed: i32,
    pub group_count: i32,
    pub feedback: i32,
    pub turn_id: i32,
    pub hidden_by_turn: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub name: SharedString,
    pub rel_path: SharedString,
    pub meta: SharedString,
    pub folder: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionItem {
    pub value: SharedString,
    pub label: SharedString,
    pub description: SharedString,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFileRow {
    pub path: SharedString,
    pub dir: SharedString,
    pub name: SharedString,
    pub ext: SharedString,
    pub status: SharedString,
    pub staged: bool,
    pub added: i32,
    pub removed: i32,
    pub diff: SharedString,
    pub expanded: bool,
    pub diff_lines: ModelRc<DiffLineRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEntryRow {
    pub command: SharedString,
    pub output: SharedString,
    pub status: SharedString,
    pub running: bool,
    pub failed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSiteRow {
    pub label: SharedString,
    pub url: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRow {
    pub name: SharedString,
    pub account: SharedString,
    pub status: SharedString,
    pub stored: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRow {
    pub name: SharedString,
    pub transport: SharedString,
    pub target: SharedString,
    pub status: SharedString,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRow {
    pub name: SharedString,
    pub scope: SharedString,
    pub description: SharedString,
    pub path: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteCard {
    pub id: SharedString,
    pub label: SharedString,
    pub description: SharedString,
    pub is_light: bool,
    pub swatch_bg: Brush,
    pub swatch_panel: Brush,
    pub swatch_accent: Brush,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoRow {
    pub content: SharedString,
    pub status: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueRow {
    pub index: i32,
    pub text: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDay {
    pub label: SharedString,
    pub count: i32,
    pub active: bool,
    pub today: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowupChip {
    pub label: SharedString,
    pub prompt: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRow {
    pub path: SharedString,
    pub name: SharedString,
    pub branch: SharedString,
    pub is_main: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationRow {
    pub id: SharedString,
    pub title: SharedString,
    pub detail: SharedString,
    pub kind: SharedString,
    pub time: SharedString,
    pub unread: bool,
}

// ---------------------------------------------------------------------------
// Complete UI Snapshot pushed to Edge WebView2
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSnapshot {
    pub focused_control: SharedString,
    pub focus_seq: i32,
    pub sessions: ModelRc<SessionItem>,
    pub archived_sessions: ModelRc<SessionItem>,
    pub projects: ModelRc<ProjectGroup>,
    pub open_tabs: ModelRc<TabItem>,
    pub right_tabs: ModelRc<RightTabItem>,
    pub files: ModelRc<TreeNode>,
    pub query: SharedString,
    pub active_name: SharedString,
    pub workspace: SharedString,
    pub workspace_full: SharedString,
    pub branch: SharedString,
    pub model_label: SharedString,
    pub effort_label: SharedString,
    pub mode_id: SharedString,
    pub status: SharedString,
    pub engine_info: SharedString,
    pub tokens_label: SharedString,
    pub elapsed_label: SharedString,
    pub is_busy: bool,
    pub notice: SharedString,
    pub notice_is_error: bool,
    pub is_maximized: bool,
    pub layout_mode: i32,
    pub session_count: i32,
    pub renaming_id: i32,
    pub composer: SharedString,
    pub transcript: ModelRc<ChatLine>,
    pub items: ModelRc<TranscriptItem>,
    pub models: ModelRc<OptionItem>,
    pub efforts: ModelRc<OptionItem>,
    pub model_efforts_json: SharedString,
    pub chat_artifacts_json: SharedString,
    pub chat_sources_json: SharedString,
    pub active_artifact_id: SharedString,
    pub modes: ModelRc<OptionItem>,
    pub slash_commands: ModelRc<OptionItem>,
    pub mention_files: ModelRc<OptionItem>,
    pub attachments: ModelRc<OptionItem>,
    pub attachment_preview_open: bool,
    pub attachment_preview_title: SharedString,
    pub attachment_preview_meta: SharedString,
    pub attachment_preview_body: SharedString,
    pub palettes: ModelRc<OptionItem>,
    pub git_branches: ModelRc<OptionItem>,
    pub recent_projects: ModelRc<OptionItem>,
    pub model_query: SharedString,
    pub active_palette: SharedString,
    pub current_rel_dir: SharedString,
    pub selected_file_path: SharedString,
    pub selected_file_preview: SharedString,
    pub changed_files: ModelRc<ChangedFileRow>,
    pub selected_diff_path: SharedString,
    pub selected_diff_lines: ModelRc<DiffLineRow>,
    pub selected_diff_text: SharedString,
    pub terminal_entries: ModelRc<TerminalEntryRow>,
    pub preview_sites: ModelRc<PreviewSiteRow>,
    pub providers: ModelRc<ProviderRow>,
    pub mcp_servers: ModelRc<McpRow>,
    pub skills: ModelRc<SkillRow>,
    pub palette_cards: ModelRc<PaletteCard>,
    pub todos: ModelRc<TodoRow>,
    pub queue_items: ModelRc<QueueRow>,
    pub week_days: ModelRc<ActivityDay>,
    pub followups: ModelRc<FollowupChip>,
    pub usage_remaining: i32,
    pub usage_tip: SharedString,
    pub usage_used: i32,
    pub usage_limit: i32,
    pub total_sessions_db: i32,
    pub streak_days: i32,
    pub total_adds: i32,
    pub total_dels: i32,
    pub finished_runs: i32,
    pub context_percent: i32,
    pub context_summary: SharedString,
    pub active_provider: SharedString,
    pub last_error: SharedString,
    pub is_dictating: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub slash_menu_open: bool,
    pub mention_menu_open: bool,
    pub model_picker_open: bool,
    pub right_tab: i32,
    pub sidebar_open: bool,
    pub aux_open: bool,
    pub code_chat_mode: i32,
    pub free_only: bool,
    pub approval_mode: SharedString,
    pub auto_compact: bool,
    pub auto_compact_threshold: i32,
    pub persistent_max_hours: i32,
    pub persistent_keep_awake: bool,
    pub show_splash_screen: bool,
    pub persistent_active: bool,
    pub persistent_status: SharedString,
    pub persistent_phase: SharedString,
    pub persistent_cycle: i32,
    pub persistent_elapsed_label: SharedString,
    pub persistent_horizon_label: SharedString,
    pub persistent_summary: SharedString,
    pub persistent_next_focus: SharedString,
    pub persistent_score: i32,
    pub persistent_resume_available: bool,
    pub daily_hours_label: SharedString,
    pub session_timer_label: SharedString,
    pub session_paused: bool,
    pub session_stopped_banner: bool,
    pub is_light: bool,
    pub is_compact: bool,
    pub is_high_contrast: bool,
    pub settings_open: bool,
    pub settings_section: i32,
    pub project_picker_open: bool,
    pub has_active_project: bool,
    pub new_project_open: bool,
    pub new_project_name: SharedString,
    pub delete_confirm_open: bool,
    pub delete_confirm_kind: SharedString,
    pub delete_confirm_target: SharedString,
    pub new_project_folder: SharedString,
    pub new_project_tab: i32,
    pub new_project_template: SharedString,
    pub help_modal_open: bool,
    pub search_focus_tick: i32,
    pub composer_focus_tick: i32,
    pub overlay_close_tick: i32,
    pub file_filter: SharedString,
    pub changes_filter: SharedString,
    pub new_file_open: bool,
    pub new_file_name: SharedString,
    pub shell_input: SharedString,
    pub shell_cwd: SharedString,
    pub shell_running: bool,
    pub settings_feedback: SharedString,
    pub api_provider_id: SharedString,
    #[serde(skip_serializing)]
    pub api_key_value: SharedString,
    pub new_mcp_name: SharedString,
    pub new_mcp_url: SharedString,
    pub new_mcp_transport: SharedString,
    pub new_skill_name: SharedString,
    pub new_skill_desc: SharedString,
    pub new_skill_body: SharedString,
    pub permission_pending: bool,
    pub permission_text: SharedString,
    pub permission_detail: SharedString,
    pub permission_diff: SharedString,
    pub permission_has_always: bool,
    pub permission_kind: SharedString,
    pub permission_options: ModelRc<OptionItem>,
    pub diff_comments: ModelRc<OptionItem>,
    pub diff_comment_target: SharedString,
    pub diff_comment_draft: SharedString,
    pub diff_split_view: bool,
    pub git_worktrees: ModelRc<WorktreeRow>,
    pub notifications: ModelRc<NotificationRow>,
    pub unread_count: i32,
    pub turn_completion_badge: bool,
    pub desktop_notifications: bool,
    pub git_author: SharedString,
    pub engine_bin_path: SharedString,
    pub app_version: SharedString,
    pub stderr_log: SharedString,
    pub supports_steering: bool,
    pub repo_instructions_file: SharedString,
    pub repo_instructions_preview: SharedString,
    pub is_worktree: bool,
    pub pty_output: SharedString,
    pub pty_running: bool,
    pub usage_cost_label: SharedString,
    pub settings_query: SharedString,
    pub browser_url: SharedString,
    pub npx_available: bool,
    pub boot_ready: bool,
    pub boot_engine_ready: bool,
    pub boot_env_ready: bool,
    pub boot_workspace_ready: bool,
    pub boot_stage_label: SharedString,
    pub boot_progress: i32,
    pub update_modal_open: bool,
    pub update_status: SharedString,
    pub update_version: SharedString,
    pub update_notes: SharedString,
    pub update_progress: i32,
    pub update_size_label: SharedString,
    pub update_error: SharedString,
    pub update_release_url: SharedString,
    pub update_asset_name: SharedString,
    pub update_auto_install: bool,
    pub update_countdown: i32,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            focused_control: SharedString::default(),
            focus_seq: 0,
            sessions: ModelRc::default(),
            archived_sessions: ModelRc::default(),
            projects: ModelRc::default(),
            open_tabs: ModelRc::default(),
            right_tabs: ModelRc::default(),
            files: ModelRc::default(),
            query: SharedString::default(),
            active_name: "New chat".into(),
            workspace: "workspace".into(),
            workspace_full: SharedString::default(),
            branch: "main".into(),
            model_label: "beam-free".into(),
            effort_label: "Default".into(),
            mode_id: "build".into(),
            status: "Ready".into(),
            engine_info: "Wiggle ACP".into(),
            tokens_label: SharedString::default(),
            elapsed_label: SharedString::default(),
            is_busy: false,
            notice: SharedString::default(),
            notice_is_error: false,
            is_maximized: false,
            layout_mode: 0,
            session_count: 0,
            renaming_id: -1,
            composer: SharedString::default(),
            transcript: ModelRc::default(),
            items: ModelRc::default(),
            models: ModelRc::default(),
            efforts: ModelRc::default(),
            model_efforts_json: "{}".into(),
            chat_artifacts_json: "[]".into(),
            chat_sources_json: "[]".into(),
            active_artifact_id: SharedString::default(),
            modes: ModelRc::default(),
            slash_commands: ModelRc::default(),
            mention_files: ModelRc::default(),
            attachments: ModelRc::default(),
            attachment_preview_open: false,
            attachment_preview_title: SharedString::default(),
            attachment_preview_meta: SharedString::default(),
            attachment_preview_body: SharedString::default(),
            palettes: ModelRc::default(),
            git_branches: ModelRc::default(),
            recent_projects: ModelRc::default(),
            model_query: SharedString::default(),
            active_palette: "wiggle".into(),
            current_rel_dir: SharedString::default(),
            selected_file_path: SharedString::default(),
            selected_file_preview: SharedString::default(),
            changed_files: ModelRc::default(),
            selected_diff_path: SharedString::default(),
            selected_diff_lines: ModelRc::default(),
            selected_diff_text: SharedString::default(),
            terminal_entries: ModelRc::default(),
            preview_sites: ModelRc::default(),
            providers: ModelRc::default(),
            mcp_servers: ModelRc::default(),
            skills: ModelRc::default(),
            palette_cards: ModelRc::default(),
            todos: ModelRc::default(),
            queue_items: ModelRc::default(),
            week_days: ModelRc::default(),
            followups: ModelRc::default(),
            usage_remaining: -1,
            usage_tip: "Engine connected".into(),
            usage_used: 0,
            usage_limit: 200,
            total_sessions_db: 0,
            streak_days: 0,
            total_adds: 0,
            total_dels: 0,
            finished_runs: 0,
            context_percent: 0,
            context_summary: "Context budget ready".into(),
            active_provider: SharedString::default(),
            last_error: SharedString::default(),
            is_dictating: false,
            can_go_back: false,
            can_go_forward: false,
            slash_menu_open: false,
            mention_menu_open: false,
            model_picker_open: false,
            right_tab: 6,
            sidebar_open: true,
            aux_open: true,
            code_chat_mode: 0,
            free_only: false,
            approval_mode: "suggest".into(),
            auto_compact: true,
            auto_compact_threshold: 80,
            persistent_max_hours: 48,
            persistent_keep_awake: true,
            show_splash_screen: true,
            persistent_active: false,
            persistent_status: "idle".into(),
            persistent_phase: "".into(),
            persistent_cycle: 0,
            persistent_elapsed_label: "".into(),
            persistent_horizon_label: "48h".into(),
            persistent_summary: "".into(),
            persistent_next_focus: "".into(),
            persistent_score: 0,
            persistent_resume_available: false,
            daily_hours_label: "0:00".into(),
            session_timer_label: "Ready".into(),
            session_paused: false,
            session_stopped_banner: false,
            is_light: false,
            is_compact: false,
            is_high_contrast: false,
            settings_open: false,
            settings_section: 0,
            project_picker_open: false,
            has_active_project: false,
            new_project_open: false,
            new_project_name: SharedString::default(),
            delete_confirm_open: false,
            delete_confirm_kind: SharedString::default(),
            delete_confirm_target: SharedString::default(),
            new_project_folder: SharedString::default(),
            new_project_tab: 0,
            new_project_template: SharedString::from("web"),
            help_modal_open: false,
            search_focus_tick: 0,
            composer_focus_tick: 0,
            overlay_close_tick: 0,
            file_filter: SharedString::default(),
            changes_filter: SharedString::default(),
            new_file_open: false,
            new_file_name: SharedString::default(),
            shell_input: SharedString::default(),
            shell_cwd: SharedString::default(),
            shell_running: false,
            settings_feedback: SharedString::default(),
            api_provider_id: "openai".into(),
            api_key_value: SharedString::default(),
            new_mcp_name: SharedString::default(),
            new_mcp_url: SharedString::default(),
            new_mcp_transport: "remote".into(),
            new_skill_name: SharedString::default(),
            new_skill_desc: SharedString::default(),
            new_skill_body: SharedString::default(),
            permission_pending: false,
            permission_text: SharedString::default(),
            permission_detail: SharedString::default(),
            permission_diff: SharedString::default(),
            permission_has_always: false,
            permission_kind: "other".into(),
            permission_options: ModelRc::default(),
            diff_comments: ModelRc::default(),
            diff_comment_target: SharedString::default(),
            diff_comment_draft: SharedString::default(),
            diff_split_view: false,
            git_worktrees: ModelRc::default(),
            notifications: ModelRc::default(),
            unread_count: 0,
            turn_completion_badge: true,
            desktop_notifications: false,
            git_author: SharedString::default(),
            engine_bin_path: SharedString::default(),
            app_version: SharedString::default(),
            stderr_log: SharedString::default(),
            supports_steering: false,
            repo_instructions_file: "WIGGLE.md".into(),
            repo_instructions_preview: SharedString::default(),
            is_worktree: false,
            pty_output: SharedString::default(),
            pty_running: false,
            usage_cost_label: SharedString::default(),
            settings_query: SharedString::default(),
            browser_url: SharedString::default(),
            npx_available: false,
            boot_ready: false,
            boot_engine_ready: false,
            boot_env_ready: false,
            boot_workspace_ready: false,
            boot_stage_label: "starting wiggle engine · loading skills & mcp".into(),
            boot_progress: 12,
            update_modal_open: false,
            update_status: "idle".into(),
            update_version: SharedString::default(),
            update_notes: SharedString::default(),
            update_progress: 0,
            update_size_label: SharedString::default(),
            update_error: SharedString::default(),
            update_release_url: SharedString::default(),
            update_asset_name: SharedString::default(),
            update_auto_install: false,
            update_countdown: 0,
        }
    }
}

type Cb0 = Option<Rc<dyn Fn()>>;
type CbI32 = Option<Rc<dyn Fn(i32)>>;
type CbBool = Option<Rc<dyn Fn(bool)>>;
type CbStr = Option<Rc<dyn Fn(SharedString)>>;
type CbI32Str = Option<Rc<dyn Fn(i32, SharedString)>>;
type CbStrI32 = Option<Rc<dyn Fn(SharedString, i32)>>;
type CbStrBool = Option<Rc<dyn Fn(SharedString, bool)>>;
type CbStrStr = Option<Rc<dyn Fn(SharedString, SharedString)>>;
type CbStrStrStr = Option<Rc<dyn Fn(SharedString, SharedString, SharedString)>>;

#[derive(Default)]
struct CallbackRegistry {
    start_drag: Cb0,
    minimize: Cb0,
    toggle_maximize: Cb0,
    close_app: Cb0,
    go_home: Cb0,
    nav_back: Cb0,
    nav_forward: Cb0,
    toggle_code_chat_mode: CbI32,
    regenerate_last_reply: Cb0,
    send_plan_to_code: CbStr,
    open_chat_artifact: CbStr,
    download_chat_artifact: CbStr,
    export_chat_markdown: Cb0,
    select_tab: CbI32,
    close_tab: CbI32,
    close_active_tab: Cb0,
    new_tab: Cb0,
    switch_right_tab: CbI32,
    close_right_tab: CbI32,
    toggle_aux_panel: Cb0,
    new_session: Cb0,
    new_chat_in_project: CbStr,
    toggle_project_expand: CbStr,
    select_project: CbStr,
    pick_project: Cb0,
    create_new_project: CbStrStr,
    pick_new_project_folder: Cb0,
    cancel_new_project: Cb0,
    select_session: CbI32,
    query_changed: CbStr,
    begin_rename: CbI32,
    commit_rename: CbI32Str,
    delete_session: CbI32,
    toggle_archive_session: CbI32,
    toggle_pin_session: CbI32,
    mark_session_unread: CbI32,
    mark_session_read: CbI32,
    toggle_pin_project: CbStr,
    delete_project: CbStr,
    rename_project: CbStrStr,
    create_worktree: CbStr,
    fork_session: Cb0,
    composer_edited: CbStr,
    send_composer: CbStr,
    send_prompt: CbStr,
    cancel_turn: Cb0,
    resume_last_turn: Cb0,
    dismiss_stopped_banner: Cb0,
    remove_queued_turn: CbI32,
    promote_queued_turn: CbI32,
    dictate: Cb0,
    toggle_block: CbStr,
    toggle_turn_group: CbI32,
    copy_text: CbStr,
    thumbs_feedback: CbStrI32,
    fork_from_turn: CbI32,
    select_model: CbStr,
    model_query_changed: CbStr,
    toggle_free_only: Cb0,
    select_effort: CbStr,
    select_mode: CbStr,
    set_approval_mode: CbStr,
    set_auto_compact: CbBool,
    set_auto_compact_threshold: CbI32,
    set_persistent_max_hours: CbI32,
    set_persistent_keep_awake: CbBool,
    set_show_splash_screen: CbBool,
    persistent_pause_toggle: Cb0,
    persistent_stop: Cb0,
    persistent_resume: Cb0,
    persistent_open_ledger: Cb0,
    toggle_session_pause: Cb0,
    checkout_branch: CbStr,
    compact_context: Cb0,
    run_review: Cb0,
    pick_attachment: Cb0,
    remove_attachment: CbStr,
    attach_dropped_file: CbStr,
    preview_attachment_copy: CbStr,
    close_attachment_preview: Cb0,
    pick_slash_command: CbStr,
    pick_mention_file: CbStr,
    insert_skill: CbStr,
    open_dir_entry: CbStrBool,
    navigate_dir_up: Cb0,
    file_filter_changed: CbStr,
    changes_filter_changed: CbStr,
    create_file: CbStr,
    attach_preview_file: Cb0,
    close_file_preview: Cb0,
    open_in_explorer: CbStr,
    open_external: CbStr,
    open_workspace_html: CbStr,
    run_shell: CbStr,
    stop_shell: Cb0,
    shell_history: CbI32,
    prompt_history: CbI32,
    clear_terminal: Cb0,
    open_external_terminal: Cb0,
    refresh_changes: Cb0,
    select_changed_file: CbStr,
    toggle_changed_file: CbStr,
    select_palette: CbStr,
    toggle_light_theme: CbBool,
    set_density_compact: CbBool,
    set_high_contrast: CbBool,
    save_api_key: CbStrStr,
    launch_auth_login: Cb0,
    refresh_providers: Cb0,
    add_mcp_server: CbStrStr,
    add_mcp_server_typed: CbStrStrStr,
    toggle_mcp_server: CbStrBool,
    remove_mcp_server: CbStr,
    refresh_mcp: Cb0,
    configure_ai_browser_mcp: CbStr,
    browser_navigate: CbStr,
    browser_back: Cb0,
    browser_forward: Cb0,
    browser_reload: Cb0,
    browser_sync_rect: CbStr,
    browser_open_devtools: Cb0,
    search_settings: CbStr,
    create_skill: CbStrStrStr,
    restart_engine: Cb0,
    allow_permission: Cb0,
    allow_always_permission: Cb0,
    reject_permission: Cb0,
    answer_permission_option: CbStr,
    add_diff_comment: CbStrStr,
    remove_diff_comment: CbStr,
    edit_user_message: CbStr,
    edit_user_turn: CbStrI32,
    revert_turn: CbI32,
    checkout_new_branch: CbStr,
    switch_worktree: CbStr,
    remove_worktree: CbStr,
    stage_file: CbStrBool,
    discard_file: CbStr,
    commit_staged: CbStr,
    toggle_diff_split_view: Cb0,
    attach_pasted_image: CbStrStr,
    pty_input: CbStr,
    pty_ctrl_c: Cb0,
    pty_restart: Cb0,
    pty_clear: Cb0,
    pty_quote: Cb0,
    set_turn_completion_badge: CbBool,
    set_desktop_notifications: CbBool,
    clear_notifications: Cb0,
    mark_notifications_read: Cb0,
    set_new_mcp_transport: CbStr,
    save_repo_instructions: CbStrStr,
    answer_permission_text: CbStr,
    steer_turn: CbStr,
    open_app_folder: CbStr,
    check_for_updates: Cb0,
    start_update_download: Cb0,
    cancel_update_download: Cb0,
    install_update_now: Cb0,
    dismiss_update_modal: Cb0,
    open_update_modal: Cb0,
}

pub struct UiInner {
    data: UiSnapshot,
    dirty: bool,
    callbacks: CallbackRegistry,
}

#[derive(Clone)]
pub struct AppWindow {
    inner: Rc<RefCell<UiInner>>,
}

impl ComponentHandle for AppWindow {
    fn as_weak(&self) -> Weak<Self> {
        Weak(Rc::downgrade(&self.inner), std::marker::PhantomData)
    }
}

macro_rules! prop_acc {
    ($get:ident, $set:ident, $field:ident, $ty:ty) => {
        pub fn $get(&self) -> $ty {
            self.inner.borrow().data.$field.clone()
        }
        pub fn $set(&self, val: $ty) {
            let mut inner = self.inner.borrow_mut();
            if inner.data.$field != val {
                inner.data.$field = val;
                inner.dirty = true;
            }
        }
    };
}

macro_rules! cb_0 {
    ($on:ident, $inv:ident, $field:ident) => {
        pub fn $on<F: Fn() + 'static>(&self, f: F) {
            self.inner.borrow_mut().callbacks.$field = Some(Rc::new(f));
        }
        pub fn $inv(&self) {
            let cb = self.inner.borrow().callbacks.$field.clone();
            if let Some(f) = cb {
                f();
            }
        }
    };
}

macro_rules! cb_1 {
    ($on:ident, $inv:ident, $field:ident, $ty:ty) => {
        pub fn $on<F: Fn($ty) + 'static>(&self, f: F) {
            self.inner.borrow_mut().callbacks.$field = Some(Rc::new(f));
        }
        pub fn $inv(&self, a: $ty) {
            let cb = self.inner.borrow().callbacks.$field.clone();
            if let Some(f) = cb {
                f(a);
            }
        }
    };
}

macro_rules! cb_2 {
    ($on:ident, $inv:ident, $field:ident, $t1:ty, $t2:ty) => {
        pub fn $on<F: Fn($t1, $t2) + 'static>(&self, f: F) {
            self.inner.borrow_mut().callbacks.$field = Some(Rc::new(f));
        }
        pub fn $inv(&self, a: $t1, b: $t2) {
            let cb = self.inner.borrow().callbacks.$field.clone();
            if let Some(f) = cb {
                f(a, b);
            }
        }
    };
}

macro_rules! cb_3 {
    ($on:ident, $inv:ident, $field:ident, $t1:ty, $t2:ty, $t3:ty) => {
        pub fn $on<F: Fn($t1, $t2, $t3) + 'static>(&self, f: F) {
            self.inner.borrow_mut().callbacks.$field = Some(Rc::new(f));
        }
        pub fn $inv(&self, a: $t1, b: $t2, c: $t3) {
            let cb = self.inner.borrow().callbacks.$field.clone();
            if let Some(f) = cb {
                f(a, b, c);
            }
        }
    };
}

#[allow(dead_code)]
impl AppWindow {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            inner: Rc::new(RefCell::new(UiInner {
                data: UiSnapshot::default(),
                dirty: true,
                callbacks: CallbackRegistry::default(),
            })),
        })
    }

    pub fn mark_dirty(&self) {
        self.inner.borrow_mut().dirty = true;
    }

    pub fn take_dirty_json(&self) -> Option<String> {
        let mut inner = self.inner.borrow_mut();
        if !inner.dirty {
            return None;
        }
        inner.dirty = false;
        serde_json::to_string(&inner.data).ok()
    }

    pub fn render_script(&self) -> Option<String> {
        let json = self.take_dirty_json()?;
        Some(format!(
            "window.__wiggleRender && window.__wiggleRender({json});"
        ))
    }

    pub fn dispatch_ipc_json(&self, raw: &str) -> Result<(), String> {
        let val: Value = serde_json::from_str(raw).map_err(|e| format!("invalid ipc json: {e}"))?;
        let kind = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "ready" => {
                self.mark_dirty();
            }
            "set" => {
                if let (Some(prop), Some(v)) = (val.get("prop").and_then(|p| p.as_str()), val.get("value")) {
                    let silent = val.get("silent").and_then(|s| s.as_bool()).unwrap_or(false);
                    self.apply_prop_value(prop, v, !silent);
                }
            }
            "set_batch" => {
                if let Some(obj) = val.get("values").and_then(|v| v.as_object()) {
                    let silent = val.get("silent").and_then(|s| s.as_bool()).unwrap_or(false);
                    for (prop, v) in obj {
                        self.apply_prop_value(prop, v, !silent);
                    }
                }
            }
            "call" => {
                if let Some(obj) = val.get("set").and_then(|v| v.as_object()) {
                    for (prop, v) in obj {
                        self.apply_prop_value(prop, v, false);
                    }
                }
                let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = val
                    .get("args")
                    .and_then(|v| v.as_array())
                    .map(|a| a.as_slice())
                    .unwrap_or(&[]);
                self.dispatch_callback(name, args);
            }
            _ => {}
        }
        Ok(())
    }

    fn apply_prop_value(&self, prop: &str, v: &Value, mark_dirty: bool) {
        let s = |v: &Value| SharedString(v.as_str().unwrap_or_default().to_owned());
        let b = |v: &Value| v.as_bool().unwrap_or(false);
        let i = |v: &Value| v.as_i64().unwrap_or(0) as i32;

        let mut inner = self.inner.borrow_mut();
        let d = &mut inner.data;
        let mut changed = false;
        macro_rules! set_if_diff {
            ($field:expr, $val:expr) => {{
                let nv = $val;
                if $field != nv {
                    $field = nv;
                    changed = true;
                }
            }};
        }
        match prop {
            "query" => set_if_diff!(d.query, s(v)),
            "composer" => set_if_diff!(d.composer, s(v)),
            "modelQuery" | "model_query" => set_if_diff!(d.model_query, s(v)),
            "fileFilter" | "file_filter" => set_if_diff!(d.file_filter, s(v)),
            "changesFilter" | "changes_filter" => set_if_diff!(d.changes_filter, s(v)),
            "newFileOpen" | "new_file_open" => set_if_diff!(d.new_file_open, b(v)),
            "newFileName" | "new_file_name" => set_if_diff!(d.new_file_name, s(v)),
            "shellInput" | "shell_input" => set_if_diff!(d.shell_input, s(v)),
            "apiProviderId" | "api_provider_id" => set_if_diff!(d.api_provider_id, s(v)),
            "apiKeyValue" | "api_key_value" => set_if_diff!(d.api_key_value, s(v)),
            "newMcpName" | "new_mcp_name" => set_if_diff!(d.new_mcp_name, s(v)),
            "newMcpUrl" | "new_mcp_url" => set_if_diff!(d.new_mcp_url, s(v)),
            "newMcpTransport" | "new_mcp_transport" => set_if_diff!(d.new_mcp_transport, s(v)),
            "newSkillName" | "new_skill_name" => set_if_diff!(d.new_skill_name, s(v)),
            "newSkillDesc" | "new_skill_desc" => set_if_diff!(d.new_skill_desc, s(v)),
            "newSkillBody" | "new_skill_body" => set_if_diff!(d.new_skill_body, s(v)),
            "diffCommentTarget" | "diff_comment_target" => set_if_diff!(d.diff_comment_target, s(v)),
            "diffCommentDraft" | "diff_comment_draft" => set_if_diff!(d.diff_comment_draft, s(v)),
            "diffSplitView" | "diff_split_view" => set_if_diff!(d.diff_split_view, b(v)),
            "repoInstructionsFile" | "repo_instructions_file" => set_if_diff!(d.repo_instructions_file, s(v)),
            "repoInstructionsPreview" | "repo_instructions_preview" => set_if_diff!(d.repo_instructions_preview, s(v)),
            "settingsQuery" | "settings_query" => set_if_diff!(d.settings_query, s(v)),
            "sidebarOpen" | "sidebar_open" => set_if_diff!(d.sidebar_open, b(v)),
            "auxOpen" | "aux_open" => set_if_diff!(d.aux_open, b(v)),
            "codeChatMode" | "code_chat_mode" => set_if_diff!(d.code_chat_mode, i(v)),
            "chatArtifactsJson" | "chat_artifacts_json" => set_if_diff!(d.chat_artifacts_json, s(v)),
            "chatSourcesJson" | "chat_sources_json" => set_if_diff!(d.chat_sources_json, s(v)),
            "activeArtifactId" | "active_artifact_id" => set_if_diff!(d.active_artifact_id, s(v)),
            "attachmentPreviewOpen" | "attachment_preview_open" => set_if_diff!(d.attachment_preview_open, b(v)),
            "attachmentPreviewTitle" | "attachment_preview_title" => set_if_diff!(d.attachment_preview_title, s(v)),
            "attachmentPreviewMeta" | "attachment_preview_meta" => set_if_diff!(d.attachment_preview_meta, s(v)),
            "attachmentPreviewBody" | "attachment_preview_body" => set_if_diff!(d.attachment_preview_body, s(v)),
            "rightTab" | "right_tab" => set_if_diff!(d.right_tab, i(v)),
            "settingsOpen" | "settings_open" => set_if_diff!(d.settings_open, b(v)),
            "settingsSection" | "settings_section" => set_if_diff!(d.settings_section, i(v)),
            "projectPickerOpen" | "project_picker_open" => set_if_diff!(d.project_picker_open, b(v)),
            "hasActiveProject" | "has_active_project" => set_if_diff!(d.has_active_project, b(v)),
            "newProjectOpen" | "new_project_open" => set_if_diff!(d.new_project_open, b(v)),
            "newProjectName" | "new_project_name" => set_if_diff!(d.new_project_name, s(v)),
            "deleteConfirmOpen" | "delete_confirm_open" => set_if_diff!(d.delete_confirm_open, b(v)),
            "deleteConfirmKind" | "delete_confirm_kind" => set_if_diff!(d.delete_confirm_kind, s(v)),
            "deleteConfirmTarget" | "delete_confirm_target" => set_if_diff!(d.delete_confirm_target, s(v)),
            "newProjectFolder" | "new_project_folder" => set_if_diff!(d.new_project_folder, s(v)),
            "newProjectTab" | "new_project_tab" => set_if_diff!(d.new_project_tab, i(v)),
            "newProjectTemplate" | "new_project_template" => set_if_diff!(d.new_project_template, s(v)),
            "helpModalOpen" | "help_modal_open" => set_if_diff!(d.help_modal_open, b(v)),
            "slashMenuOpen" | "slash_menu_open" => set_if_diff!(d.slash_menu_open, b(v)),
            "mentionMenuOpen" | "mention_menu_open" => set_if_diff!(d.mention_menu_open, b(v)),
            "modelPickerOpen" | "model_picker_open" => set_if_diff!(d.model_picker_open, b(v)),
            "renamingId" | "renaming_id" => set_if_diff!(d.renaming_id, i(v)),
            "layoutMode" | "layout_mode" => set_if_diff!(d.layout_mode, i(v)),
            "focusedControl" | "focused_control" => {
                d.focused_control = s(v);
                d.focus_seq += 1;
                changed = true;
            }
            "updateModalOpen" | "update_modal_open" => set_if_diff!(d.update_modal_open, b(v)),
            _ => {}
        }
        if changed && mark_dirty {
            inner.dirty = true;
        }
    }

    fn dispatch_callback(&self, name: &str, args: &[Value]) {
        let str_arg = |idx: usize| -> SharedString {
            args.get(idx)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into()
        };
        let i32_arg = |idx: usize| -> i32 {
            args.get(idx).and_then(|v| v.as_i64()).unwrap_or(0) as i32
        };
        let bool_arg = |idx: usize| -> bool {
            args.get(idx).and_then(|v| v.as_bool()).unwrap_or(false)
        };

        match name {
            "start_drag" | "startDrag" => self.invoke_start_drag(),
            "minimize" => self.invoke_minimize(),
            "toggle_maximize" | "toggleMaximize" => self.invoke_toggle_maximize(),
            "close_app" | "closeApp" => self.invoke_close_app(),
            "go_home" | "goHome" => self.invoke_go_home(),
            "nav_back" | "navBack" => self.invoke_nav_back(),
            "nav_forward" | "navForward" => self.invoke_nav_forward(),
            "toggle_code_chat_mode" | "toggleCodeChatMode" => self.invoke_toggle_code_chat_mode(i32_arg(0)),
            "regenerate_last_reply" | "regenerateLastReply" => self.invoke_regenerate_last_reply(),
            "send_plan_to_code" | "sendPlanToCode" => self.invoke_send_plan_to_code(str_arg(0)),
            "open_chat_artifact" | "openChatArtifact" => self.invoke_open_chat_artifact(str_arg(0)),
            "download_chat_artifact" | "downloadChatArtifact" => self.invoke_download_chat_artifact(str_arg(0)),
            "export_chat_markdown" | "exportChatMarkdown" => self.invoke_export_chat_markdown(),
            "select_tab" | "selectTab" => self.invoke_select_tab(i32_arg(0)),
            "close_tab" | "closeTab" => self.invoke_close_tab(i32_arg(0)),
            "close_active_tab" | "closeActiveTab" => self.invoke_close_active_tab(),
            "new_tab" | "newTab" => self.invoke_new_tab(),
            "select_right_tab" | "selectRightTab" | "switch_right_tab" | "switchRightTab" => {
                self.invoke_switch_right_tab(i32_arg(0))
            }
            "close_right_tab" | "closeRightTab" => self.invoke_close_right_tab(i32_arg(0)),
            "toggle_aux_panel" | "toggleAuxPanel" => self.invoke_toggle_aux_panel(),
            "new_session" | "newSession" => self.invoke_new_session(),
            "new_chat_in_project" | "newChatInProject" => self.invoke_new_chat_in_project(str_arg(0)),
            "toggle_project_expand" | "toggleProjectExpand" => self.invoke_toggle_project_expand(str_arg(0)),
            "select_project" | "selectProject" => self.invoke_select_project(str_arg(0)),
            "pick_project" | "pickProject" => self.invoke_pick_project(),
            "create_new_project" | "createNewProject" => self.invoke_create_new_project(str_arg(0), str_arg(1)),
            "pick_new_project_folder" | "pickNewProjectFolder" => self.invoke_pick_new_project_folder(),
            "cancel_new_project" | "cancelNewProject" => self.invoke_cancel_new_project(),
            "select_session" | "selectSession" => self.invoke_select_session(i32_arg(0)),
            "query_changed" | "queryChanged" => self.invoke_query_changed(str_arg(0)),
            "begin_rename" | "beginRename" => self.invoke_begin_rename(i32_arg(0)),
            "commit_rename" | "commitRename" => self.invoke_commit_rename(i32_arg(0), str_arg(1)),
            "delete_session" | "deleteSession" => self.invoke_delete_session(i32_arg(0)),
            "toggle_archive_session" | "toggleArchiveSession" => self.invoke_toggle_archive_session(i32_arg(0)),
            "toggle_pin_session" | "togglePinSession" => self.invoke_toggle_pin_session(i32_arg(0)),
            "mark_session_unread" | "markSessionUnread" => self.invoke_mark_session_unread(i32_arg(0)),
            "mark_session_read" | "markSessionRead" => self.invoke_mark_session_read(i32_arg(0)),
            "toggle_pin_project" | "togglePinProject" => self.invoke_toggle_pin_project(str_arg(0)),
            "delete_project" | "deleteProject" => self.invoke_delete_project(str_arg(0)),
            "rename_project" | "renameProject" => self.invoke_rename_project(str_arg(0), str_arg(1)),
            "create_worktree" | "createWorktree" => self.invoke_create_worktree(str_arg(0)),
            "fork_session" | "forkSession" => self.invoke_fork_session(),
            "composer_edited" | "composerEdited" => self.invoke_composer_edited(str_arg(0)),
            "send_composer" | "sendComposer" => self.invoke_send_composer(str_arg(0)),
            "send_prompt" | "sendPrompt" => self.invoke_send_prompt(str_arg(0)),
            "cancel_turn" | "cancelTurn" => self.invoke_cancel_turn(),
            "resume_last_turn" | "resumeLastTurn" => self.invoke_resume_last_turn(),
            "dismiss_stopped_banner" | "dismissStoppedBanner" => self.invoke_dismiss_stopped_banner(),
            "remove_queued_turn" | "removeQueuedTurn" => self.invoke_remove_queued_turn(i32_arg(0)),
            "promote_queued_turn" | "promoteQueuedTurn" => self.invoke_promote_queued_turn(i32_arg(0)),
            "dictate" => self.invoke_dictate(),
            "toggle_block" | "toggleBlock" => self.invoke_toggle_block(str_arg(0)),
            "toggle_turn_group" | "toggleTurnGroup" => self.invoke_toggle_turn_group(i32_arg(0)),
            "copy_text" | "copyText" => self.invoke_copy_text(str_arg(0)),
            "thumbs_feedback" | "thumbsFeedback" => self.invoke_thumbs_feedback(str_arg(0), i32_arg(1)),
            "fork_from_turn" | "forkFromTurn" => self.invoke_fork_from_turn(i32_arg(0)),
            "select_model" | "selectModel" => self.invoke_select_model(str_arg(0)),
            "model_query_changed" | "modelQueryChanged" => self.invoke_model_query_changed(str_arg(0)),
            "toggle_free_only" | "toggleFreeOnly" => self.invoke_toggle_free_only(),
            "select_effort" | "selectEffort" => self.invoke_select_effort(str_arg(0)),
            "select_mode" | "selectMode" => self.invoke_select_mode(str_arg(0)),
            "set_approval_mode" | "setApprovalMode" => self.invoke_set_approval_mode(str_arg(0)),
            "set_auto_compact" | "setAutoCompact" => self.invoke_set_auto_compact(bool_arg(0)),
            "set_auto_compact_threshold" | "setAutoCompactThreshold" => self.invoke_set_auto_compact_threshold(i32_arg(0)),
            "set_persistent_max_hours" | "setPersistentMaxHours" => self.invoke_set_persistent_max_hours(i32_arg(0)),
            "set_persistent_keep_awake" | "setPersistentKeepAwake" => self.invoke_set_persistent_keep_awake(bool_arg(0)),
            "set_show_splash_screen" | "setShowSplashScreen" => self.invoke_set_show_splash_screen(bool_arg(0)),
            "persistent_pause_toggle" | "persistentPauseToggle" => self.invoke_persistent_pause_toggle(),
            "persistent_stop" | "persistentStop" => self.invoke_persistent_stop(),
            "persistent_resume" | "persistentResume" => self.invoke_persistent_resume(),
            "persistent_open_ledger" | "persistentOpenLedger" => self.invoke_persistent_open_ledger(),
            "toggle_session_pause" | "toggleSessionPause" => self.invoke_toggle_session_pause(),
            "checkout_branch" | "checkoutBranch" => self.invoke_checkout_branch(str_arg(0)),
            "compact_context" | "compactContext" => self.invoke_compact_context(),
            "run_review" | "runReview" => self.invoke_run_review(),
            "pick_attachment" | "pickAttachment" => self.invoke_pick_attachment(),
            "remove_attachment" | "removeAttachment" => self.invoke_remove_attachment(str_arg(0)),
            "attach_dropped_file" | "attachDroppedFile" => self.invoke_attach_dropped_file(str_arg(0)),
            "preview_attachment_copy" | "previewAttachmentCopy" => self.invoke_preview_attachment_copy(str_arg(0)),
            "close_attachment_preview" | "closeAttachmentPreview" => self.invoke_close_attachment_preview(),
            "pick_slash_command" | "pickSlashCommand" => self.invoke_pick_slash_command(str_arg(0)),
            "pick_mention_file" | "pickMentionFile" => self.invoke_pick_mention_file(str_arg(0)),
            "insert_skill" | "insertSkill" => self.invoke_insert_skill(str_arg(0)),
            "open_dir_entry" | "openDirEntry" => self.invoke_open_dir_entry(str_arg(0), bool_arg(1)),
            "navigate_dir_up" | "navigateDirUp" => self.invoke_navigate_dir_up(),
            "file_filter_changed" | "fileFilterChanged" => self.invoke_file_filter_changed(str_arg(0)),
            "changes_filter_changed" | "changesFilterChanged" => self.invoke_changes_filter_changed(str_arg(0)),
            "create_file" | "createFile" => self.invoke_create_file(str_arg(0)),
            "attach_preview_file" | "attachPreviewFile" => self.invoke_attach_preview_file(),
            "close_file_preview" | "closeFilePreview" => self.invoke_close_file_preview(),
            "open_in_explorer" | "openInExplorer" => self.invoke_open_in_explorer(str_arg(0)),
            "open_external" | "openExternal" => self.invoke_open_external(str_arg(0)),
            "open_workspace_html" | "openWorkspaceHtml" => self.invoke_open_workspace_html(str_arg(0)),
            "run_shell" | "runShell" => self.invoke_run_shell(str_arg(0)),
            "stop_shell" | "stopShell" => self.invoke_stop_shell(),
            "shell_history" | "shellHistory" => self.invoke_shell_history(i32_arg(0)),
            "prompt_history" | "promptHistory" => self.invoke_prompt_history(i32_arg(0)),
            "clear_terminal" | "clearTerminal" => self.invoke_clear_terminal(),
            "open_external_terminal" | "openExternalTerminal" => self.invoke_open_external_terminal(),
            "refresh_changes" | "refreshChanges" => self.invoke_refresh_changes(),
            "select_changed_file" | "selectChangedFile" => self.invoke_select_changed_file(str_arg(0)),
            "toggle_changed_file" | "toggleChangedFile" => self.invoke_toggle_changed_file(str_arg(0)),
            "select_palette" | "selectPalette" => self.invoke_select_palette(str_arg(0)),
            "toggle_light_theme" | "toggleLightTheme" => self.invoke_toggle_light_theme(bool_arg(0)),
            "set_density_compact" | "setDensityCompact" => self.invoke_set_density_compact(bool_arg(0)),
            "set_high_contrast" | "setHighContrast" => self.invoke_set_high_contrast(bool_arg(0)),
            "save_api_key" | "saveApiKey" => self.invoke_save_api_key(str_arg(0), str_arg(1)),
            "launch_auth_login" | "launchAuthLogin" => self.invoke_launch_auth_login(),
            "refresh_providers" | "refreshProviders" => self.invoke_refresh_providers(),
            "add_mcp_server" | "addMcpServer" => self.invoke_add_mcp_server(str_arg(0), str_arg(1)),
            "add_mcp_server_typed" | "addMcpServerTyped" => {
                self.invoke_add_mcp_server_typed(str_arg(0), str_arg(1), str_arg(2))
            }
            "toggle_mcp_server" | "toggleMcpServer" => self.invoke_toggle_mcp_server(str_arg(0), bool_arg(1)),
            "remove_mcp_server" | "removeMcpServer" => self.invoke_remove_mcp_server(str_arg(0)),
            "refresh_mcp" | "refreshMcp" => self.invoke_refresh_mcp(),
            "configure_ai_browser_mcp" | "configureAiBrowserMcp" => self.invoke_configure_ai_browser_mcp(str_arg(0)),
            "browser_navigate" | "browserNavigate" => self.invoke_browser_navigate(str_arg(0)),
            "browser_back" | "browserBack" => self.invoke_browser_back(),
            "browser_forward" | "browserForward" => self.invoke_browser_forward(),
            "browser_reload" | "browserReload" => self.invoke_browser_reload(),
            "browser_sync_rect" | "browserSyncRect" => self.invoke_browser_sync_rect(str_arg(0)),
            "browser_open_devtools" | "browserOpenDevtools" => self.invoke_browser_open_devtools(),
            "search_settings" | "searchSettings" => self.invoke_search_settings(str_arg(0)),
            "create_skill" | "createSkill" => self.invoke_create_skill(str_arg(0), str_arg(1), str_arg(2)),
            "restart_engine" | "restartEngine" => self.invoke_restart_engine(),
            "allow_permission" | "allowPermission" => self.invoke_allow_permission(),
            "allow_always_permission" | "allowAlwaysPermission" => self.invoke_allow_always_permission(),
            "reject_permission" | "rejectPermission" => self.invoke_reject_permission(),
            "answer_permission_option" | "answerPermissionOption" => self.invoke_answer_permission_option(str_arg(0)),
            "add_diff_comment" | "addDiffComment" => self.invoke_add_diff_comment(str_arg(0), str_arg(1)),
            "remove_diff_comment" | "removeDiffComment" => self.invoke_remove_diff_comment(str_arg(0)),
            "edit_user_message" | "editUserMessage" => {
                if let Some(tid) = args.get(1).and_then(|v| v.as_i64()).filter(|&t| t > 0) {
                    self.invoke_edit_user_turn(str_arg(0), tid as i32);
                } else {
                    self.invoke_edit_user_message(str_arg(0));
                }
            }
            "edit_user_turn" | "editUserTurn" => self.invoke_edit_user_turn(str_arg(0), i32_arg(1)),
            "revert_turn" | "revertTurn" => self.invoke_revert_turn(i32_arg(0)),
            "checkout_new_branch" | "checkoutNewBranch" => self.invoke_checkout_new_branch(str_arg(0)),
            "switch_worktree" | "switchWorktree" => self.invoke_switch_worktree(str_arg(0)),
            "remove_worktree" | "removeWorktree" => self.invoke_remove_worktree(str_arg(0)),
            "stage_file" | "stageFile" => self.invoke_stage_file(str_arg(0), bool_arg(1)),
            "discard_file" | "discardFile" => self.invoke_discard_file(str_arg(0)),
            "commit_staged" | "commitStaged" => self.invoke_commit_staged(str_arg(0)),
            "toggle_diff_split_view" | "toggleDiffSplitView" => self.invoke_toggle_diff_split_view(),
            "attach_pasted_image" | "attachPastedImage" => {
                self.invoke_attach_pasted_image(str_arg(0), str_arg(1))
            }
            "pty_input" | "ptyInput" => self.invoke_pty_input(str_arg(0)),
            "pty_ctrl_c" | "ptyCtrlC" => self.invoke_pty_ctrl_c(),
            "pty_restart" | "ptyRestart" => self.invoke_pty_restart(),
            "pty_clear" | "ptyClear" => self.invoke_pty_clear(),
            "pty_quote" | "ptyQuote" => self.invoke_pty_quote(),
            "set_turn_completion_badge" | "setTurnCompletionBadge" => {
                self.invoke_set_turn_completion_badge(bool_arg(0))
            }
            "set_desktop_notifications" | "setDesktopNotifications" => {
                self.invoke_set_desktop_notifications(bool_arg(0))
            }
            "clear_notifications" | "clearNotifications" => self.invoke_clear_notifications(),
            "mark_notifications_read" | "markNotificationsRead" => self.invoke_mark_notifications_read(),
            "set_new_mcp_transport" | "setNewMcpTransport" => {
                self.invoke_set_new_mcp_transport(str_arg(0))
            }
            "save_repo_instructions" | "saveRepoInstructions" => {
                self.invoke_save_repo_instructions(str_arg(0), str_arg(1))
            }
            "answer_permission_text" | "answerPermissionText" => {
                self.invoke_answer_permission_text(str_arg(0))
            }
            "steer_turn" | "steerTurn" => self.invoke_steer_turn(str_arg(0)),
            "open_app_folder" | "openAppFolder" => self.invoke_open_app_folder(str_arg(0)),
            "check_for_updates" | "checkForUpdates" => self.invoke_check_for_updates(),
            "start_update_download" | "startUpdateDownload" => self.invoke_start_update_download(),
            "cancel_update_download" | "cancelUpdateDownload" => self.invoke_cancel_update_download(),
            "install_update_now" | "installUpdateNow" => self.invoke_install_update_now(),
            "dismiss_update_modal" | "dismissUpdateModal" => self.invoke_dismiss_update_modal(),
            "open_update_modal" | "openUpdateModal" => self.invoke_open_update_modal(),
            _ => {}
        }
    }

    // --- Properties ---
    prop_acc!(get_focused_control, set_focused_control, focused_control, SharedString);
    prop_acc!(get_focus_seq, set_focus_seq, focus_seq, i32);
    prop_acc!(get_sessions, set_sessions, sessions, ModelRc<SessionItem>);
    prop_acc!(get_archived_sessions, set_archived_sessions, archived_sessions, ModelRc<SessionItem>);
    prop_acc!(get_projects, set_projects, projects, ModelRc<ProjectGroup>);
    prop_acc!(get_open_tabs, set_open_tabs, open_tabs, ModelRc<TabItem>);
    prop_acc!(get_right_tabs, set_right_tabs, right_tabs, ModelRc<RightTabItem>);
    prop_acc!(get_files, set_files, files, ModelRc<TreeNode>);
    prop_acc!(get_query, set_query, query, SharedString);
    prop_acc!(get_active_name, set_active_name, active_name, SharedString);
    prop_acc!(get_workspace, set_workspace, workspace, SharedString);
    prop_acc!(get_workspace_full, set_workspace_full, workspace_full, SharedString);
    prop_acc!(get_branch, set_branch, branch, SharedString);
    prop_acc!(get_model_label, set_model_label, model_label, SharedString);
    prop_acc!(get_effort_label, set_effort_label, effort_label, SharedString);
    prop_acc!(get_mode_id, set_mode_id, mode_id, SharedString);
    prop_acc!(get_status, set_status, status, SharedString);
    prop_acc!(get_engine_info, set_engine_info, engine_info, SharedString);
    prop_acc!(get_tokens_label, set_tokens_label, tokens_label, SharedString);
    prop_acc!(get_elapsed_label, set_elapsed_label, elapsed_label, SharedString);
    prop_acc!(get_is_busy, set_is_busy, is_busy, bool);
    prop_acc!(get_notice, set_notice, notice, SharedString);
    prop_acc!(get_notice_is_error, set_notice_is_error, notice_is_error, bool);
    prop_acc!(get_is_maximized, set_is_maximized, is_maximized, bool);
    prop_acc!(get_layout_mode, set_layout_mode, layout_mode, i32);
    prop_acc!(get_session_count, set_session_count, session_count, i32);
    prop_acc!(get_renaming_id, set_renaming_id, renaming_id, i32);
    prop_acc!(get_composer, set_composer, composer, SharedString);
    prop_acc!(get_transcript, set_transcript, transcript, ModelRc<ChatLine>);
    prop_acc!(get_items, set_items, items, ModelRc<TranscriptItem>);
    prop_acc!(get_models, set_models, models, ModelRc<OptionItem>);
    prop_acc!(get_efforts, set_efforts, efforts, ModelRc<OptionItem>);
    prop_acc!(get_model_efforts_json, set_model_efforts_json, model_efforts_json, SharedString);
    prop_acc!(get_chat_artifacts_json, set_chat_artifacts_json, chat_artifacts_json, SharedString);
    prop_acc!(get_chat_sources_json, set_chat_sources_json, chat_sources_json, SharedString);
    prop_acc!(get_active_artifact_id, set_active_artifact_id, active_artifact_id, SharedString);
    prop_acc!(get_modes, set_modes, modes, ModelRc<OptionItem>);
    prop_acc!(get_slash_commands, set_slash_commands, slash_commands, ModelRc<OptionItem>);
    prop_acc!(get_mention_files, set_mention_files, mention_files, ModelRc<OptionItem>);
    prop_acc!(get_attachments, set_attachments, attachments, ModelRc<OptionItem>);
    prop_acc!(get_attachment_preview_open, set_attachment_preview_open, attachment_preview_open, bool);
    prop_acc!(get_attachment_preview_title, set_attachment_preview_title, attachment_preview_title, SharedString);
    prop_acc!(get_attachment_preview_meta, set_attachment_preview_meta, attachment_preview_meta, SharedString);
    prop_acc!(get_attachment_preview_body, set_attachment_preview_body, attachment_preview_body, SharedString);
    prop_acc!(get_palettes, set_palettes, palettes, ModelRc<OptionItem>);
    prop_acc!(get_git_branches, set_git_branches, git_branches, ModelRc<OptionItem>);
    prop_acc!(get_recent_projects, set_recent_projects, recent_projects, ModelRc<OptionItem>);
    prop_acc!(get_model_query, set_model_query, model_query, SharedString);
    prop_acc!(get_active_palette, set_active_palette, active_palette, SharedString);
    prop_acc!(get_current_rel_dir, set_current_rel_dir, current_rel_dir, SharedString);
    prop_acc!(get_selected_file_path, set_selected_file_path, selected_file_path, SharedString);
    prop_acc!(get_selected_file_preview, set_selected_file_preview, selected_file_preview, SharedString);
    prop_acc!(get_changed_files, set_changed_files, changed_files, ModelRc<ChangedFileRow>);
    prop_acc!(get_selected_diff_path, set_selected_diff_path, selected_diff_path, SharedString);
    prop_acc!(get_selected_diff_lines, set_selected_diff_lines, selected_diff_lines, ModelRc<DiffLineRow>);
    prop_acc!(get_selected_diff_text, set_selected_diff_text, selected_diff_text, SharedString);
    prop_acc!(get_terminal_entries, set_terminal_entries, terminal_entries, ModelRc<TerminalEntryRow>);
    prop_acc!(get_preview_sites, set_preview_sites, preview_sites, ModelRc<PreviewSiteRow>);
    prop_acc!(get_providers, set_providers, providers, ModelRc<ProviderRow>);
    prop_acc!(get_mcp_servers, set_mcp_servers, mcp_servers, ModelRc<McpRow>);
    prop_acc!(get_skills, set_skills, skills, ModelRc<SkillRow>);
    prop_acc!(get_palette_cards, set_palette_cards, palette_cards, ModelRc<PaletteCard>);
    prop_acc!(get_todos, set_todos, todos, ModelRc<TodoRow>);
    prop_acc!(get_queue_items, set_queue_items, queue_items, ModelRc<QueueRow>);
    prop_acc!(get_week_days, set_week_days, week_days, ModelRc<ActivityDay>);
    prop_acc!(get_followups, set_followups, followups, ModelRc<FollowupChip>);
    prop_acc!(get_usage_remaining, set_usage_remaining, usage_remaining, i32);
    prop_acc!(get_usage_tip, set_usage_tip, usage_tip, SharedString);
    prop_acc!(get_usage_used, set_usage_used, usage_used, i32);
    prop_acc!(get_usage_limit, set_usage_limit, usage_limit, i32);
    prop_acc!(get_total_sessions_db, set_total_sessions_db, total_sessions_db, i32);
    prop_acc!(get_streak_days, set_streak_days, streak_days, i32);
    prop_acc!(get_total_adds, set_total_adds, total_adds, i32);
    prop_acc!(get_total_dels, set_total_dels, total_dels, i32);
    prop_acc!(get_finished_runs, set_finished_runs, finished_runs, i32);
    prop_acc!(get_context_percent, set_context_percent, context_percent, i32);
    prop_acc!(get_context_summary, set_context_summary, context_summary, SharedString);
    prop_acc!(get_active_provider, set_active_provider, active_provider, SharedString);
    prop_acc!(get_last_error, set_last_error, last_error, SharedString);
    prop_acc!(get_is_dictating, set_is_dictating, is_dictating, bool);
    prop_acc!(get_can_go_back, set_can_go_back, can_go_back, bool);
    prop_acc!(get_can_go_forward, set_can_go_forward, can_go_forward, bool);
    prop_acc!(get_slash_menu_open, set_slash_menu_open, slash_menu_open, bool);
    prop_acc!(get_mention_menu_open, set_mention_menu_open, mention_menu_open, bool);
    prop_acc!(get_model_picker_open, set_model_picker_open, model_picker_open, bool);
    prop_acc!(get_right_tab, set_right_tab, right_tab, i32);
    prop_acc!(get_sidebar_open, set_sidebar_open, sidebar_open, bool);
    prop_acc!(get_aux_open, set_aux_open, aux_open, bool);
    prop_acc!(get_code_chat_mode, set_code_chat_mode, code_chat_mode, i32);
    prop_acc!(get_free_only, set_free_only, free_only, bool);
    prop_acc!(get_approval_mode, set_approval_mode, approval_mode, SharedString);
    prop_acc!(get_auto_compact, set_auto_compact, auto_compact, bool);
    prop_acc!(get_auto_compact_threshold, set_auto_compact_threshold, auto_compact_threshold, i32);
    prop_acc!(get_persistent_max_hours, set_persistent_max_hours, persistent_max_hours, i32);
    prop_acc!(get_persistent_keep_awake, set_persistent_keep_awake, persistent_keep_awake, bool);
    prop_acc!(get_show_splash_screen, set_show_splash_screen, show_splash_screen, bool);
    prop_acc!(get_persistent_active, set_persistent_active, persistent_active, bool);
    prop_acc!(get_persistent_status, set_persistent_status, persistent_status, SharedString);
    prop_acc!(get_persistent_phase, set_persistent_phase, persistent_phase, SharedString);
    prop_acc!(get_persistent_cycle, set_persistent_cycle, persistent_cycle, i32);
    prop_acc!(get_persistent_elapsed_label, set_persistent_elapsed_label, persistent_elapsed_label, SharedString);
    prop_acc!(get_persistent_horizon_label, set_persistent_horizon_label, persistent_horizon_label, SharedString);
    prop_acc!(get_persistent_summary, set_persistent_summary, persistent_summary, SharedString);
    prop_acc!(get_persistent_next_focus, set_persistent_next_focus, persistent_next_focus, SharedString);
    prop_acc!(get_persistent_score, set_persistent_score, persistent_score, i32);
    prop_acc!(get_persistent_resume_available, set_persistent_resume_available, persistent_resume_available, bool);
    prop_acc!(get_daily_hours_label, set_daily_hours_label, daily_hours_label, SharedString);
    prop_acc!(get_session_timer_label, set_session_timer_label, session_timer_label, SharedString);
    prop_acc!(get_session_paused, set_session_paused, session_paused, bool);
    prop_acc!(get_session_stopped_banner, set_session_stopped_banner, session_stopped_banner, bool);
    prop_acc!(get_is_light, set_is_light, is_light, bool);
    prop_acc!(get_is_compact, set_is_compact, is_compact, bool);
    prop_acc!(get_is_high_contrast, set_is_high_contrast, is_high_contrast, bool);
    prop_acc!(get_settings_open, set_settings_open, settings_open, bool);
    prop_acc!(get_settings_section, set_settings_section, settings_section, i32);
    prop_acc!(get_project_picker_open, set_project_picker_open, project_picker_open, bool);
    prop_acc!(get_has_active_project, set_has_active_project, has_active_project, bool);
    prop_acc!(get_new_project_open, set_new_project_open, new_project_open, bool);
    prop_acc!(get_new_project_name, set_new_project_name, new_project_name, SharedString);
    prop_acc!(get_delete_confirm_open, set_delete_confirm_open, delete_confirm_open, bool);
    prop_acc!(get_delete_confirm_kind, set_delete_confirm_kind, delete_confirm_kind, SharedString);
    prop_acc!(get_delete_confirm_target, set_delete_confirm_target, delete_confirm_target, SharedString);
    prop_acc!(get_new_project_folder, set_new_project_folder, new_project_folder, SharedString);
    prop_acc!(get_new_project_tab, set_new_project_tab, new_project_tab, i32);
    prop_acc!(get_new_project_template, set_new_project_template, new_project_template, SharedString);
    prop_acc!(get_help_modal_open, set_help_modal_open, help_modal_open, bool);
    prop_acc!(get_search_focus_tick, set_search_focus_tick, search_focus_tick, i32);
    prop_acc!(get_composer_focus_tick, set_composer_focus_tick, composer_focus_tick, i32);
    prop_acc!(get_overlay_close_tick, set_overlay_close_tick, overlay_close_tick, i32);
    prop_acc!(get_file_filter, set_file_filter, file_filter, SharedString);
    prop_acc!(get_changes_filter, set_changes_filter, changes_filter, SharedString);
    prop_acc!(get_new_file_open, set_new_file_open, new_file_open, bool);
    prop_acc!(get_new_file_name, set_new_file_name, new_file_name, SharedString);
    prop_acc!(get_shell_input, set_shell_input, shell_input, SharedString);
    prop_acc!(get_shell_cwd, set_shell_cwd, shell_cwd, SharedString);
    prop_acc!(get_shell_running, set_shell_running, shell_running, bool);
    prop_acc!(get_settings_feedback, set_settings_feedback, settings_feedback, SharedString);
    prop_acc!(get_api_provider_id, set_api_provider_id, api_provider_id, SharedString);
    prop_acc!(get_api_key_value, set_api_key_value, api_key_value, SharedString);
    prop_acc!(get_new_mcp_name, set_new_mcp_name, new_mcp_name, SharedString);
    prop_acc!(get_new_mcp_url, set_new_mcp_url, new_mcp_url, SharedString);
    prop_acc!(get_new_mcp_transport, set_new_mcp_transport, new_mcp_transport, SharedString);
    prop_acc!(get_new_skill_name, set_new_skill_name, new_skill_name, SharedString);
    prop_acc!(get_new_skill_desc, set_new_skill_desc, new_skill_desc, SharedString);
    prop_acc!(get_new_skill_body, set_new_skill_body, new_skill_body, SharedString);
    prop_acc!(get_permission_pending, set_permission_pending, permission_pending, bool);
    prop_acc!(get_permission_text, set_permission_text, permission_text, SharedString);
    prop_acc!(get_permission_detail, set_permission_detail, permission_detail, SharedString);
    prop_acc!(get_permission_diff, set_permission_diff, permission_diff, SharedString);
    prop_acc!(get_permission_has_always, set_permission_has_always, permission_has_always, bool);
    prop_acc!(get_permission_kind, set_permission_kind, permission_kind, SharedString);
    prop_acc!(get_permission_options, set_permission_options, permission_options, ModelRc<OptionItem>);
    prop_acc!(get_diff_comments, set_diff_comments, diff_comments, ModelRc<OptionItem>);
    prop_acc!(get_diff_comment_target, set_diff_comment_target, diff_comment_target, SharedString);
    prop_acc!(get_diff_comment_draft, set_diff_comment_draft, diff_comment_draft, SharedString);
    prop_acc!(get_diff_split_view, set_diff_split_view, diff_split_view, bool);
    prop_acc!(get_git_worktrees, set_git_worktrees, git_worktrees, ModelRc<WorktreeRow>);
    prop_acc!(get_notifications, set_notifications, notifications, ModelRc<NotificationRow>);
    prop_acc!(get_unread_count, set_unread_count, unread_count, i32);
    prop_acc!(get_turn_completion_badge, set_turn_completion_badge, turn_completion_badge, bool);
    prop_acc!(get_desktop_notifications, set_desktop_notifications, desktop_notifications, bool);
    prop_acc!(get_git_author, set_git_author, git_author, SharedString);
    prop_acc!(get_engine_bin_path, set_engine_bin_path, engine_bin_path, SharedString);
    prop_acc!(get_app_version, set_app_version, app_version, SharedString);
    prop_acc!(get_stderr_log, set_stderr_log, stderr_log, SharedString);
    prop_acc!(get_supports_steering, set_supports_steering, supports_steering, bool);
    prop_acc!(get_repo_instructions_file, set_repo_instructions_file, repo_instructions_file, SharedString);
    prop_acc!(get_repo_instructions_preview, set_repo_instructions_preview, repo_instructions_preview, SharedString);
    prop_acc!(get_is_worktree, set_is_worktree, is_worktree, bool);
    prop_acc!(get_pty_output, set_pty_output, pty_output, SharedString);
    prop_acc!(get_pty_running, set_pty_running, pty_running, bool);
    prop_acc!(get_usage_cost_label, set_usage_cost_label, usage_cost_label, SharedString);
    prop_acc!(get_settings_query, set_settings_query, settings_query, SharedString);
    prop_acc!(get_browser_url, set_browser_url, browser_url, SharedString);
    prop_acc!(get_npx_available, set_npx_available, npx_available, bool);
    prop_acc!(get_boot_ready, set_boot_ready, boot_ready, bool);
    prop_acc!(get_boot_engine_ready, set_boot_engine_ready, boot_engine_ready, bool);
    prop_acc!(get_boot_env_ready, set_boot_env_ready, boot_env_ready, bool);
    prop_acc!(get_boot_workspace_ready, set_boot_workspace_ready, boot_workspace_ready, bool);
    prop_acc!(get_boot_stage_label, set_boot_stage_label, boot_stage_label, SharedString);
    prop_acc!(get_boot_progress, set_boot_progress, boot_progress, i32);
    prop_acc!(get_update_modal_open, set_update_modal_open, update_modal_open, bool);
    prop_acc!(get_update_status, set_update_status, update_status, SharedString);
    prop_acc!(get_update_version, set_update_version, update_version, SharedString);
    prop_acc!(get_update_notes, set_update_notes, update_notes, SharedString);
    prop_acc!(get_update_progress, set_update_progress, update_progress, i32);
    prop_acc!(get_update_size_label, set_update_size_label, update_size_label, SharedString);
    prop_acc!(get_update_error, set_update_error, update_error, SharedString);
    prop_acc!(get_update_release_url, set_update_release_url, update_release_url, SharedString);
    prop_acc!(get_update_asset_name, set_update_asset_name, update_asset_name, SharedString);
    prop_acc!(get_update_auto_install, set_update_auto_install, update_auto_install, bool);
    prop_acc!(get_update_countdown, set_update_countdown, update_countdown, i32);

    // --- Callbacks ---
    cb_0!(on_start_drag, invoke_start_drag, start_drag);
    cb_0!(on_minimize, invoke_minimize, minimize);
    cb_0!(on_toggle_maximize, invoke_toggle_maximize, toggle_maximize);
    cb_0!(on_close_app, invoke_close_app, close_app);
    cb_0!(on_go_home, invoke_go_home, go_home);
    cb_0!(on_nav_back, invoke_nav_back, nav_back);
    cb_0!(on_nav_forward, invoke_nav_forward, nav_forward);
    cb_1!(on_toggle_code_chat_mode, invoke_toggle_code_chat_mode, toggle_code_chat_mode, i32);
    cb_0!(on_regenerate_last_reply, invoke_regenerate_last_reply, regenerate_last_reply);
    cb_1!(on_send_plan_to_code, invoke_send_plan_to_code, send_plan_to_code, SharedString);
    cb_1!(on_open_chat_artifact, invoke_open_chat_artifact, open_chat_artifact, SharedString);
    cb_1!(on_download_chat_artifact, invoke_download_chat_artifact, download_chat_artifact, SharedString);
    cb_0!(on_export_chat_markdown, invoke_export_chat_markdown, export_chat_markdown);
    cb_1!(on_select_tab, invoke_select_tab, select_tab, i32);
    cb_1!(on_close_tab, invoke_close_tab, close_tab, i32);
    cb_0!(on_close_active_tab, invoke_close_active_tab, close_active_tab);
    cb_0!(on_new_tab, invoke_new_tab, new_tab);
    cb_1!(on_switch_right_tab, invoke_switch_right_tab, switch_right_tab, i32);
    cb_1!(on_close_right_tab, invoke_close_right_tab, close_right_tab, i32);
    cb_0!(on_toggle_aux_panel, invoke_toggle_aux_panel, toggle_aux_panel);
    cb_0!(on_new_session, invoke_new_session, new_session);
    cb_1!(on_new_chat_in_project, invoke_new_chat_in_project, new_chat_in_project, SharedString);
    cb_1!(on_toggle_project_expand, invoke_toggle_project_expand, toggle_project_expand, SharedString);
    cb_1!(on_select_project, invoke_select_project, select_project, SharedString);
    cb_0!(on_pick_project, invoke_pick_project, pick_project);
    cb_2!(on_create_new_project, invoke_create_new_project, create_new_project, SharedString, SharedString);
    cb_0!(on_pick_new_project_folder, invoke_pick_new_project_folder, pick_new_project_folder);
    cb_0!(on_cancel_new_project, invoke_cancel_new_project, cancel_new_project);
    cb_1!(on_select_session, invoke_select_session, select_session, i32);
    cb_1!(on_query_changed, invoke_query_changed, query_changed, SharedString);
    cb_1!(on_begin_rename, invoke_begin_rename, begin_rename, i32);
    cb_2!(on_commit_rename, invoke_commit_rename, commit_rename, i32, SharedString);
    cb_1!(on_delete_session, invoke_delete_session, delete_session, i32);
    cb_1!(on_toggle_archive_session, invoke_toggle_archive_session, toggle_archive_session, i32);
    cb_1!(on_toggle_pin_session, invoke_toggle_pin_session, toggle_pin_session, i32);
    cb_1!(on_mark_session_unread, invoke_mark_session_unread, mark_session_unread, i32);
    cb_1!(on_mark_session_read, invoke_mark_session_read, mark_session_read, i32);
    cb_1!(on_toggle_pin_project, invoke_toggle_pin_project, toggle_pin_project, SharedString);
    cb_1!(on_delete_project, invoke_delete_project, delete_project, SharedString);
    cb_2!(on_rename_project, invoke_rename_project, rename_project, SharedString, SharedString);
    cb_1!(on_create_worktree, invoke_create_worktree, create_worktree, SharedString);
    cb_0!(on_fork_session, invoke_fork_session, fork_session);
    cb_1!(on_composer_edited, invoke_composer_edited, composer_edited, SharedString);
    cb_1!(on_send_composer, invoke_send_composer, send_composer, SharedString);
    cb_1!(on_send_prompt, invoke_send_prompt, send_prompt, SharedString);
    cb_0!(on_cancel_turn, invoke_cancel_turn, cancel_turn);
    cb_0!(on_resume_last_turn, invoke_resume_last_turn, resume_last_turn);
    cb_0!(on_dismiss_stopped_banner, invoke_dismiss_stopped_banner, dismiss_stopped_banner);
    cb_1!(on_remove_queued_turn, invoke_remove_queued_turn, remove_queued_turn, i32);
    cb_1!(on_promote_queued_turn, invoke_promote_queued_turn, promote_queued_turn, i32);
    cb_0!(on_dictate, invoke_dictate, dictate);
    cb_1!(on_toggle_block, invoke_toggle_block, toggle_block, SharedString);
    cb_1!(on_toggle_turn_group, invoke_toggle_turn_group, toggle_turn_group, i32);
    cb_1!(on_copy_text, invoke_copy_text, copy_text, SharedString);
    cb_2!(on_thumbs_feedback, invoke_thumbs_feedback, thumbs_feedback, SharedString, i32);
    cb_1!(on_fork_from_turn, invoke_fork_from_turn, fork_from_turn, i32);
    cb_1!(on_select_model, invoke_select_model, select_model, SharedString);
    cb_1!(on_model_query_changed, invoke_model_query_changed, model_query_changed, SharedString);
    cb_0!(on_toggle_free_only, invoke_toggle_free_only, toggle_free_only);
    cb_1!(on_select_effort, invoke_select_effort, select_effort, SharedString);
    cb_1!(on_select_mode, invoke_select_mode, select_mode, SharedString);
    cb_1!(on_set_approval_mode, invoke_set_approval_mode, set_approval_mode, SharedString);
    cb_1!(on_set_auto_compact, invoke_set_auto_compact, set_auto_compact, bool);
    cb_1!(on_set_auto_compact_threshold, invoke_set_auto_compact_threshold, set_auto_compact_threshold, i32);
    cb_1!(on_set_persistent_max_hours, invoke_set_persistent_max_hours, set_persistent_max_hours, i32);
    cb_1!(on_set_persistent_keep_awake, invoke_set_persistent_keep_awake, set_persistent_keep_awake, bool);
    cb_1!(on_set_show_splash_screen, invoke_set_show_splash_screen, set_show_splash_screen, bool);
    cb_0!(on_persistent_pause_toggle, invoke_persistent_pause_toggle, persistent_pause_toggle);
    cb_0!(on_persistent_stop, invoke_persistent_stop, persistent_stop);
    cb_0!(on_persistent_resume, invoke_persistent_resume, persistent_resume);
    cb_0!(on_persistent_open_ledger, invoke_persistent_open_ledger, persistent_open_ledger);
    cb_0!(on_toggle_session_pause, invoke_toggle_session_pause, toggle_session_pause);
    cb_1!(on_checkout_branch, invoke_checkout_branch, checkout_branch, SharedString);
    cb_0!(on_compact_context, invoke_compact_context, compact_context);
    cb_0!(on_run_review, invoke_run_review, run_review);
    cb_0!(on_pick_attachment, invoke_pick_attachment, pick_attachment);
    cb_1!(on_remove_attachment, invoke_remove_attachment, remove_attachment, SharedString);
    cb_1!(on_attach_dropped_file, invoke_attach_dropped_file, attach_dropped_file, SharedString);
    cb_1!(on_preview_attachment_copy, invoke_preview_attachment_copy, preview_attachment_copy, SharedString);
    cb_0!(on_close_attachment_preview, invoke_close_attachment_preview, close_attachment_preview);
    cb_1!(on_pick_slash_command, invoke_pick_slash_command, pick_slash_command, SharedString);
    cb_1!(on_pick_mention_file, invoke_pick_mention_file, pick_mention_file, SharedString);
    cb_1!(on_insert_skill, invoke_insert_skill, insert_skill, SharedString);
    cb_2!(on_open_dir_entry, invoke_open_dir_entry, open_dir_entry, SharedString, bool);
    cb_0!(on_navigate_dir_up, invoke_navigate_dir_up, navigate_dir_up);
    cb_1!(on_file_filter_changed, invoke_file_filter_changed, file_filter_changed, SharedString);
    cb_1!(on_changes_filter_changed, invoke_changes_filter_changed, changes_filter_changed, SharedString);
    cb_1!(on_create_file, invoke_create_file, create_file, SharedString);
    cb_0!(on_attach_preview_file, invoke_attach_preview_file, attach_preview_file);
    cb_0!(on_close_file_preview, invoke_close_file_preview, close_file_preview);
    cb_1!(on_open_in_explorer, invoke_open_in_explorer, open_in_explorer, SharedString);
    cb_1!(on_open_external, invoke_open_external, open_external, SharedString);
    cb_1!(on_open_workspace_html, invoke_open_workspace_html, open_workspace_html, SharedString);
    cb_1!(on_run_shell, invoke_run_shell, run_shell, SharedString);
    cb_0!(on_stop_shell, invoke_stop_shell, stop_shell);
    cb_1!(on_shell_history, invoke_shell_history, shell_history, i32);
    cb_1!(on_prompt_history, invoke_prompt_history, prompt_history, i32);
    cb_0!(on_clear_terminal, invoke_clear_terminal, clear_terminal);
    cb_0!(on_open_external_terminal, invoke_open_external_terminal, open_external_terminal);
    cb_0!(on_refresh_changes, invoke_refresh_changes, refresh_changes);
    cb_1!(on_select_changed_file, invoke_select_changed_file, select_changed_file, SharedString);
    cb_1!(on_toggle_changed_file, invoke_toggle_changed_file, toggle_changed_file, SharedString);
    cb_1!(on_select_palette, invoke_select_palette, select_palette, SharedString);
    cb_1!(on_toggle_light_theme, invoke_toggle_light_theme, toggle_light_theme, bool);
    cb_1!(on_set_density_compact, invoke_set_density_compact, set_density_compact, bool);
    cb_1!(on_set_high_contrast, invoke_set_high_contrast, set_high_contrast, bool);
    cb_2!(on_save_api_key, invoke_save_api_key, save_api_key, SharedString, SharedString);
    cb_0!(on_launch_auth_login, invoke_launch_auth_login, launch_auth_login);
    cb_0!(on_refresh_providers, invoke_refresh_providers, refresh_providers);
    cb_2!(on_add_mcp_server, invoke_add_mcp_server, add_mcp_server, SharedString, SharedString);
    cb_3!(on_add_mcp_server_typed, invoke_add_mcp_server_typed, add_mcp_server_typed, SharedString, SharedString, SharedString);
    cb_2!(on_toggle_mcp_server, invoke_toggle_mcp_server, toggle_mcp_server, SharedString, bool);
    cb_1!(on_remove_mcp_server, invoke_remove_mcp_server, remove_mcp_server, SharedString);
    cb_0!(on_refresh_mcp, invoke_refresh_mcp, refresh_mcp);
    cb_1!(on_configure_ai_browser_mcp, invoke_configure_ai_browser_mcp, configure_ai_browser_mcp, SharedString);
    cb_1!(on_browser_navigate, invoke_browser_navigate, browser_navigate, SharedString);
    cb_0!(on_browser_back, invoke_browser_back, browser_back);
    cb_0!(on_browser_forward, invoke_browser_forward, browser_forward);
    cb_0!(on_browser_reload, invoke_browser_reload, browser_reload);
    cb_1!(on_browser_sync_rect, invoke_browser_sync_rect, browser_sync_rect, SharedString);
    cb_0!(on_browser_open_devtools, invoke_browser_open_devtools, browser_open_devtools);
    cb_1!(on_search_settings, invoke_search_settings, search_settings, SharedString);
    cb_3!(on_create_skill, invoke_create_skill, create_skill, SharedString, SharedString, SharedString);
    cb_0!(on_restart_engine, invoke_restart_engine, restart_engine);
    cb_0!(on_allow_permission, invoke_allow_permission, allow_permission);
    cb_0!(on_allow_always_permission, invoke_allow_always_permission, allow_always_permission);
    cb_0!(on_reject_permission, invoke_reject_permission, reject_permission);
    cb_1!(on_answer_permission_option, invoke_answer_permission_option, answer_permission_option, SharedString);
    cb_2!(on_add_diff_comment, invoke_add_diff_comment, add_diff_comment, SharedString, SharedString);
    cb_1!(on_remove_diff_comment, invoke_remove_diff_comment, remove_diff_comment, SharedString);
    cb_1!(on_edit_user_message, invoke_edit_user_message, edit_user_message, SharedString);
    cb_2!(on_edit_user_turn, invoke_edit_user_turn, edit_user_turn, SharedString, i32);
    cb_1!(on_revert_turn, invoke_revert_turn, revert_turn, i32);
    cb_1!(on_checkout_new_branch, invoke_checkout_new_branch, checkout_new_branch, SharedString);
    cb_1!(on_switch_worktree, invoke_switch_worktree, switch_worktree, SharedString);
    cb_1!(on_remove_worktree, invoke_remove_worktree, remove_worktree, SharedString);
    cb_2!(on_stage_file, invoke_stage_file, stage_file, SharedString, bool);
    cb_1!(on_discard_file, invoke_discard_file, discard_file, SharedString);
    cb_1!(on_commit_staged, invoke_commit_staged, commit_staged, SharedString);
    cb_0!(on_toggle_diff_split_view, invoke_toggle_diff_split_view, toggle_diff_split_view);
    cb_2!(on_attach_pasted_image, invoke_attach_pasted_image, attach_pasted_image, SharedString, SharedString);
    cb_1!(on_pty_input, invoke_pty_input, pty_input, SharedString);
    cb_0!(on_pty_ctrl_c, invoke_pty_ctrl_c, pty_ctrl_c);
    cb_0!(on_pty_restart, invoke_pty_restart, pty_restart);
    cb_0!(on_pty_clear, invoke_pty_clear, pty_clear);
    cb_0!(on_pty_quote, invoke_pty_quote, pty_quote);
    cb_1!(on_set_turn_completion_badge, invoke_set_turn_completion_badge, set_turn_completion_badge, bool);
    cb_1!(on_set_desktop_notifications, invoke_set_desktop_notifications, set_desktop_notifications, bool);
    cb_0!(on_clear_notifications, invoke_clear_notifications, clear_notifications);
    cb_0!(on_mark_notifications_read, invoke_mark_notifications_read, mark_notifications_read);
    cb_1!(on_set_new_mcp_transport, invoke_set_new_mcp_transport, set_new_mcp_transport, SharedString);
    cb_2!(on_save_repo_instructions, invoke_save_repo_instructions, save_repo_instructions, SharedString, SharedString);
    cb_1!(on_answer_permission_text, invoke_answer_permission_text, answer_permission_text, SharedString);
    cb_1!(on_steer_turn, invoke_steer_turn, steer_turn, SharedString);
    cb_1!(on_open_app_folder, invoke_open_app_folder, open_app_folder, SharedString);
    cb_0!(on_check_for_updates, invoke_check_for_updates, check_for_updates);
    cb_0!(on_start_update_download, invoke_start_update_download, start_update_download);
    cb_0!(on_cancel_update_download, invoke_cancel_update_download, cancel_update_download);
    cb_0!(on_install_update_now, invoke_install_update_now, install_update_now);
    cb_0!(on_dismiss_update_modal, invoke_dismiss_update_modal, dismiss_update_modal);
    cb_0!(on_open_update_modal, invoke_open_update_modal, open_update_modal);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn dirty_tracking_and_ipc_roundtrip() {
        let ui = AppWindow::new().expect("AppWindow");
        assert!(ui.take_dirty_json().is_some());
        assert!(ui.take_dirty_json().is_none());

        ui.set_active_name("Fix bug".into());
        assert!(ui.render_script().expect("dirty").contains("Fix bug"));
        assert!(ui.take_dirty_json().is_none());

        let called = Rc::new(Cell::new(false));
        let called_clone = called.clone();
        ui.on_send_composer(move |msg| {
            if msg == "hello world" {
                called_clone.set(true);
            }
        });
        ui.dispatch_ipc_json(r#"{"type":"set","prop":"settingsOpen","value":true}"#)
            .expect("set prop");
        assert!(ui.get_settings_open());
        ui.dispatch_ipc_json(r#"{"type":"call","name":"send_composer","args":["hello world"]}"#)
            .expect("call cb");
        assert!(called.get());

        let switched_tab = Rc::new(std::cell::Cell::new(-1));
        let switched_clone = switched_tab.clone();
        ui.on_switch_right_tab(move |t| switched_clone.set(t));
        ui.dispatch_ipc_json(r#"{"type":"call","name":"select_right_tab","args":[4]}"#)
            .expect("select_right_tab");
        assert_eq!(switched_tab.get(), 4);

        let previewed = Rc::new(RefCell::new(String::new()));
        let previewed_clone = previewed.clone();
        ui.on_preview_attachment_copy(move |p| *previewed_clone.borrow_mut() = p.to_string());
        ui.dispatch_ipc_json(
            r#"{"type":"call","name":"preview_attachment_copy","args":["C:\\tmp\\notes.txt"]}"#,
        )
        .expect("preview_attachment_copy");
        assert_eq!(previewed.borrow().as_str(), "C:\\tmp\\notes.txt");

        let closed = Rc::new(Cell::new(false));
        let closed_clone = closed.clone();
        ui.on_close_attachment_preview(move || closed_clone.set(true));
        ui.dispatch_ipc_json(r#"{"type":"call","name":"close_attachment_preview","args":[]}"#)
            .expect("close_attachment_preview");
        assert!(closed.get());

        ui.dispatch_ipc_json(
            r#"{"type":"set","prop":"attachmentPreviewOpen","value":true}"#,
        )
        .expect("set attachmentPreviewOpen");
        assert!(ui.get_attachment_preview_open());

        let dropped = Rc::new(RefCell::new(String::new()));
        let dropped_clone = dropped.clone();
        ui.on_attach_dropped_file(move |p| *dropped_clone.borrow_mut() = p.to_string());
        ui.dispatch_ipc_json(
            r#"{"type":"call","name":"attach_dropped_file","args":["C:\\tmp\\a@b.txt"]}"#,
        )
        .expect("attach_dropped_file");
        assert_eq!(dropped.borrow().as_str(), "C:\\tmp\\a@b.txt");

        let edited_turn = Rc::new(Cell::new(-1));
        let edited_turn_clone = edited_turn.clone();
        ui.on_edit_user_turn(move |_txt, tid| edited_turn_clone.set(tid));
        ui.dispatch_ipc_json(
            r#"{"type":"call","name":"edit_user_message","args":["yes", 7]}"#,
        )
        .expect("edit_user_message with turnId");
        assert_eq!(edited_turn.get(), 7);
    }
}
