//! Workspace filesystem, git status/diff, native pickers, and local shell execution.

use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Resolve `rel_path` against `root`, refusing anything that could escape it.
///
/// Every path handed to this module comes from the UI or from the engine, so a
/// plain `root.join(rel)` is not enough: an absolute component, a `..` segment
/// or a drive prefix would silently replace the workspace root.
pub fn safe_join(root: &Path, rel_path: &str) -> Option<PathBuf> {
    let trimmed = rel_path.trim();
    if trimmed.contains('\0') {
        return None;
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return None;
    }
    let mut full = root.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(part) => full.push(part),
            Component::CurDir => {}
            // `..`, a second root, or a Windows prefix is always a refusal.
            _ => return None,
        }
    }
    if !full.starts_with(root) {
        return None;
    }
    // Also reject symlink escapes when the workspace root exists on disk.
    if let Ok(root_canon) = std::fs::canonicalize(root) {
        let mut cur = full.as_path();
        while !cur.exists() {
            if let Ok(meta) = std::fs::symlink_metadata(cur) {
                if meta.file_type().is_symlink() {
                    return None;
                }
            }
            cur = cur.parent()?;
        }
        if let Ok(cur_canon) = std::fs::canonicalize(cur) {
            if !cur_canon.starts_with(&root_canon) {
                return None;
            }
        }
    }
    Some(full)
}

#[derive(Debug, Clone)]
pub struct DirEntryItem {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size_label: String,
}

#[derive(Debug, Clone)]
pub struct ChangedFileItem {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub diff: String,
}

/// Detect the current git branch for `root`, or return `""` when not inside a git repo.
pub fn git_branch(root: &Path) -> String {
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(output) = cmd.output() else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// List entries in `root / rel_dir`, directories first, hiding heavy build dirs.
pub fn list_dir(root: &Path, rel_dir: &str) -> Vec<DirEntryItem> {
    let target = if rel_dir.trim().is_empty() {
        root.to_path_buf()
    } else {
        match safe_join(root, rel_dir) {
            Some(path) => path,
            None => return Vec::new(),
        }
    };
    let Ok(read) = std::fs::read_dir(&target) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | ".next" | ".scratch"
        ) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let rel_path = if rel_dir.is_empty() {
            name.clone()
        } else {
            format!("{rel_dir}/{name}")
        };
        if meta.is_dir() {
            dirs.push(DirEntryItem {
                name,
                rel_path,
                is_dir: true,
                size_label: "dir".to_string(),
            });
        } else {
            let bytes = meta.len();
            let size_label = if bytes >= 1024 * 1024 {
                format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
            } else if bytes >= 1024 {
                format!("{:.1} KB", bytes as f64 / 1024.0)
            } else {
                format!("{bytes} B")
            };
            files.push(DirEntryItem {
                name,
                rel_path,
                is_dir: false,
                size_label,
            });
        }
    }
    dirs.sort_by_key(|d| d.name.to_lowercase());
    files.sort_by_key(|f| f.name.to_lowercase());
    dirs.into_iter().chain(files).take(120).collect()
}

/// Walk up to 250 workspace files matching `needle` (for `@` mention autocomplete).
pub fn search_files(root: &Path, needle: &str, limit: usize) -> Vec<String> {
    let q = needle.trim().to_lowercase();
    let mut out = Vec::new();
    collect_files(root, root, &q, limit, 0, &mut out);
    out
}

