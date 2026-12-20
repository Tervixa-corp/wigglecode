//! Read the workstation settings the existing app already writes.
//!
//! The file is `%USERPROFILE%\.wiggle\settings.json` (override with
//! `WIGGLE_CONFIG_DIR`), the same schema `server/settings.mjs` owns. Phase 1
//! only reads: the renderer still owns the file, so nothing here can corrupt it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The subset of `~/.wiggle/settings.json` the native shell needs to look right
/// and to describe itself in the status bar.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Colour scheme: graphite (default), obsidian, midnight, light, porcelain.
    pub theme: String,
    /// `classic` or `modern` — which shell the user picked.
    pub ui_theme: String,
    /// Premium palette id, modern shell only (`wiggle` is the default).
    pub ui_palette: String,
    /// Classic tab layout: `vertical`, `horizontal` or `inbox`.
    pub tab_layout: String,
    /// Sidebar grouping: `grouped` (recency bands) or `list`.
    pub sidebar_organize: String,
    /// `comfortable` or `compact` row pitch.
    pub density: String,
    /// `software` or `knowledge`.
    pub interface_layout: String,
    /// `default` or `strong`.
    pub contrast: String,
    pub ui_zoom: i64,
    pub ui_font: String,
    /// `suggest` (ask per policy), `auto` (auto-approve safe/session requests), or `turbo` (auto-approve commands).
    pub approval_mode: String,
    /// Enable automatic early compaction before hitting full model context limit.
    pub auto_compact: bool,
    /// Trigger compaction once estimated context utilization reaches this % (default 80%).
    pub auto_compact_threshold: i64,
    /// Max hours for Persistent Mode runs (`0` = Unlimited, default `48`).
    pub persistent_max_hours: i64,
    /// Auto-approve safe workspace tools while Persistent Mode is active.
    pub persistent_auto_approve: bool,
    /// Prevent Windows from sleeping while Persistent Mode is actively running.
    pub persistent_keep_awake: bool,
    /// Show the animated startup splash screen when launching the app.
    pub show_splash_screen: bool,
    pub daily_date: String,
    pub daily_secs: u64,
    pub show_changed_files: bool,
    pub recent_workspaces: Vec<String>,
    pub pinned_projects: Vec<String>,
    pub collapsed_projects: Vec<String>,
    pub provider_id: String,
    pub model: String,
    pub effort: String,
    pub chat_model: String,
    pub chat_effort: String,
    pub notifications_badge: bool,
    pub desktop_notifications: bool,
    pub diff_split_view: bool,
    pub last_workspace: String,
    /// Provider ids that have a stored key. Values never leave the file.
    pub key_status: BTreeMap<String, bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "graphite".into(),
            ui_theme: "modern".into(),
            ui_palette: "wiggle".into(),
            tab_layout: "horizontal".into(),
            sidebar_organize: "grouped".into(),
            density: "comfortable".into(),
            interface_layout: "software".into(),
            contrast: "default".into(),
            ui_zoom: 100,
            ui_font: "inter".into(),
            approval_mode: "suggest".into(),
            auto_compact: true,
            auto_compact_threshold: 80,
            persistent_max_hours: 48,
            persistent_auto_approve: true,
            persistent_keep_awake: true,
            show_splash_screen: true,
            daily_date: String::new(),
            daily_secs: 0,
            show_changed_files: true,
            recent_workspaces: Vec::new(),
            pinned_projects: Vec::new(),
            collapsed_projects: Vec::new(),
            provider_id: String::new(),
            model: String::new(),
            effort: String::new(),
            chat_model: String::new(),
            chat_effort: String::new(),
            notifications_badge: true,
            desktop_notifications: false,
            diff_split_view: false,
            last_workspace: String::new(),
            key_status: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Read settings, falling back to the documented defaults when the file is
    /// missing, unreadable or partial. Never creates or rewrites the file.
    pub fn load() -> Self {
        let path = settings_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        let mut settings = Self::default();
        settings.read_from(&value);
        settings
    }

    /// Persist user-editable fields back to `settings.json`, preserving any
    /// unrelated keys already on disk.
    pub fn save(&self) -> std::io::Result<()> {
        let path = settings_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut root = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
            .unwrap_or_default();
        root.insert("theme".into(), Value::String(self.theme.clone()));
        root.insert("uiTheme".into(), Value::String(self.ui_theme.clone()));
        root.insert("uiPalette".into(), Value::String(self.ui_palette.clone()));
        root.insert("density".into(), Value::String(self.density.clone()));
        root.insert("contrast".into(), Value::String(self.contrast.clone()));
        root.insert(
            "approvalMode".into(),
            Value::String(self.approval_mode.clone()),
        );
        root.insert("autoCompact".into(), Value::Bool(self.auto_compact));
        root.insert(
            "autoCompactThreshold".into(),
            Value::Number(self.auto_compact_threshold.clamp(50, 95).into()),
        );
        root.insert(
            "persistentMaxHours".into(),
            Value::Number(self.persistent_max_hours.clamp(0, 720).into()),
        );
        root.insert(
            "persistentAutoApprove".into(),
            Value::Bool(self.persistent_auto_approve),
        );
        root.insert(
            "persistentKeepAwake".into(),
            Value::Bool(self.persistent_keep_awake),
        );
        root.insert(
            "showSplashScreen".into(),
            Value::Bool(self.show_splash_screen),
        );
        root.insert("dailyDate".into(), Value::String(self.daily_date.clone()));
        root.insert("dailySecs".into(), Value::Number(self.daily_secs.into()));
        root.insert(
            "showChangedFiles".into(),
            Value::Bool(self.show_changed_files),
        );
        root.insert("uiZoom".into(), Value::Number(self.ui_zoom.into()));
        root.insert("model".into(), Value::String(self.model.clone()));
        root.insert("effort".into(), Value::String(self.effort.clone()));
        root.insert("chatModel".into(), Value::String(self.chat_model.clone()));
        root.insert("chatEffort".into(), Value::String(self.chat_effort.clone()));
        root.insert(
            "notificationsBadge".into(),
            Value::Bool(self.notifications_badge),
        );
        root.insert(
            "desktopNotifications".into(),
            Value::Bool(self.desktop_notifications),
        );
        root.insert("diffSplitView".into(), Value::Bool(self.diff_split_view));
        root.insert("providerId".into(), Value::String(self.provider_id.clone()));
        root.insert(
            "lastWorkspace".into(),
            Value::String(self.last_workspace.clone()),
        );
        root.insert(
            "recentWorkspaces".into(),
            Value::Array(
                self.recent_workspaces
                    .iter()
                    .map(|w| Value::String(w.clone()))
                    .collect(),
            ),
        );
        root.insert(
            "pinnedProjects".into(),
            Value::Array(
                self.pinned_projects
                    .iter()
                    .map(|w| Value::String(w.clone()))
                    .collect(),
            ),
        );
        root.insert(
            "collapsedProjects".into(),
            Value::Array(
                self.collapsed_projects
                    .iter()
                    .map(|w| Value::String(w.clone()))
                    .collect(),
            ),
        );
        let body = serde_json::to_vec_pretty(&Value::Object(root))
            .map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, &path)
    }

    fn read_from(&mut self, value: &Value) {
        self.theme = text(value, "theme").unwrap_or(self.theme.clone());
        self.ui_theme = text(value, "uiTheme").unwrap_or(self.ui_theme.clone());
        let loaded_palette = text(value, "uiPalette").unwrap_or_else(|| self.ui_palette.clone());
        self.ui_palette = if loaded_palette.ends_with("-light") {
            "wiggle-light".into()
        } else if matches!(loaded_palette.as_str(), "wiggle" | "wiggle-light") {
            loaded_palette
        } else {
            "wiggle".into()
        };
        self.tab_layout = text(value, "tabLayout").unwrap_or(self.tab_layout.clone());
        self.sidebar_organize =
            text(value, "sidebarOrganize").unwrap_or(self.sidebar_organize.clone());
        self.density = text(value, "density").unwrap_or(self.density.clone());
        self.interface_layout =
            text(value, "interfaceLayout").unwrap_or(self.interface_layout.clone());
        self.contrast = text(value, "contrast").unwrap_or(self.contrast.clone());
        self.ui_font = text(value, "uiFont").unwrap_or(self.ui_font.clone());
        if let Some(am) = text(value, "approvalMode") {
            let norm = am.trim().to_ascii_lowercase();
            self.approval_mode = match norm.as_str() {
                "turbo" => "turbo".into(),
                "auto" => "auto".into(),
                _ => "suggest".into(),
            };
        }
        if let Some(ac) = value.get("autoCompact").and_then(Value::as_bool) {
            self.auto_compact = ac;
        }
        if let Some(pct) = value.get("autoCompactThreshold").and_then(Value::as_i64) {
            self.auto_compact_threshold = pct.clamp(50, 95);
        }
        if let Some(hrs) = value.get("persistentMaxHours").and_then(Value::as_i64) {
            self.persistent_max_hours = hrs.clamp(0, 720);
        }
        if let Some(aa) = value.get("persistentAutoApprove").and_then(Value::as_bool) {
            self.persistent_auto_approve = aa;
        }
        if let Some(ka) = value.get("persistentKeepAwake").and_then(Value::as_bool) {
            self.persistent_keep_awake = ka;
        }
        if let Some(ss) = value.get("showSplashScreen").and_then(Value::as_bool) {
            self.show_splash_screen = ss;
        }
        self.daily_date = text(value, "dailyDate").unwrap_or_default();
        if let Some(ds) = value.get("dailySecs").and_then(Value::as_u64) {
            self.daily_secs = ds;
        }
        if let Some(show) = value.get("showChangedFiles").and_then(Value::as_bool) {
            self.show_changed_files = show;
        }
        if let Some(arr) = value.get("recentWorkspaces").and_then(Value::as_array) {
            self.recent_workspaces = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|p| !p.is_empty() && !is_unassigned_workspace(Path::new(p)))
                .collect();
        }
        if let Some(arr) = value.get("pinnedProjects").and_then(Value::as_array) {
            self.pinned_projects = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|p| !p.is_empty())
                .collect();
        }
        if let Some(arr) = value.get("collapsedProjects").and_then(Value::as_array) {
            self.collapsed_projects = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|p| !p.is_empty())
                .collect();
        }
        self.provider_id = text(value, "providerId").unwrap_or_default();
        self.model = text(value, "model").unwrap_or_default();
        self.effort = text(value, "effort").unwrap_or_default();
        self.chat_model = text(value, "chatModel").unwrap_or_default();
        self.chat_effort = text(value, "chatEffort").unwrap_or_default();
        if let Some(nb) = value.get("notificationsBadge").and_then(Value::as_bool) {
            self.notifications_badge = nb;
        }
        if let Some(dn) = value.get("desktopNotifications").and_then(Value::as_bool) {
            self.desktop_notifications = dn;
        }
        if let Some(sv) = value.get("diffSplitView").and_then(Value::as_bool) {
            self.diff_split_view = sv;
        }
        let raw_last = text(value, "lastWorkspace").unwrap_or_default();
        self.last_workspace = if !raw_last.is_empty() && is_unassigned_workspace(Path::new(&raw_last)) {
            String::new()
        } else {
            raw_last
        };
        if let Some(zoom) = value.get("uiZoom").and_then(Value::as_i64) {
            self.ui_zoom = zoom.clamp(50, 250);
        }
        if let Some(status) = value.get("keyStatus").and_then(Value::as_object) {
            for (key, present) in status {
                self.key_status
                    .insert(key.clone(), present.as_bool().unwrap_or(false));
            }
        }
    }

    /// Which of the two shells is active: `classic` or `modern`.
    #[allow(dead_code)]
    pub fn shell(&self) -> &str {
        if self.ui_theme == "modern" {
            "modern"
        } else {
            "classic"
        }
    }

    #[allow(dead_code)]
    pub fn is_compact(&self) -> bool {
        self.density == "compact"
    }

    /// `0` vertical, `1` horizontal, `2` inbox.
    #[allow(dead_code)]
    pub fn layout_mode(&self) -> i32 {
        match self.tab_layout.as_str() {
            "horizontal" => 1,
            "inbox" => 2,
            _ => 0,
        }
    }

    pub fn groups_sessions(&self) -> bool {
        self.sidebar_organize != "list"
    }

    /// Provider and model for the status bar, e.g. `anthropic · claude-sonnet-4`.
    pub fn model_label(&self) -> String {
        match (self.provider_id.is_empty(), self.model.is_empty()) {
            (true, true) => "no provider configured".to_string(),
            (true, false) => self.model.clone(),
            (false, true) => self.provider_id.clone(),
            (false, false) => format!("{} · {}", self.provider_id, self.model),
        }
    }

    /// Returns true only when the user has explicitly created or selected a real
    /// project folder (never a system dir, install dir, or bare home directory).
    pub fn has_explicit_project(&self) -> bool {
        let last = self.last_workspace.trim();
        if !last.is_empty() {
            let p = Path::new(last);
            if p.is_dir() && !is_unassigned_workspace(p) {
                return true;
            }
        }
        self.recent_workspaces.iter().any(|w| {
            let trimmed = w.trim();
            if trimmed.is_empty() {
                return false;
            }
            let p = Path::new(trimmed);
            p.is_dir() && !is_unassigned_workspace(p)
        })
    }

    /// Workspace path shown in the sidebar header. Avoids Windows system dirs
    /// (e.g. `C:\Windows\System32` when launched from shortcuts), falling back
    /// cleanly to the most recent project or the user's home/Downloads folder.
    pub fn workspace(&self) -> PathBuf {
        if !self.last_workspace.is_empty() {
            let candidate = PathBuf::from(&self.last_workspace);
            if candidate.is_dir() && !is_unassigned_workspace(&candidate) {
                return candidate;
            }
        }
        for recent in &self.recent_workspaces {
            let candidate = PathBuf::from(recent);
            if candidate.is_dir() && !is_unassigned_workspace(&candidate) {
                return candidate;
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            if cwd.is_dir() && !is_unassigned_workspace(&cwd) {
                return cwd;
            }
        }
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        if let Some(h) = home {
            let dl = h.join("Downloads");
            if dl.is_dir() {
                return dl;
            }
            if h.is_dir() {
                return h;
            }
        }
        PathBuf::from(".")
    }

    /// Short workspace name for the header row.
    pub fn workspace_name(&self) -> String {
        let workspace = self.workspace();
        workspace
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| workspace.display().to_string())
    }
}

