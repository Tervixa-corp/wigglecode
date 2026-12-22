//! Lightweight per-turn workspace snapshot engine for real Turn Revert & Redo,
//! backed by content-addressable `.wiggle/snapshots/` storage.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const MAX_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
enum SnapshotState {
    Present(Vec<u8>),
    TooLarge,
    Absent,
}

#[derive(Clone)]
struct RedoTurnSnapshot {
    turn_id: i32,
    files: BTreeMap<String, SnapshotState>,
}

#[derive(Default)]
pub struct TurnSnapshotTracker {
    snapshots: BTreeMap<i32, HashMap<String, SnapshotState>>,
    redo_stack: Vec<RedoTurnSnapshot>,
}

impl TurnSnapshotTracker {
    /// Capture current state of changed/untracked workspace files at turn start.
    pub fn record_turn_start(&mut self, root: &Path, turn_id: i32) {
        if turn_id <= 0 || self.snapshots.contains_key(&turn_id) {
            return;
        }
        self.redo_stack.clear();
        let mut map = HashMap::new();
        for rel in git_touched_paths(root) {
            let abs = root.join(&rel);
            map.insert(rel, capture_file_state(&abs));
        }
        self.snapshots.insert(turn_id, map);
    }

    /// Ensure `rel_path` has a recorded pre-turn state for `turn_id` before edits complete.
    pub fn record_path_for_turn(&mut self, root: &Path, turn_id: i32, rel_path: &str) {
        if turn_id <= 0 {
            return;
        }
        let clean = rel_path.trim().replace('\\', "/");
        if clean.is_empty() || !is_safe_snapshot_rel(root, &clean) {
            return;
        }
        use std::collections::hash_map::Entry;
        let entry = self.snapshots.entry(turn_id).or_default();
        if let Entry::Vacant(v) = entry.entry(clean) {
            let abs = root.join(v.key());
            let data = capture_file_state(&abs);
            v.insert(data);
        }
    }

    /// Persist actual file mutations for `turn_id` into `<ws>/.wiggle/snapshots/`
    /// so turn history survives across sessions.
    pub fn persist_turn(&self, root: &Path, turn_id: i32, label: &str) {
        if turn_id <= 0 {
            return;
        }
        let Some(files) = self.snapshots.get(&turn_id) else {
            return;
        };
        let mut changed_before: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
        for (rel, before) in files {
            let abs = root.join(rel);
            let after = capture_file_state(&abs);
            let differed = match (before, &after) {
                (SnapshotState::Present(a), SnapshotState::Present(b)) => a != b,
                (SnapshotState::Absent, SnapshotState::Absent) => false,
                (SnapshotState::TooLarge, _) | (_, SnapshotState::TooLarge) => false,
                _ => true,
            };
            if differed {
                let bytes = match before {
                    SnapshotState::Present(b) => Some(b.clone()),
                    SnapshotState::Absent | SnapshotState::TooLarge => None,
                };
                changed_before.insert(rel.clone(), bytes);
            }
        }
        if !changed_before.is_empty() {
            let _ = wiggle_core::undo::SnapshotEngine::new(root)
                .record_mutation(label, &changed_before);
        }
    }

    /// Restore all files captured at or after `target_turn` to their earliest saved state,
    /// saving the undone post-turn state so `/redo` can re-apply it.
    pub fn revert_to_turn(&mut self, root: &Path, target_turn: i32) -> usize {
        let mut restore_map: BTreeMap<String, SnapshotState> = BTreeMap::new();
        let keys: Vec<i32> = self
            .snapshots
            .range(target_turn..)
            .map(|(k, _)| *k)
            .collect();
        for tid in &keys {
            if let Some(files) = self.snapshots.remove(tid) {
                for (path, bytes) in files {
                    restore_map.entry(path).or_insert(bytes);
                }
            }
        }
        if restore_map.is_empty() {
            return 0;
        }
        let mut after_map: BTreeMap<String, SnapshotState> = BTreeMap::new();
        for rel in restore_map.keys() {
            after_map.insert(rel.clone(), capture_file_state(&root.join(rel)));
        }
        self.redo_stack.push(RedoTurnSnapshot {
            turn_id: target_turn,
            files: after_map,
        });

        apply_snapshot_map(root, restore_map)
    }

    /// Re-apply the most recently undone turn's file edits and restore its undo entry.
    pub fn redo_last(&mut self, root: &Path) -> Option<(i32, usize)> {
        let snap = self.redo_stack.pop()?;
        let mut undo_map = HashMap::new();
        for rel in snap.files.keys() {
            undo_map.insert(rel.clone(), capture_file_state(&root.join(rel)));
        }
        self.snapshots.insert(snap.turn_id, undo_map);
        let applied = apply_snapshot_map(root, snap.files);
        Some((snap.turn_id, applied))
    }
}