fn collect_files(
    root: &Path,
    dir: &Path,
    needle: &str,
    limit: usize,
    depth: usize,
    out: &mut Vec<String>,
) {
    if depth > 4 || out.len() >= limit {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for entry in entries {
        if out.len() >= limit {
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "node_modules" | "target" | "dist" | "build" | ".scratch"
            )
        {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, needle, limit, depth + 1, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if needle.is_empty() || rel_str.to_lowercase().contains(needle) {
                out.push(rel_str);
            }
        }
    }
}

/// Read a safe, truncated preview of `rel_path` inside `root`.
///
/// Only the first 512 KiB are read: a preview never needs more, and a
/// multi-gigabyte log should not be pulled into memory on a click.
pub fn read_file_preview(root: &Path, rel_path: &str) -> String {
    const PREVIEW_BYTES: u64 = 512 * 1024;
    let Some(candidate) = safe_join(root, rel_path) else {
        return "Invalid file path".to_string();
    };
    let Ok(file) = std::fs::File::open(&candidate) else {
        return format!("Unable to read {rel_path}");
    };
    let total_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    if file.take(PREVIEW_BYTES).read_to_end(&mut bytes).is_err() {
        return format!("Unable to read {rel_path}");
    }
    if bytes.iter().take(512).any(|&b| b == 0) {
        return format!("[binary file · {total_bytes} bytes]");
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut out = String::new();
    for (idx, line) in text.lines().take(220).enumerate() {
        out.push_str(&format!("{:>4}  {}\n", idx + 1, line));
    }
    if text.lines().count() > 220 {
        out.push_str("\n… (preview truncated at 220 lines)");
    }
    out
}

#[derive(Debug, Clone)]
pub struct WorktreeEntry {
    pub path: String,
    pub name: String,
    pub branch: String,
    pub is_main: bool,
}

fn hidden_git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Parse one `git status --porcelain` line into `(status_code, clean_rel_path)`,
/// resolving rename/copy arrows (`R  old -> new`) cleanly to `new`.
pub fn parse_porcelain_entry(line: &str) -> Option<(String, String)> {
    if line.len() < 4 {
        return None;
    }
    let code = line[..2].trim().to_string();
    let raw_path = line[3..].trim();
    let dest = if let Some((_, after)) = raw_path.rsplit_once(" -> ") {
        after.trim()
    } else {
        raw_path
    };
    let clean = dest.trim_matches('"').replace('\\', "/");
    if clean.is_empty() || clean.starts_with(".scratch") || clean.starts_with("target") {
        return None;
    }
    Some((if code.is_empty() { "M".to_string() } else { code }, clean))
}

/// Collect git status + unified diff previews for modified/untracked files.
pub fn git_changes(root: &Path) -> Vec<ChangedFileItem> {
    let Ok(status_out) = hidden_git(root).args(["status", "--porcelain"]).output() else {
        return Vec::new();
    };
    if !status_out.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&status_out.stdout);
    let mut items = Vec::new();
    for line in raw.lines().take(100) {
        let Some((code, path)) = parse_porcelain_entry(line) else {
            continue;
        };
        let idx_byte = line.as_bytes().first().copied().unwrap_or(b' ');
        let is_staged = idx_byte != b' ' && idx_byte != b'?';
        let diff = if code == "??" {
            let content = std::fs::read_to_string(root.join(&path)).unwrap_or_default();
            content
                .lines()
                .take(300)
                .map(|l| format!("+{l}"))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            let run_diff = |args: &[&str]| -> String {
                hidden_git(root)
                    .args(args)
                    .output()
                    .ok()
                    .map(|o| {
                        String::from_utf8_lossy(&o.stdout)
                            .lines()
                            .take(300)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            };
            let staged = run_diff(&["diff", "--cached", "--", &path]);
            let unstaged = run_diff(&["diff", "--", &path]);
            match (staged.is_empty(), unstaged.is_empty()) {
                (false, false) => format!("# staged\n{staged}\n\n# working tree\n{unstaged}"),
                (false, true) => staged,
                (true, false) => unstaged,
                (true, true) => run_diff(&["diff", "HEAD", "--", &path]),
            }
        };
        items.push(ChangedFileItem {
            path,
            status: code,
            staged: is_staged,
            diff,
        });
    }
    items
}

const CWD_MARKER: &str = "__WIGGLE_CWD__=";

/// Strip ANSI CSI / OSC escape sequences so terminal output reads crisply in Slint.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    for ch in chars.by_ref() {
                        if ch == '\x07' {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn extract_cwd_marker(line: &str) -> Option<PathBuf> {
    let rest = line.trim().strip_prefix(CWD_MARKER)?.trim();
    if rest.is_empty() {
        None
    } else {
        Some(PathBuf::from(rest))
    }
}

/// Kill an active background shell child process by PID (Stop button / Ctrl+C equivalent).
pub fn kill_shell_pid(pid_slot: &Arc<Mutex<Option<u32>>>) {
    let pid = pid_slot.lock().ok().and_then(|mut g| g.take());
    if let Some(pid) = pid {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(0x0800_0000)
                .status();
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }
}

/// Execute a command inside `cwd`, preserving updated `cd`/`Set-Location` directory
/// via marker output and streaming cleaned chunks back to the UI incrementally.
pub fn run_shell_streaming<F>(
    cwd: &Path,
    command: &str,
    pid_slot: Arc<Mutex<Option<u32>>>,
    mut on_chunk: F,
) -> (bool, String, Option<PathBuf>)
where
    F: FnMut(&str),
{
    #[cfg(windows)]
    let wrapped = format!(
        "{command}; $__w_code = $LASTEXITCODE; Write-Output \"{CWD_MARKER}$((Get-Location).Path)\"; if ($__w_code -ne $null -and $__w_code -ne 0) {{ exit $__w_code }}"
    );
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-Command", &wrapped])
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let wrapped = format!("{command}; __w_rc=$?; echo \"{CWD_MARKER}$(pwd)\"; exit $__w_rc");
        let mut c = Command::new("sh");
        c.args(["-lc", &wrapped])
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    };

    let Ok(mut child) = cmd.spawn() else {
        return (false, "Failed to spawn shell process".to_string(), None);
    };
    if let Ok(mut slot) = pid_slot.lock() {
        *slot = Some(child.id());
    }

    let stderr = child.stderr.take();
    let err_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });

    let mut out_lines = Vec::new();
    let mut next_cwd: Option<PathBuf> = None;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line_res in reader.lines() {
            let Ok(raw_line) = line_res else {
                break;
            };
            let cleaned = strip_ansi(&raw_line);
            if let Some(dir) = extract_cwd_marker(&cleaned) {
                next_cwd = Some(dir);
                continue;
            }
            if out_lines.len() < 300 {
                on_chunk(&cleaned);
                out_lines.push(cleaned);
            }
        }
    }

    let status = child.wait();
    if let Ok(mut slot) = pid_slot.lock() {
        *slot = None;
    }
    let err_text = strip_ansi(&err_handle.join().unwrap_or_default());
    let trimmed_err = err_text.trim();
    if !trimmed_err.is_empty() && out_lines.len() < 300 {
        out_lines.push(trimmed_err.to_string());
    }
    let combined = out_lines.join("\n").trim_end().to_string();
    let clipped = if combined.chars().count() > 12_000 {
        let mut s: String = combined.chars().take(12_000).collect();
        s.push_str("\n… (truncated)");
        s
    } else {
        combined
    };
    let ok = status.map(|s| s.success()).unwrap_or(false);
    (ok, clipped, next_cwd)
}