pub fn is_bare_home_dir(p: &Path) -> bool {
    let norm = |path: &Path| {
        path.to_string_lossy()
            .to_ascii_lowercase()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string()
    };
    let target = norm(p);
    if target.is_empty() {
        return false;
    }
    for var in ["USERPROFILE", "HOME"] {
        if let Some(val) = std::env::var_os(var) {
            if target == norm(Path::new(&val)) {
                return true;
            }
        }
    }
    false
}

pub fn is_unassigned_workspace(p: &Path) -> bool {
    is_system_workspace(p) || is_bare_home_dir(p)
}

/// Default parent directory where new projects created "From scratch" live when
/// the user does not pick a custom parent folder.
pub fn default_projects_root() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let docs = home.join("Documents");
    if docs.is_dir() {
        return docs.join("Wiggle Projects");
    }
    home.join("Wiggle Projects")
}

fn is_system_workspace(p: &Path) -> bool {
    let lower = p.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let trimmed = lower.trim_end_matches('\\');
    if trimmed == "c:\\windows"
        || trimmed.starts_with("c:\\windows\\")
        || trimmed.contains("\\system32")
        || trimmed.contains("\\syswow64")
        || trimmed.starts_with("c:\\program files")
        || trimmed.ends_with("\\appdata\\local\\programs\\tervixa wiggle")
        || trimmed.contains("\\appdata\\local\\programs\\tervixa wiggle\\")
        || trimmed.ends_with("\\appdata\\local\\programs\\wiggle")
        || trimmed.contains("\\appdata\\local\\programs\\wiggle\\")
        || trimmed.ends_with("\\appdata\\local\\programs\\wigglecode")
        || trimmed.contains("\\appdata\\local\\programs\\wigglecode\\")
    {
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let exe_dir = dir.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
            let exe_trimmed = exe_dir.trim_end_matches('\\');
            if exe_trimmed.contains("\\programs\\")
                && (trimmed == exe_trimmed || trimmed.starts_with(&format!("{exe_trimmed}\\")))
            {
                return true;
            }
        }
    }
    false
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|text| !text.is_empty())
}

