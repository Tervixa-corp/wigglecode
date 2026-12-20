//! The session list, synced with OpenCode ACP `session/list` and persisted
//! locally at `%USERPROFILE%\.wiggle\sessions.json`.

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::settings::config_dir;

pub const MAX_SESSIONS: usize = 64;

fn evict_oldest_if_full(sessions: &mut Vec<Session>, protected: &HashSet<String>) {
    while sessions.len() >= MAX_SESSIONS {
        let candidate = sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| !protected.contains(&s.id))
            .min_by_key(|(_, s)| s.updated_at)
            .map(|(i, _)| i)
            .or_else(|| {
                sessions
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.updated_at)
                    .map(|(i, _)| i)
            });
        match candidate {
            Some(index) => {
                sessions.remove(index);
            }
            None => break,
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Convert the engine's ISO-8601 `updatedAt` (e.g. `2026-11-27T18:04:12.000Z`)
/// into the millisecond stamps this store uses.
///
/// Without it every listed session reached `upsert_opencode` with `0`, so a
/// session that was actively used never rose in the list and the 30-session cap
/// evicted whichever one happened to be first.
pub fn iso_to_epoch_millis(value: &str) -> Option<i64> {
    if value.len() < 19 {
        return None;
    }
    let part = |from: usize, to: usize| value.get(from..to)?.parse::<i64>().ok();
    let year = part(0, 4)?;
    let month = part(5, 7)?;
    let day = part(8, 10)?;
    let hour = part(11, 13)?;
    let minute = part(14, 16)?;
    let second = part(17, 19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days from civil date (Howard Hinnant's algorithm), valid for any year.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let year_of_era = y - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let millis = value
        .get(20..23)
        .and_then(|fraction| fraction.parse::<i64>().ok())
        .unwrap_or(0);
    Some((days * 86_400 + hour * 3_600 + minute * 60 + second) * 1_000 + millis)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredBlock {
    pub id: String,
    pub kind: i32,
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub file_path: String,
    pub body: String,
    pub failed: bool,
    pub diff_added: i32,
    pub diff_removed: i32,
    pub turn_id: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChatArtifact {
    pub id: String,
    pub title: String,
    /// One of `"html"`, `"svg"`, `"mermaid"`, `"markdown"`, `"csv"`, `"json"`.
    pub kind: String,
    pub content: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WebSource {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub snippet: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FollowupSuggestion {
    pub label: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub is_opencode: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub unread: bool,
    /// Per-session mode: `""` (unset), `"code"`, or `"chat"`.
    #[serde(default)]
    pub workspace_mode: String,
    /// Serialized Fast Chat turn history for session/restart persistence.
    #[serde(default)]
    pub fast_chat_history: Vec<crate::engine::fast_chat::SavedChatMessage>,
    /// In-memory snapshot artifacts created in Chat mode (never written to user disk).
    #[serde(default)]
    pub artifacts: Vec<ChatArtifact>,
    /// Real cited web sources collected during Chat web_search / web_fetch calls.
    #[serde(default)]
    pub web_sources: Vec<WebSource>,
    /// Model-generated contextual follow-up chips for the latest turn.
    #[serde(default)]
    pub followups: Vec<FollowupSuggestion>,
    /// Persisted thumbs up/down feedback keyed by transcript block id.
    #[serde(default)]
    pub block_feedback: std::collections::BTreeMap<String, i32>,
    #[serde(default)]
    pub messages: Vec<Value>,
}

impl Session {
    /// Resolve whether this session belongs to Chat mode (`Some(true)`),
    /// Code mode (`Some(false)`), or is an untouched placeholder (`None`).
    pub fn resolved_workspace_mode(&self) -> Option<bool> {
        if self.workspace_mode.eq_ignore_ascii_case("chat") {
            Some(true)
        } else if self.workspace_mode.eq_ignore_ascii_case("code") {
            Some(false)
        } else if !self.fast_chat_history.is_empty() {
            Some(true)
        } else if self.is_opencode || !self.messages.is_empty() {
            Some(false)
        } else {
            None
        }
    }

    pub fn store_blocks(&mut self, blocks: &[StoredBlock]) {
        self.messages = blocks
            .iter()
            .filter_map(|b| serde_json::to_value(b).ok())
            .collect();
    }

    pub fn load_blocks(&self) -> Vec<StoredBlock> {
        self.messages
            .iter()
            .filter_map(|v| serde_json::from_value::<StoredBlock>(v.clone()).ok())
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    sessions: Vec<Session>,
}

pub struct SessionStore {
    path: PathBuf,
    pub sessions: Vec<Session>,
}

pub fn is_auto_placeholder_title(title: &str) -> bool {
    let n = title.trim();
    n.is_empty()
        || n == "New chat"
        || n == "Untitled session"
        || n == "New session"
        || n.starts_with("New session - ")
        || n.starts_with("Session ")
}

fn is_named_auto_clutter(title: &str) -> bool {
    let n = title.trim();
    n.is_empty()
        || n == "Untitled session"
        || n == "New session"
        || n.starts_with("New session - ")
        || n.starts_with("Session ")
}

fn is_untouched_placeholder(session: &Session) -> bool {
    session.messages.is_empty()
        && session.fast_chat_history.is_empty()
        && is_auto_placeholder_title(&session.name)
}

fn dedup_untouched_placeholders(mut sessions: Vec<Session>) -> Vec<Session> {
    sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    let mut seen_empty_cwds = std::collections::HashSet::new();
    sessions.retain(|s| {
        if !s.archived && is_untouched_placeholder(s) {
            seen_empty_cwds.insert(s.cwd.to_ascii_lowercase())
        } else {
            true
        }
    });
    sessions.reverse();
    sessions
}

impl SessionStore {
    pub fn load() -> Self {
        let path = sessions_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(file) = serde_json::from_str::<SessionFile>(&text) {
                let sessions: Vec<Session> = file
                    .sessions
                    .into_iter()
                    .filter(|session| {
                        (session.is_opencode
                            || !session.messages.is_empty()
                            || !session.fast_chat_history.is_empty()
                            || session.updated_at > session.created_at)
                            && !(!session.archived
                                && session.messages.is_empty()
                                && session.fast_chat_history.is_empty()
                                && is_named_auto_clutter(&session.name))
                    })
                    .collect();
                let sessions = dedup_untouched_placeholders(sessions);
                return Self { path, sessions };
            }
        }
        Self {
            path,
            sessions: Vec::new(),
        }
    }

    pub fn prune_auto_placeholders(&mut self, keep_ids: &HashSet<String>) {
        self.sessions.retain(|s| {
            keep_ids.contains(&s.id)
                || s.archived
                || !s.messages.is_empty()
                || !s.fast_chat_history.is_empty()
                || !is_named_auto_clutter(&s.name)
        });
        let mut seen_empty_cwds = std::collections::HashSet::new();
        let mut order: Vec<(usize, i64)> = self
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.updated_at))
            .collect();
        order.sort_by_key(|&(_, ts)| std::cmp::Reverse(ts));
        let mut drop_idx = std::collections::HashSet::new();
        for (i, _) in order {
            let s = &self.sessions[i];
            if !s.archived && is_untouched_placeholder(s) {
                let cwd_key = s.cwd.to_ascii_lowercase();
                if keep_ids.contains(&s.id) {
                    seen_empty_cwds.insert(cwd_key);
                } else if !seen_empty_cwds.insert(cwd_key) {
                    drop_idx.insert(i);
                }
            }
        }
        if !drop_idx.is_empty() {
            let mut idx = 0usize;
            self.sessions.retain(|_| {
                let keep = !drop_idx.contains(&idx);
                idx += 1;
                keep
            });
        }
    }

    pub fn upsert_opencode_protected(
        &mut self,
        id: &str,
        title: &str,
        cwd: &str,
        updated_at: i64,
        protected: &HashSet<String>,
    ) -> usize {
        if let Some(pos) = self.sessions.iter().position(|s| s.id == id) {
            let incoming = title.trim();
            if !incoming.is_empty()
                && (!is_auto_placeholder_title(incoming)
                    || self.sessions[pos].name.trim().is_empty())
            {
                self.sessions[pos].name = incoming.to_string();
            }
            if !cwd.is_empty() {
                self.sessions[pos].cwd = cwd.to_string();
            }
            if updated_at > self.sessions[pos].updated_at {
                self.sessions[pos].updated_at = updated_at;
            }
            self.sessions[pos].is_opencode = true;
            return pos;
        }
        evict_oldest_if_full(&mut self.sessions, protected);
        let stamp = if updated_at > 0 { updated_at } else { now() };
        let clean_title = if title.trim().is_empty() {
            "New chat".to_string()
        } else {
            title.trim().to_string()
        };
        self.sessions.push(Session {
            id: id.to_string(),
            name: clean_title,
            created_at: stamp,
            updated_at: stamp,
            cwd: cwd.to_string(),
            is_opencode: true,
            archived: false,
            pinned: false,
            unread: false,
            workspace_mode: String::new(),
            fast_chat_history: Vec::new(),
            artifacts: Vec::new(),
            web_sources: Vec::new(),
            followups: Vec::new(),
            block_feedback: std::collections::BTreeMap::new(),
            messages: Vec::new(),
        });
        self.sessions.len() - 1
    }

    #[allow(dead_code)]
    pub fn create(&mut self) -> usize {
        self.create_in_workspace("")
    }

    pub fn create_in_workspace(&mut self, cwd: &str) -> usize {
        self.create_in_workspace_protected(cwd, &HashSet::new())
    }

    pub fn create_in_workspace_protected(
        &mut self,
        cwd: &str,
        protected: &HashSet<String>,
    ) -> usize {
        evict_oldest_if_full(&mut self.sessions, protected);
        let stamp = now();
        let mut candidate = format!("s{stamp}");
        let mut bump = 1u64;
        while self.sessions.iter().any(|s| s.id == candidate) {
            candidate = format!("s{stamp}_{bump}");
            bump += 1;
        }
        self.sessions.push(Session {
            id: candidate,
            name: "New chat".to_string(),
            created_at: stamp,
            updated_at: stamp,
            cwd: cwd.to_string(),
            is_opencode: false,
            archived: false,
            pinned: false,
            unread: false,
            workspace_mode: String::new(),
            fast_chat_history: Vec::new(),
            artifacts: Vec::new(),
            web_sources: Vec::new(),
            followups: Vec::new(),
            block_feedback: std::collections::BTreeMap::new(),
            messages: Vec::new(),
        });
        self.sessions.len() - 1
    }

    pub fn toggle_archive(&mut self, index: usize) -> bool {
        if let Some(session) = self.sessions.get_mut(index) {
            session.archived = !session.archived;
            session.updated_at = now();
            return session.archived;
        }
        false
    }

    pub fn rename(&mut self, index: usize, name: &str) {
        if let Some(session) = self.sessions.get_mut(index) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                session.name = trimmed.to_string();
                session.updated_at = now();
            }
        }
    }

    pub fn touch(&mut self, index: usize, fallback_title: Option<&str>) {
        if let Some(session) = self.sessions.get_mut(index) {
            session.updated_at = now();
            if let Some(title) = fallback_title {
                let is_generic = session.name == "New chat"
                    || session.name.starts_with("New session")
                    || session.name.starts_with("Session ");
                if is_generic && !title.trim().is_empty() {
                    let preview: String = title.trim().chars().take(42).collect();
                    session.name = preview;
                }
            }
        }
    }

    pub fn delete(&mut self, index: usize) {
        if index < self.sessions.len() {
            self.sessions.remove(index);
        }
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = SessionFile {
            version: 1,
            sessions: self.sessions.clone(),
        };
        let body = serde_json::to_vec_pretty(&file)
            .map_err(io::Error::other)?;
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(&temporary, body)?;
        std::fs::rename(&temporary, &self.path)
    }

    #[cfg(test)]
    pub(crate) fn for_test(path: PathBuf, sessions: Vec<Session>) -> Self {
        Self { path, sessions }
    }
}

pub fn sessions_path() -> PathBuf {
    config_dir().join("sessions.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_timestamps_convert_to_epoch_millis() {
        assert_eq!(iso_to_epoch_millis("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(iso_to_epoch_millis("1970-01-01T00:00:01Z"), Some(1_000));
        assert_eq!(
            iso_to_epoch_millis("2024-02-29T12:34:56.789Z"),
            Some(1_709_210_096_789)
        );
        // Timezone suffixes are ignored on purpose: OpenCode writes UTC `Z`.
        assert_eq!(
            iso_to_epoch_millis("2024-02-29T12:34:56.789+05:30"),
            Some(1_709_210_096_789)
        );
    }

    #[test]
    fn iso_timestamps_reject_junk() {
        assert_eq!(iso_to_epoch_millis(""), None);
        assert_eq!(iso_to_epoch_millis("not-a-timestamp"), None);
        assert_eq!(iso_to_epoch_millis("2024-13-01T00:00:00Z"), None);
        assert_eq!(iso_to_epoch_millis("2024-01-01T24:00:00Z"), None);
    }

    #[test]
    fn create_rename_delete_round_trip() {
        let dir = std::env::temp_dir().join(format!("wiggle-ui-sessions-{}", std::process::id()));
        let path = dir.join("sessions.json");
        let mut store = SessionStore::for_test(
            path.clone(),
            vec![Session {
                id: "s0".into(),
                name: "first".into(),
                created_at: 1,
                updated_at: 1,
                cwd: String::new(),
                is_opencode: false,
                archived: false,
            pinned: false,
            unread: false,
                workspace_mode: String::new(),
                fast_chat_history: Vec::new(),
                artifacts: Vec::new(),
                web_sources: Vec::new(),
                followups: Vec::new(),
                block_feedback: std::collections::BTreeMap::new(),
                messages: Vec::new(),
            }],
        );

        let index = store.create();
        assert_eq!(index, 1);
        store.rename(index, "renamed");
        store.save().expect("save");

        let text = std::fs::read_to_string(&path).expect("read back");
        let file: SessionFile = serde_json::from_str(&text).expect("parse");
        assert_eq!(file.sessions.len(), 2);
        assert_eq!(file.sessions[1].name, "renamed");

        store.delete(0);
        store.save().expect("save again");
        let text = std::fs::read_to_string(&path).expect("read back");
        let file: SessionFile = serde_json::from_str(&text).expect("parse");
        assert_eq!(file.sessions.len(), 1);
        assert_eq!(file.sessions[0].name, "renamed");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_keeps_cap_sessions() {
        let dir = std::env::temp_dir().join(format!("wiggle-ui-cap-{}", std::process::id()));
        let path = dir.join("sessions.json");
        let seeded: Vec<Session> = (0..MAX_SESSIONS)
            .map(|i| Session {
                id: format!("s{i}"),
                name: format!("filler {i}"),
                created_at: i as i64,
                updated_at: i as i64,
                cwd: String::new(),
                is_opencode: false,
                archived: false,
            pinned: false,
            unread: false,
                workspace_mode: String::new(),
                fast_chat_history: Vec::new(),
                artifacts: Vec::new(),
                web_sources: Vec::new(),
                followups: Vec::new(),
                block_feedback: std::collections::BTreeMap::new(),
                messages: Vec::new(),
            })
            .collect();
        let mut store = SessionStore::for_test(path.clone(), seeded);

        store.create();
        store.save().expect("save");

        let text = std::fs::read_to_string(&path).expect("read back");
        let file: SessionFile = serde_json::from_str(&text).expect("parse");
        assert_eq!(file.sessions.len(), MAX_SESSIONS, "cap holds at max");
        assert!(!file.sessions.iter().any(|s| s.id == "s0"));
        assert!(file
            .sessions
            .iter()
            .any(|s| s.id == format!("s{}", MAX_SESSIONS - 1)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dedups_untouched_placeholder_clutter() {
        let mk = |id: &str, name: &str, cwd: &str, ts: i64| Session {
            id: id.into(),
            name: name.into(),
            created_at: ts,
            updated_at: ts,
            cwd: cwd.into(),
            is_opencode: true,
            archived: false,
            pinned: false,
            unread: false,
            workspace_mode: String::new(),
            fast_chat_history: Vec::new(),
            artifacts: Vec::new(),
            web_sources: Vec::new(),
            followups: Vec::new(),
            block_feedback: std::collections::BTreeMap::new(),
            messages: Vec::new(),
        };
        let cleaned = dedup_untouched_placeholders(vec![
            mk("s1", "New chat", "C:/ws", 10),
            mk("s2", "New session - 2026-11-28T04:05:00Z", "C:/ws", 20),
            mk("s3", "New chat", "C:/ws", 30),
            mk("s4", "Fix auth bug", "C:/ws", 15),
        ]);
        let ids: Vec<&str> = cleaned.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["s4", "s3"]);
    }

    #[test]
    fn prunes_auto_generated_session_clutter() {
        let mk = |id: &str, name: &str, ts: i64| Session {
            id: id.into(),
            name: name.into(),
            created_at: ts,
            updated_at: ts,
            cwd: "C:/ws".into(),
            is_opencode: true,
            archived: false,
            pinned: false,
            unread: false,
            workspace_mode: String::new(),
            fast_chat_history: Vec::new(),
            artifacts: Vec::new(),
            web_sources: Vec::new(),
            followups: Vec::new(),
            block_feedback: std::collections::BTreeMap::new(),
            messages: Vec::new(),
        };
        let mut store = SessionStore {
            path: PathBuf::from("sessions.json"),
            sessions: vec![
                mk("s_real", "Greeting", 5),
                mk("s_auto1", "New session - 2026-12-03T13:34:00Z", 10),
                mk("s_auto2", "Untitled session", 20),
                mk("s_draft", "New chat", 30),
            ],
        };
        let keep: HashSet<String> = ["s_draft".to_string()].into_iter().collect();
        store.prune_auto_placeholders(&keep);
        let ids: Vec<&str> = store.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["s_real", "s_draft"]);
    }
}