/// Run a shell command synchronously inside `root` (called from a worker thread).
#[allow(dead_code)]
pub fn run_shell_command(root: &Path, command: &str) -> (bool, String) {
    let slot = Arc::new(Mutex::new(None));
    let (ok, out, _) = run_shell_streaming(root, command, slot, |_| {});
    (ok, out)
}

/// Detect local git branches in `root`.
pub fn git_branches(root: &Path) -> Vec<String> {
    let mut cmd = Command::new("git");
    cmd.args(["branch", "--format=%(refname:short)"]).current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(output) = cmd.output() else {
        return vec![git_branch(root)];
    };
    if !output.status.success() {
        return vec![git_branch(root)];
    }
    let list: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if list.is_empty() {
        vec![git_branch(root)]
    } else {
        list
    }
}

/// Switch git branch cleanly when no conflicts block checkout.
pub fn git_checkout(root: &Path, branch: &str) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(["checkout", branch]).current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(branch.to_string())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() { "Checkout failed".into() } else { msg })
    }
}

/// Create an isolated git worktree under `<root>/.wiggle-worktrees/<slug>` for branch-isolated chats.
pub fn git_create_worktree(root: &Path, name_hint: &str) -> Result<PathBuf, String> {
    if git_branch(root).is_empty() {
        return Err("Current workspace is not a git repository".into());
    }
    let slug: String = name_hint
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() % 100_000)
        .unwrap_or(1);
    let clean = if slug.is_empty() {
        format!("wt-{stamp}")
    } else if root.join(".wiggle-worktrees").join(&slug).exists() {
        format!("{slug}-{stamp}")
    } else {
        slug
    };
    let wt_dir = root.join(".wiggle-worktrees").join(&clean);
    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let branch_name = format!("wiggle/{clean}");
    let out = hidden_git(root)
        .args(["worktree", "add", "-b", &branch_name])
        .arg(&wt_dir)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(wt_dir)
}

/// Create and checkout a new local branch (`git checkout -b <branch>`).
pub fn git_checkout_new_branch(root: &Path, branch: &str) -> Result<String, String> {
    let clean: String = branch
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    if clean.is_empty() || clean.starts_with('-') {
        return Err("Enter a valid branch name".into());
    }
    let out = hidden_git(root)
        .args(["checkout", "-b", &clean])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(clean)
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() {
            "Branch creation failed".into()
        } else {
            msg
        })
    }
}