fn is_safe_snapshot_rel(root: &Path, rel: &str) -> bool {
    let p = Path::new(rel);
    if rel.is_empty() || rel.contains('\0') || p.is_absolute() {
        return false;
    }
    let mut first_normal = None;
    for comp in p.components() {
        match comp {
            std::path::Component::Normal(seg) => {
                if first_normal.is_none() {
                    first_normal = Some(seg.to_string_lossy().to_ascii_lowercase());
                }
            }
            std::path::Component::CurDir => {}
            _ => return false,
        }
    }
    if matches!(first_normal.as_deref(), Some(".wiggle") | Some(".git")) {
        return false;
    }
    let joined = root.join(p);
    let Ok(root_canon) = std::fs::canonicalize(root) else {
        return false;
    };
    let mut cur = joined.as_path();
    while !cur.exists() {
        if let Ok(meta) = std::fs::symlink_metadata(cur) {
            if meta.file_type().is_symlink() {
                return false;
            }
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => return false,
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(&joined) {
        if meta.file_type().is_symlink() {
            return false;
        }
    }
    std::fs::canonicalize(cur)
        .map(|c| c.starts_with(&root_canon))
        .unwrap_or(false)
}

fn apply_snapshot_map(root: &Path, map: BTreeMap<String, SnapshotState>) -> usize {
    let mut restored = 0usize;
    for (rel, state) in map {
        if !is_safe_snapshot_rel(root, &rel) {
            continue;
        }
        let abs = root.join(&rel);
        match state {
            SnapshotState::Present(bytes) => {
                if let Some(parent) = abs.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&abs, bytes).is_ok() {
                    restored += 1;
                }
            }
            SnapshotState::TooLarge => {
                // Never delete an oversized file (>2 MiB) that was too large to buffer.
            }
            SnapshotState::Absent => {
                if abs.is_file() && std::fs::remove_file(&abs).is_ok() {
                    restored += 1;
                }
            }
        }
    }
    restored
}

fn capture_file_state(path: &Path) -> SnapshotState {
    let Ok(meta) = std::fs::metadata(path) else {
        return SnapshotState::Absent;
    };
    if !meta.is_file() {
        return SnapshotState::Absent;
    }
    if meta.len() > MAX_SNAPSHOT_BYTES {
        return SnapshotState::TooLarge;
    }
    match std::fs::read(path) {
        Ok(bytes) => SnapshotState::Present(bytes),
        Err(_) => SnapshotState::TooLarge,
    }
}

fn git_touched_paths(root: &Path) -> Vec<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["status", "--porcelain"]).current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| crate::core::workspace::parse_porcelain_entry(line).map(|(_, p)| p))
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_restore_and_remove_files_on_revert() {
        let dir = std::env::temp_dir().join(format!("wiggle-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let existing = dir.join("main.rs");
        std::fs::write(&existing, b"v1").expect("write v1");

        let mut mgr = TurnSnapshotTracker::default();
        mgr.record_path_for_turn(&dir, 2, "main.rs");
        mgr.record_path_for_turn(&dir, 2, "added.rs");

        std::fs::write(&existing, b"v2").expect("write v2");
        std::fs::write(dir.join("added.rs"), b"new").expect("write added");

        let count = mgr.revert_to_turn(&dir, 2);
        assert_eq!(count, 2);
        assert_eq!(std::fs::read(&existing).expect("read"), b"v1");
        assert!(!dir.join("added.rs").exists());

        // Redoing after revert restores the undone edits cleanly.
        let (tid, redone) = mgr.redo_last(&dir).expect("redo entry");
        assert_eq!(tid, 2);
        assert_eq!(redone, 2);
        assert_eq!(std::fs::read(&existing).expect("read redone"), b"v2");
        assert_eq!(std::fs::read(dir.join("added.rs")).expect("added redone"), b"new");

        // Persisting a turn records durable content-addressable snapshots in .wiggle/snapshots/.
        mgr.record_path_for_turn(&dir, 4, "main.rs");
        std::fs::write(&existing, b"v3").expect("write v3");
        mgr.persist_turn(&dir, 4, "turn 4");
        assert!(dir.join(".wiggle").join("snapshots").join("history.json").is_file());

        // Oversized (>2 MiB) files must never be erased when reverting a turn.
        let big = dir.join("big.bin");
        std::fs::write(&big, vec![0x42u8; (MAX_SNAPSHOT_BYTES + 128) as usize]).expect("write big");
        mgr.record_path_for_turn(&dir, 3, "big.bin");
        mgr.revert_to_turn(&dir, 3);
        assert!(big.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