/// The config directory shared with the existing app.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("WIGGLE_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".wiggle")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// True when the file exists, so the shell can tell the user it is reading the
/// same settings the rest of the app uses.
#[allow(dead_code)]
pub fn settings_available() -> bool {
    Path::new(&settings_path()).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_compact_defaults_and_clamps() {
        let mut s = Settings::default();
        assert!(s.auto_compact);
        assert_eq!(s.auto_compact_threshold, 80);

        let v = serde_json::json!({
            "autoCompact": false,
            "autoCompactThreshold": 42
        });
        s.read_from(&v);
        assert!(!s.auto_compact);
        assert_eq!(s.auto_compact_threshold, 50);

        let v2 = serde_json::json!({
            "autoCompact": true,
            "autoCompactThreshold": 99
        });
        s.read_from(&v2);
        assert!(s.auto_compact);
        assert_eq!(s.auto_compact_threshold, 95);
    }

    #[test]
    fn rejects_windows_system32_as_workspace() {
        assert!(is_system_workspace(Path::new(r"C:\WINDOWS\system32")));
        assert!(is_system_workspace(Path::new(r"C:\Windows\SysWOW64")));
        assert!(is_system_workspace(Path::new(r"C:\Users\Remya\AppData\Local\Programs\Tervixa Wiggle")));
        assert!(is_system_workspace(Path::new(r"C:\Users\Remya\AppData\Local\Programs\Wiggle")));
        assert!(is_system_workspace(Path::new(r"C:\Users\Remya\AppData\Local\Programs\wigglecode")));
        assert!(!is_system_workspace(Path::new(r"C:\Users\Remya\Downloads\wiggle-ai")));
    }

    #[test]
    fn bare_home_dir_is_not_treated_as_explicit_project() {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .expect("home env var");
        let home_str = PathBuf::from(&home).display().to_string();
        assert!(is_bare_home_dir(Path::new(&home_str)));
        assert!(is_unassigned_workspace(Path::new(&home_str)));

        let mut s = Settings::default();
        s.read_from(&serde_json::json!({
            "lastWorkspace": home_str,
            "recentWorkspaces": [home_str]
        }));
        assert!(s.last_workspace.is_empty());
        assert!(s.recent_workspaces.is_empty());
        assert!(!s.has_explicit_project());
    }

    #[test]
    fn chat_prefs_and_approval_modes_roundtrip() {
        let mut s = Settings::default();
        let v = serde_json::json!({
            "approvalMode": "TURBO",
            "chatModel": "kilo-auto/free",
            "chatEffort": "low"
        });
        s.read_from(&v);
        assert_eq!(s.approval_mode, "turbo");
        assert_eq!(s.chat_model, "kilo-auto/free");
        assert_eq!(s.chat_effort, "low");

        s.read_from(&serde_json::json!({ "approvalMode": "unknown" }));
        assert_eq!(s.approval_mode, "suggest");
    }
}