/// Stage (`git add -- <rel>`) or unstage (`git reset HEAD -- <rel>`) one changed file.
pub fn git_stage_file(root: &Path, rel_path: &str, stage: bool) -> Result<(), String> {
    if safe_join(root, rel_path).is_none() {
        return Err("Invalid file path".into());
    }
    let args: &[&str] = if stage {
        &["add", "--", rel_path]
    } else {
        &["reset", "HEAD", "--", rel_path]
    };
    let out = hidden_git(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Discard working tree changes on a tracked file or remove a confined untracked file.
pub fn git_discard_file(root: &Path, rel_path: &str) -> Result<(), String> {
    let Some(full) = safe_join(root, rel_path) else {
        return Err("Invalid file path".into());
    };
    let tracked = hidden_git(root)
        .args(["ls-files", "--error-unmatch", "--", rel_path])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !tracked {
        if full.is_file() {
            std::fs::remove_file(&full).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let _ = hidden_git(root).args(["reset", "HEAD", "--", rel_path]).output();
    let out = hidden_git(root)
        .args(["checkout", "--", rel_path])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Commit staged files (`git commit -m <message>`).
pub fn git_commit_staged(root: &Path, message: &str) -> Result<String, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("Commit message is required".into());
    }
    let out = hidden_git(root)
        .args(["commit", "-m", msg])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("Committed").to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !err.is_empty() { err } else { stdout })
    }
}

/// List git worktrees in the repository via `git worktree list --porcelain`.
pub fn git_worktrees(root: &Path) -> Vec<WorktreeEntry> {
    let Ok(out) = hidden_git(root)
        .args(["worktree", "list", "--porcelain"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_branch = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        let t = line.trim();
        if t.is_empty() {
            if let Some(p) = cur_path.take() {
                let pb = PathBuf::from(&p);
                let name = pb
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.clone());
                let is_main = entries.is_empty();
                entries.push(WorktreeEntry {
                    path: p,
                    name,
                    branch: if cur_branch.is_empty() {
                        "detached".into()
                    } else {
                        std::mem::take(&mut cur_branch)
                    },
                    is_main,
                });
            }
            cur_branch.clear();
            continue;
        }
        if let Some(rest) = t.strip_prefix("worktree ") {
            cur_path = Some(rest.trim().to_string());
        } else if let Some(rest) = t.strip_prefix("branch ") {
            cur_branch = rest
                .trim()
                .strip_prefix("refs/heads/")
                .unwrap_or(rest.trim())
                .to_string();
        }
    }
    entries
}

/// Remove a linked git worktree cleanly (`git worktree remove --force <path>`).
pub fn git_remove_worktree(root: &Path, wt_path: &Path) -> Result<(), String> {
    let entries = git_worktrees(root);
    let canon_target = wt_path.canonicalize().unwrap_or_else(|_| wt_path.to_path_buf());
    let Some(found) = entries.iter().find(|e| {
        let p = Path::new(&e.path).canonicalize().unwrap_or_else(|_| PathBuf::from(&e.path));
        p == canon_target
    }) else {
        return Err("Worktree not registered in this repository".into());
    };
    if found.is_main {
        return Err("Cannot remove the main repository worktree".into());
    }
    let out = hidden_git(root)
        .args(["worktree", "remove", "--force"])
        .arg(wt_path)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn git_author_identity(root: &Path) -> (String, String) {
    let read_key = |key: &str| -> String {
        hidden_git(root)
            .args(["config", "--get", key])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    (read_key("user.name"), read_key("user.email"))
}

pub fn is_worktree_path(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if norm.contains("/.wiggle-worktrees/") || norm.ends_with("/.wiggle-worktrees") {
        return true;
    }
    hidden_git(path)
        .args(["rev-parse", "--git-dir"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .replace('\\', "/")
                .contains("/worktrees/")
        })
        .unwrap_or(false)
}

pub fn read_repo_instructions(root: &Path) -> Option<(String, String)> {
    let p = root.join("WIGGLE.md");
    if p.is_file() {
        if let Ok(text) = std::fs::read_to_string(&p) {
            return Some(("WIGGLE.md".to_string(), text));
        }
    }
    None
}

pub fn write_repo_instructions(root: &Path, _filename: &str, content: &str) -> Result<(), String> {
    let Some(full) = safe_join(root, "WIGGLE.md") else {
        return Err("Invalid instructions filename".into());
    };
    std::fs::write(&full, content).map_err(|e| e.to_string())
}

/// Return true if `raw` starts with a non-http(s) URI scheme (`javascript:`, `file:`, `cmd:`, etc.).
pub fn is_disallowed_external_scheme(raw: &str) -> bool {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find("://") {
        let scheme = trimmed[..idx].to_ascii_lowercase();
        return !matches!(scheme.as_str(), "http" | "https");
    }
    if let Some(colon) = trimmed.find(':') {
        let prefix = &trimmed[..colon];
        let is_scheme = prefix.len() >= 2
            && prefix.as_bytes()[0].is_ascii_alphabetic()
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if is_scheme && !trimmed[..colon].contains('/') && !trimmed[..colon].contains('\\') {
            let lower = prefix.to_ascii_lowercase();
            return !matches!(lower.as_str(), "http" | "https");
        }
    }
    false
}

/// Resolve a validated workspace HTML preview path (relative or absolute inside `root`).
fn resolve_workspace_html_preview(root: &Path, trimmed: &str) -> Result<PathBuf, String> {
    if is_unc_path(trimmed) {
        return Err("Refusing to open network/UNC paths".into());
    }
    if is_disallowed_external_scheme(trimmed) {
        return Err("Refusing to open non-http(s) external target".into());
    }
    let candidate = if Path::new(trimmed).is_absolute() {
        PathBuf::from(trimmed)
    } else {
        safe_join(root, trimmed).ok_or_else(|| "Invalid preview path".to_string())?
    };
    let canon_root = root
        .canonicalize()
        .map_err(|_| "Workspace folder is unavailable".to_string())?;
    let canon_candidate = candidate
        .canonicalize()
        .map_err(|_| "Only http:// and https:// URLs or workspace HTML previews can be opened".to_string())?;
    if !canon_candidate.starts_with(&canon_root) {
        return Err("Refusing to open a file outside the active workspace".into());
    }
    let ext = canon_candidate
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "html" | "htm") || !canon_candidate.is_file() {
        return Err("Only http:// and https:// URLs or workspace HTML files can be opened".into());
    }
    Ok(canon_candidate)
}

pub fn open_workspace_html_preview(root: &Path, target: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("Nothing to open".into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Refusing to open a target with control characters".into());
    }
    let html_path = resolve_workspace_html_preview(root, trimmed)?;
    shell_open(&html_path)
}

/// Return true if `raw` looks like a Windows UNC or network share path (`\\server\...` or `//server/...`).
pub fn is_unc_path(raw: &str) -> bool {
    let t = raw.trim();
    t.starts_with(r"\\") || t.starts_with("//")
}

/// Sanitize an export filename stem and guard Windows reserved device names (`CON`, `NUL`, `COM1`, etc.).
pub fn sanitize_export_filename(title: &str, ext: &str, fallback_stem: &str) -> String {
    let raw_stem: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let trimmed = raw_stem
        .trim_matches(|c| c == '-' || c == '.')
        .chars()
        .take(48)
        .collect::<String>();
    let upper = trimmed.to_ascii_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    let stem = if trimmed.is_empty() || is_reserved {
        fallback_stem
    } else {
        trimmed.as_str()
    };
    let clean_ext = ext.trim_start_matches('.').to_ascii_lowercase();
    format!("{stem}.{clean_ext}")
}

#[allow(dead_code)]
pub fn open_workspace_preview_target(root: &Path, target: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("Nothing to open".into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Refusing to open a target with control characters".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return open_external_target(trimmed);
    }
    let html_path = resolve_workspace_html_preview(root, trimmed)?;
    shell_open(&html_path)
}

fn format_byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn detect_image_mime(path: &Path, sample: &[u8]) -> Option<&'static str> {
    if sample.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if sample.starts_with(b"\xFF\xD8\xFF") {
        return Some("image/jpeg");
    }
    if sample.starts_with(b"GIF87a") || sample.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if sample.len() >= 12 && &sample[0..4] == b"RIFF" && &sample[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

/// Strictly read-only preview of a currently attached copy (never allows arbitrary disk reads).
///
/// Returns `(title, meta, body)` capped at 64 KiB for text files, or clean type/size metadata
/// for binary/image attachments.
pub fn read_attachment_copy_preview(
    allowed_attachments: &[PathBuf],
    requested: &str,
) -> Result<(String, String, String), String> {
    const MAX_PREVIEW_BYTES: usize = 64 * 1024;
    let trimmed = requested.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Attachment is not available for preview".into());
    }
    // Match strictly against the active session's attachment list without probing arbitrary paths.
    let matched = allowed_attachments
        .iter()
        .find(|p| p.display().to_string() == trimmed || p.as_os_str() == std::ffi::OsStr::new(trimmed))
        .ok_or_else(|| "Refusing to preview a file that is not attached to this chat".to_string())?;

    let title = matched
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| matched.display().to_string());
    let file = std::fs::File::open(matched)
        .map_err(|e| format!("Unable to read attached copy '{title}': {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("Unable to inspect attached copy '{title}': {e}"))?;
    if !meta.is_file() {
        return Err(format!("Attached copy '{title}' is not a regular file"));
    }
    let total_bytes = meta.len();
    let size_label = format_byte_size(total_bytes);

    let mut bytes = Vec::new();
    file.take((MAX_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Unable to read attached copy '{title}': {e}"))?;
    let truncated = total_bytes > MAX_PREVIEW_BYTES as u64 || bytes.len() > MAX_PREVIEW_BYTES;
    if bytes.len() > MAX_PREVIEW_BYTES {
        bytes.truncate(MAX_PREVIEW_BYTES);
    }

    if let Some(mime) = detect_image_mime(matched, &bytes) {
        let meta_line = format!("Attached copy — not the live file · Image ({mime}) · {size_label}");
        let body = format!(
            "Image attachment ({mime}, {size_label}).\nBinary preview is disabled in the read-only copy viewer.\nAttached copy — not the live file."
        );
        return Ok((title, meta_line, body));
    }

    let has_nul = bytes.iter().take(1024).any(|&b| b == 0);
    let text_opt = if has_nul {
        None
    } else {
        match std::str::from_utf8(&bytes) {
            Ok(s) => Some(s.to_string()),
            Err(err) if truncated && err.error_len().is_none() => {
                // Multi-byte UTF-8 sequence split at the 64 KiB boundary — keep valid prefix.
                std::str::from_utf8(&bytes[..err.valid_up_to()])
                    .ok()
                    .map(|s| s.to_string())
            }
            Err(_) => None,
        }
    };

    match text_opt {
        Some(mut text) => {
            let meta_line = if truncated {
                text.push_str("\n\n… (preview truncated at 64 KiB)");
                format!("Attached copy — not the live file · Text · {size_label} (showing first 64 KiB)")
            } else {
                format!("Attached copy — not the live file · Text · {size_label}")
            };
            Ok((title, meta_line, text))
        }
        None => {
            let meta_line = format!("Attached copy — not the live file · Binary · {size_label}");
            let body = format!(
                "Binary or non-UTF-8 file ({size_label}).\nText preview is unavailable in the read-only copy viewer.\nAttached copy — not the live file."
            );
            Ok((title, meta_line, body))
        }
    }
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    const MAX_B64_CHARS: usize = 12 * 1024 * 1024; // ~9 MiB decoded ceiling before allocation
    let clean = input.trim();
    if clean.len() > MAX_B64_CHARS {
        return Err("Pasted image payload exceeds 8 MiB limit".into());
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut val = 0u32;
    let mut bits = -8i32;
    for b in clean.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("Invalid base64 image payload".into()),
        };
        val = (val << 6) | (digit as u32);
        bits += 6;
        if bits >= 0 {
            out.push(((val >> bits) & 0xff) as u8);
            bits -= 8;
        }
    }
    Ok(out)
}

pub fn save_pasted_image(name: &str, data_url_or_b64: &str) -> Result<PathBuf, String> {
    let trimmed = data_url_or_b64.trim();
    let (ext, b64) = if let Some((hdr, body)) = trimmed.split_once(";base64,") {
        let e = if hdr.contains("jpeg") || hdr.contains("jpg") {
            "jpg"
        } else if hdr.contains("webp") {
            "webp"
        } else if hdr.contains("gif") {
            "gif"
        } else {
            "png"
        };
        (e, body)
    } else {
        let e = Path::new(name)
            .extension()
            .and_then(|x| x.to_str())
            .filter(|x| matches!(x.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"))
            .unwrap_or("png");
        (e, trimmed)
    };
    let bytes = decode_base64(b64)?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("Pasted image must be between 1 byte and 8 MiB".into());
    }
    let is_valid_image = bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP");
    if !is_valid_image {
        return Err("Pasted data is not a recognized PNG, JPEG, GIF, or WebP image".into());
    }
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("TervixaWiggle")
        .join("pastes");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);
    let safe_stem: String = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "paste".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let stem = if safe_stem.trim_matches('-').is_empty() {
        "clipboard".to_string()
    } else {
        safe_stem
    };
    let path = dir.join(format!("{stem}-{stamp}.{ext}"));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Create a new empty file at `rel_path` inside `root` (and parent dirs).
pub fn create_workspace_file(root: &Path, rel_path: &str) -> Result<String, String> {
    let clean = rel_path.trim();
    if clean.is_empty() {
        return Err("Invalid relative file path".into());
    }
    let Some(full) = safe_join(root, clean) else {
        return Err("Invalid relative file path".into());
    };
    if full.exists() {
        return Ok(clean.replace('\\', "/"));
    }
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&full, "").map_err(|e| e.to_string())?;
    Ok(clean.replace('\\', "/"))
}

/// Open a folder or reveal a file in Windows Explorer.
pub fn open_in_explorer(target: &Path) {
    #[cfg(windows)]
    {
        if target.is_file() {
            let _ = Command::new("explorer.exe")
                .args(["/select,", &target.to_string_lossy()])
                .spawn();
        } else {
            let _ = Command::new("explorer.exe").arg(target).spawn();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target;
    }
}

/// Open an external Windows PowerShell window rooted in `root`.
pub fn open_external_terminal(root: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let _ = Command::new("powershell")
            .arg("-NoExit")
            .current_dir(root)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = root;
    }
}

/// Open an `http://` or `https://` URL in the user's default browser.
///
/// Strictly refuses local paths, UNC network shares (prevents SMB/NetNTLMv2 leaks),
/// and non-http(s) schemes (`javascript:`, `file:`, `cmd:`, `data:`, etc.).
/// Requests go straight to `ShellExecuteW` with no command line to parse.
pub fn open_external_target(target: &str) -> Result<(), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Nothing to open".into());
    }
    if target.chars().any(char::is_control) {
        return Err("Refusing to open a target with control characters".into());
    }
    if is_unc_path(target) {
        return Err("Refusing to open network/UNC paths".into());
    }
    let Some(index) = target.find("://") else {
        return Err("Refusing to open external target — only http:// and https:// URLs are allowed".into());
    };
    let scheme = target[..index].to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err(format!("Refusing to open a {scheme} link"));
    }
    let rest = &target[index + 3..];
    if rest.is_empty() || (!rest.contains('.') && !rest.to_ascii_lowercase().contains("localhost")) {
        return Err("That link does not point anywhere".into());
    }

    let path = PathBuf::from(target);
    shell_open(&path)
}

#[cfg(windows)]
fn shell_open(target: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();

    // SAFETY: both strings are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            HWND(std::ptr::null_mut()),
            PCWSTR(verb.as_ptr()),
            PCWSTR(wide.as_ptr()),
            PCWSTR(std::ptr::null()),
            PCWSTR(std::ptr::null()),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Windows could not open that target".into())
    }
}

#[cfg(not(windows))]
fn shell_open(_target: &Path) -> Result<(), String> {
    Err("Opening links is only implemented on Windows".into())
}

/// Capture one spoken phrase using Windows built-in `System.Speech` recognizer.
pub fn dictate_once() -> Result<String, String> {
    #[cfg(windows)]
    {
        let script = r#"
Add-Type -AssemblyName System.Speech
$rec = New-Object System.Speech.Recognition.SpeechRecognitionEngine
try {
  $rec.SetInputToDefaultAudioDevice()
  $rec.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
  $res = $rec.Recognize([TimeSpan]::FromSeconds(7))
  if ($res -and $res.Text) { Write-Output $res.Text }
} finally {
  $rec.Dispose()
}
"#;
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", script]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().map_err(|e| format!("Dictation unavailable: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "No microphone or Windows Speech input available".to_string()
            } else {
                err
            });
        }
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            Err("No speech heard — try again closer to mic".to_string())
        } else {
            Ok(text)
        }
    }
    #[cfg(not(windows))]
    {
        Err("Dictation is only available on Windows".into())
    }
}

/// List previewable local web/HTML artifacts or localhost URLs mentioned in terminal logs.
pub fn find_preview_targets(root: &Path, terminal_texts: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for t in terminal_texts {
        for word in t.split_whitespace() {
            let clean = word.trim_matches(|c: char| matches!(c, ',' | ')' | '"' | '\'' | ';'));
            if (clean.starts_with("http://localhost:")
                || clean.starts_with("http://127.0.0.1:"))
                && !out.iter().any(|(_, u)| u == clean)
            {
                out.push(("Local Dev Server".to_string(), clean.to_string()));
            }
        }
    }
    for rel in ["index.html", "preview/wiggle-ui.html", "dist/index.html"] {
        let p = root.join(rel);
        if p.is_file() {
            out.push((rel.to_string(), p.display().to_string()));
        }
    }
    out.into_iter().take(6).collect()
}

#[cfg(windows)]
fn run_explorer_dialog(initial: &Path, pick_folders: bool, title: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST,
        FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let need_uninit = hr.is_ok();
        let result = (|| -> Option<PathBuf> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let mut opts = dialog.GetOptions().ok()?;
            opts |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
            if pick_folders {
                opts |= FOS_PICKFOLDERS;
            } else {
                opts |= FOS_FILEMUSTEXIST;
            }
            dialog.SetOptions(opts).ok()?;

            let title_h = HSTRING::from(title);
            let _ = dialog.SetTitle(&title_h);

            if initial.is_dir() {
                let wide: Vec<u16> = initial
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                if let Ok(folder_item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                {
                    let _ = dialog.SetFolder(&folder_item);
                }
            }

            if dialog.Show(HWND::default()).is_err() {
                return None;
            }
            let item = dialog.GetResult().ok()?;
            let raw_path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let mut len = 0usize;
            while *raw_path.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_path.0, len);
            let path = PathBuf::from(OsString::from_wide(slice));
            CoTaskMemFree(Some(raw_path.0 as *const _));
            Some(path)
        })();

        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

/// Open a native Windows Explorer folder picker dialog (runs on a background thread).
pub fn pick_folder(initial: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let p = run_explorer_dialog(initial, true, "Select project workspace folder")?;
        p.is_dir().then_some(p)
    }
    #[cfg(not(windows))]
    {
        let _ = initial;
        None
    }
}

/// Open a native Windows Explorer file picker dialog to attach a file (runs on a background thread).
pub fn pick_file(initial: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let p = run_explorer_dialog(initial, false, "Attach file to prompt")?;
        p.is_file().then_some(p)
    }
    #[cfg(not(windows))]
    {
        let _ = initial;
        None
    }
}

fn sanitize_dialog_arg(raw: &str, strip_path_chars: bool) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .map(|c| {
            if strip_path_chars
                && matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '-'
            } else {
                c
            }
        })
        .take(128)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn save_file(default_name: &str, title: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let safe_name = sanitize_dialog_arg(default_name, true);
        let safe_title = sanitize_dialog_arg(title, false);
        // Pass dialog strings via environment variables (zero string interpolation into PowerShell).
        const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; \
            $d = New-Object System.Windows.Forms.SaveFileDialog; \
            if ($null -ne $env:WIGGLE_SAVE_TITLE) { $d.Title = $env:WIGGLE_SAVE_TITLE }; \
            if ($null -ne $env:WIGGLE_SAVE_NAME) { $d.FileName = $env:WIGGLE_SAVE_NAME }; \
            $d.OverwritePrompt = $true; \
            if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }";
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", SCRIPT])
            .env("WIGGLE_SAVE_TITLE", safe_title)
            .env("WIGGLE_SAVE_NAME", safe_name)
            .creation_flags(0x0800_0000)
            .output()
            .ok()?;
        let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if line.is_empty() { None } else { Some(PathBuf::from(line)) }
    }
    #[cfg(not(windows))]
    {
        let _ = (default_name, title);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_accepts_paths_inside_the_workspace() {
        let root = Path::new("C:/work/project");
        assert_eq!(
            safe_join(root, "src/main.rs"),
            Some(root.join("src").join("main.rs"))
        );
        assert_eq!(
            safe_join(root, "./src/./main.rs"),
            Some(root.join("src").join("main.rs"))
        );
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let root = Path::new("C:/work/project");
        assert_eq!(safe_join(root, ""), Some(root.to_path_buf()));
        assert_eq!(safe_join(root, ".."), None);
        assert_eq!(safe_join(root, "../secrets.txt"), None);
        assert_eq!(safe_join(root, "src/../../secrets.txt"), None);
        assert_eq!(safe_join(root, "C:/Windows/system32"), None);
        assert_eq!(safe_join(root, "/etc/passwd"), None);
        assert_eq!(safe_join(root, "bad\0name"), None);
    }

    #[test]
    fn strips_ansi_and_extracts_cwd_marker() {
        let colored = "\x1b[32mPASS\x1b[0m all tests";
        assert_eq!(strip_ansi(colored), "PASS all tests");
        assert_eq!(
            extract_cwd_marker("__WIGGLE_CWD__=C:\\work\\sub"),
            Some(PathBuf::from("C:\\work\\sub"))
        );
    }

    #[test]
    fn parses_git_porcelain_renames_and_saves_pasted_png() {
        assert_eq!(
            parse_porcelain_entry("R  \"old\\path.rs\" -> \"src/new name.rs\""),
            Some(("R".to_string(), "src/new name.rs".to_string()))
        );
        assert_eq!(parse_porcelain_entry("?? target/debug/app.exe"), None);
        assert_eq!(parse_porcelain_entry(" M src/main.rs"), Some(("M".to_string(), "src/main.rs".to_string())));

        // 1x1 transparent PNG base64
        let data_url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
        let saved = save_pasted_image("clip", data_url).expect("save pasted png");
        assert!(saved.is_file());
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("png"));
        let bytes = std::fs::read(&saved).expect("read pasted png");
        assert!(bytes.starts_with(b"\x89PNG"));
        let _ = std::fs::remove_file(saved);
    }

    #[test]
    fn sanitize_dialog_arg_and_external_scheme_checks() {
        assert_eq!(
            sanitize_dialog_arg("report';\r\nWrite-Host pwned\0.md", true),
            "report';Write-Host pwned.md"
        );
        assert_eq!(
            sanitize_dialog_arg("a/b\\c:*?\"<>|.html", true),
            "a-b-c-------.html"
        );
        assert_eq!(sanitize_dialog_arg("Save\nTitle\tNow", false), "SaveTitleNow");

        assert!(is_disallowed_external_scheme("javascript:alert(1)"));
        assert!(is_disallowed_external_scheme("file:///C:/Windows/win.ini"));
        assert!(is_disallowed_external_scheme("cmd:/c calc"));
        assert!(is_disallowed_external_scheme("vbscript:msgbox(1)"));
        assert!(is_disallowed_external_scheme("data:text/html,<script>alert(1)</script>"));
        assert!(is_disallowed_external_scheme("ms-msdt:/id PCWDiagnostic"));
        assert!(!is_disallowed_external_scheme("https://example.com/path"));
        assert!(!is_disallowed_external_scheme("http://localhost:3000"));
        assert!(!is_disallowed_external_scheme("preview/index.html"));
    }

    #[test]
    fn read_attachment_copy_preview_enforces_allowlist_cap_and_binary_metadata() {
        let dir = std::env::temp_dir().join(format!("wiggle-att-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let txt = dir.join("notes.txt");
        let big = "a".repeat(64 * 1024 + 512);
        std::fs::write(&txt, &big).expect("write txt");

        let img = dir.join("snap.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\nfake").expect("write png");

        let unattached = dir.join("secret.txt");
        std::fs::write(&unattached, "secret").expect("write secret");

        let allowed = vec![txt.clone(), img.clone()];

        // Arbitrary disk read must be rejected strictly.
        assert!(read_attachment_copy_preview(&allowed, &unattached.display().to_string()).is_err());
        assert!(read_attachment_copy_preview(&allowed, "../secret.txt").is_err());

        // Text file is capped at 64 KiB and marks non-live copy metadata.
        let (t, meta, body) =
            read_attachment_copy_preview(&allowed, &txt.display().to_string()).expect("txt ok");
        assert_eq!(t, "notes.txt");
        assert!(meta.contains("Attached copy — not the live file"));
        assert!(meta.contains("64 KiB"));
        assert!(body.contains("truncated at 64 KiB"));

        // Image file returns clean type/size metadata without raw binary dump.
        let (it, imeta, ibody) =
            read_attachment_copy_preview(&allowed, &img.display().to_string()).expect("img ok");
        assert_eq!(it, "snap.png");
        assert!(imeta.contains("Attached copy — not the live file"));
        assert!(imeta.contains("image/png"));
        assert!(ibody.contains("Binary preview is disabled"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_workspace_html_preview_blocks_traversal_and_non_html() {
        let dir = std::env::temp_dir().join(format!("wiggle-preview-test-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("wiggle-outside-{}.html", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("index.html"), "<h1>ok</h1>").expect("html");
        std::fs::write(dir.join("script.bat"), "@echo off").expect("bat");
        std::fs::write(&outside, "<h1>no</h1>").expect("outside");

        assert!(resolve_workspace_html_preview(&dir, "index.html").is_ok());
        assert!(resolve_workspace_html_preview(&dir, "script.bat").is_err());
        assert!(resolve_workspace_html_preview(&dir, "javascript:alert(1)").is_err());
        assert!(resolve_workspace_html_preview(&dir, "file:///C:/evil.html").is_err());
        assert!(resolve_workspace_html_preview(&dir, r"\\attacker\share\x.html").is_err());
        assert!(resolve_workspace_html_preview(&dir, "//attacker/share/x.html").is_err());
        assert!(resolve_workspace_html_preview(&dir, &outside.display().to_string()).is_err());
        assert!(resolve_workspace_html_preview(&dir, "../evil.html").is_err());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn sanitize_export_filename_and_unc_and_external_strict_http() {
        assert_eq!(sanitize_export_filename("CON", "md", "wiggle-chat"), "wiggle-chat.md");
        assert_eq!(sanitize_export_filename("nul", "html", "artifact"), "artifact.html");
        assert_eq!(sanitize_export_filename("COM1", "csv", "artifact"), "artifact.csv");
        assert_eq!(sanitize_export_filename("My Report!", "md", "wiggle-chat"), "My-Report.md");
        assert!(is_unc_path(r"\\attacker\share\file.html"));
        assert!(is_unc_path("//attacker/share/file.html"));
        assert!(!is_unc_path(r"C:\work\index.html"));
        assert!(open_external_target(r"\\attacker\share\x.html").is_err());
        assert!(open_external_target(r"C:\work\index.html").is_err());
        assert!(open_external_target("javascript:alert(1)").is_err());
        assert!(open_external_target("file:///C:/Windows/win.ini").is_err());
        assert!(open_external_target("cmd:/c calc").is_err());
    }
}
