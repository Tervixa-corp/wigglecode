//! Persistent Mode (48h+ Autonomous Invention & Verification Harness).
//!
//! Manages closed-loop multi-day execution:
//! Analyze & Invent -> Implement -> Adversarial Critic & Deterministic Verify -> Prune & Refine -> Final Audit.
//! Externalizes objective, backlog, rejected attempts, and cycle journal to `<workspace>/.wiggle/persistent/<session>/`
//! so long runs survive context compaction, rate-limit backoffs, and app restarts.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersistentPhase {
    AnalyzeAndInvent,
    ImplementUpgrade,
    CriticAndVerify,
    PruneAndRefine,
    FinalAudit,
}

impl PersistentPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::AnalyzeAndInvent => "Analyze & Invent",
            Self::ImplementUpgrade => "Implement & Evolve",
            Self::CriticAndVerify => "Critic & Verify",
            Self::PruneAndRefine => "Prune & Polish",
            Self::FinalAudit => "Final Audit",
        }
    }

    pub fn next_after(self, edits_made: bool) -> Self {
        match self {
            Self::AnalyzeAndInvent => Self::ImplementUpgrade,
            Self::ImplementUpgrade => Self::CriticAndVerify,
            Self::CriticAndVerify => {
                if edits_made {
                    Self::PruneAndRefine
                } else {
                    Self::AnalyzeAndInvent
                }
            }
            Self::PruneAndRefine => Self::AnalyzeAndInvent,
            Self::FinalAudit => Self::FinalAudit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersistentStatus {
    Idle,
    Running,
    Paused,
    WaitingBackoff,
    Satisfied,
    StoppedByUser,
    HorizonReached,
    Failed,
}

impl PersistentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::WaitingBackoff => "backoff",
            Self::Satisfied => "satisfied",
            Self::StoppedByUser => "stopped",
            Self::HorizonReached => "horizon",
            Self::Failed => "failed",
        }
    }

    pub fn is_live(self) -> bool {
        matches!(self, Self::Running | Self::WaitingBackoff)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistentConfig {
    /// Wall-clock budget in hours; `0` means unlimited until AI is satisfied.
    pub max_hours: i64,
    /// Minimum full cycles required before `SATISFIED` can be accepted.
    pub min_cycles_before_satisfied: u32,
    /// Minimum self-audit score (0-100) before `SATISFIED` is accepted.
    pub min_satisfaction_score: u8,
    /// Maximum consecutive non-recoverable errors before pausing/failing.
    pub max_consecutive_errors: u32,
}

impl Default for PersistentConfig {
    fn default() -> Self {
        Self {
            max_hours: 48,
            min_cycles_before_satisfied: 3,
            min_satisfaction_score: 85,
            max_consecutive_errors: 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedVerdict {
    pub satisfied: bool,
    pub score: Option<u8>,
    pub phase_summary: String,
    pub next_focus: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CycleOutcome {
    ContinueNextCycle {
        next_phase: PersistentPhase,
        prompt: String,
        notice: Option<String>,
    },
    Satisfied {
        reason: String,
    },
    HorizonReached {
        elapsed_label: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistentRun {
    pub session_key: String,
    pub workspace: String,
    pub objective: String,
    pub phase: PersistentPhase,
    pub status: PersistentStatus,
    pub cycle: u32,
    pub verified_clean_cycles: u32,
    pub has_verified_since_last_edit: bool,
    pub started_at_unix: u64,
    pub accumulated_active_secs: u64,
    pub config: PersistentConfig,
    pub last_summary: String,
    pub last_next_focus: String,
    pub satisfaction_score: Option<u8>,
    pub retry_attempt: u32,
    pub consecutive_errors: u32,
    pub last_error: String,
    pub next_retry_at_unix: Option<u64>,
    #[serde(skip)]
    pub active_since: Option<Instant>,
    #[serde(skip)]
    pub pending_dispatch_at: Option<Instant>,
    #[serde(skip)]
    pub pending_prompt: Option<String>,
}

impl PersistentRun {
    pub fn start_new(
        session_key: &str,
        workspace: &Path,
        objective: &str,
        config: PersistentConfig,
    ) -> Self {
        let now = unix_now();
        let run = Self {
            session_key: session_key.to_string(),
            workspace: workspace.display().to_string(),
            objective: objective.trim().to_string(),
            phase: PersistentPhase::AnalyzeAndInvent,
            status: PersistentStatus::Running,
            cycle: 1,
            verified_clean_cycles: 0,
            has_verified_since_last_edit: false,
            started_at_unix: now,
            accumulated_active_secs: 0,
            config,
            last_summary: "Starting initial codebase analysis & invention loop".to_string(),
            last_next_focus: "Audit workspace & invent high-impact improvements".to_string(),
            satisfaction_score: None,
            retry_attempt: 0,
            consecutive_errors: 0,
            last_error: String::new(),
            next_retry_at_unix: None,
            active_since: Some(Instant::now()),
            pending_dispatch_at: None,
            pending_prompt: None,
        };
        let _ = run.ensure_ledger_initialized();
        let _ = run.save_state();
        run
    }

    pub fn load_for_session(workspace: &Path, session_key: &str) -> Option<Self> {
        let path = ledger_dir(workspace, session_key).join("state.json");
        let text = fs::read_to_string(path).ok()?;
        let mut run = serde_json::from_str::<Self>(&text).ok()?;
        // Never trust workspace path deserialized from disk state.json; always bind to caller's active workspace.
        run.workspace = workspace.to_string_lossy().to_string();
        run.session_key = session_key.to_string();
        Some(run)
    }

    pub fn ledger_path(&self) -> PathBuf {
        ledger_dir(Path::new(&self.workspace), &self.session_key)
    }

    pub fn state_markdown_path(&self) -> PathBuf {
        self.ledger_path().join("PERSISTENT_STATE.md")
    }

    pub fn total_elapsed_secs(&self) -> u64 {
        let live = self
            .active_since
            .map(|i| i.elapsed().as_secs())
            .unwrap_or(0);
        self.accumulated_active_secs.saturating_add(live)
    }

    pub fn horizon_secs(&self) -> Option<u64> {
        if self.config.max_hours <= 0 {
            None
        } else {
            Some((self.config.max_hours as u64).saturating_mul(3600))
        }
    }

    pub fn horizon_label(&self) -> String {
        if self.config.max_hours <= 0 {
            "Unlimited".to_string()
        } else {
            format!("{}h", self.config.max_hours)
        }
    }

    pub fn is_horizon_exceeded(&self) -> bool {
        self.horizon_secs()
            .map(|limit| self.total_elapsed_secs() >= limit)
            .unwrap_or(false)
    }

    pub fn pause(&mut self) {
        if let Some(started) = self.active_since.take() {
            self.accumulated_active_secs = self
                .accumulated_active_secs
                .saturating_add(started.elapsed().as_secs());
        }
        self.pending_dispatch_at = None;
        self.pending_prompt = None;
        self.next_retry_at_unix = None;
        if self.status.is_live() {
            self.status = PersistentStatus::Paused;
        }
        let _ = self.save_state();
    }

    pub fn resume(&mut self) {
        if self.active_since.is_none() {
            self.active_since = Some(Instant::now());
        }
        self.status = PersistentStatus::Running;
        self.consecutive_errors = 0;
        self.retry_attempt = 0;
        self.next_retry_at_unix = None;
        self.last_error.clear();
        let _ = self.save_state();
    }

    pub fn stop_by_user(&mut self) {
        if let Some(started) = self.active_since.take() {
            self.accumulated_active_secs = self
                .accumulated_active_secs
                .saturating_add(started.elapsed().as_secs());
        }
        self.pending_dispatch_at = None;
        self.pending_prompt = None;
        self.next_retry_at_unix = None;
        self.status = PersistentStatus::StoppedByUser;
        let _ = self.save_state();
    }

    pub fn mark_resumed_dispatch_prompt(&self) -> String {
        let state_file = self.state_markdown_path();
        format!(
            "<wiggle_persistent_harness phase=\"{}\" cycle=\"{}\" resumed=\"true\">\n\
             Resuming Persistent Mode after pause/restart.\n\
             1. Read `{}` and `OBJECTIVE.md` in `{}` first to restore your full invention backlog, accepted wins, and rejected attempts.\n\
             2. Continue seamlessly without asking the user.\n\
             3. End your turn with: `<!-- WIGGLE_PERSISTENT status=\"CONTINUE\" score=\"..\" phase_summary=\"..\" next_focus=\"..\" -->` (or `status=\"SATISFIED\"` ONLY if everything is invented, verified cleanly, and genuinely complete).\n\
             </wiggle_persistent_harness>",
            self.phase.label(),
            self.cycle,
            state_file.display(),
            self.ledger_path().display(),
        )
    }

    pub fn build_initial_engine_wrap(&self, user_prompt: &str) -> String {
        let dir = self.ledger_path();
        let horizon = self.horizon_label();
        format!(
            "{user_prompt}\n\n\
             <wiggle_persistent_harness active=\"true\" cycle=\"1\" phase=\"Analyze & Invent\" horizon=\"{horizon}\">\n\
             You are running in **Tervixa Wiggle Persistent Mode** (long-horizon autonomous execution, up to {horizon} uninterrupted until you are genuinely satisfied).\n\
             Durable ledger directory: `{}`\n\
             - Locked goal: `OBJECTIVE.md`\n\
             - Living backlog, discoveries, accepted wins & rejected attempts: `PERSISTENT_STATE.md`\n\
             - Cycle log: `JOURNAL.jsonl` (maintained by harness)\n\n\
             Operating rules for Cycle 1 (Analyze & Invent):\n\
             1. Analyze the codebase deeply and think beyond the literal request — invent high-value improvements, architecture upgrades, missing edge-case defenses, tests, and UX polish.\n\
             2. Update `PERSISTENT_STATE.md` with your prioritized invention backlog, assumptions verified, and plan.\n\
             3. Begin implementing the highest-leverage item(s) cleanly and run deterministic checks.\n\
             4. Do NOT ask the user to continue unless truly blocked on external credentials/human-only secrets. The harness will automatically trigger follow-up cycles until you pass verification and emit `SATISFIED`.\n\
             5. End your response with this exact machine-readable line:\n\
                `<!-- WIGGLE_PERSISTENT status=\"CONTINUE\" score=\"40\" phase_summary=\"short summary\" next_focus=\"exact next goal\" -->`\n\
             </wiggle_persistent_harness>",
            dir.display()
        )
    }

    pub fn on_turn_completed(&mut self, reply_text: &str, had_edits_this_turn: bool) -> CycleOutcome {
        self.retry_attempt = 0;
        self.consecutive_errors = 0;
        self.last_error.clear();

        if self.is_horizon_exceeded() {
            let elapsed_label = format_hhmm(self.total_elapsed_secs());
            if let Some(started) = self.active_since.take() {
                self.accumulated_active_secs = self
                    .accumulated_active_secs
                    .saturating_add(started.elapsed().as_secs());
            }
            self.status = PersistentStatus::HorizonReached;
            let _ = self.append_journal("horizon_reached", None, "Horizon limit reached");
            let _ = self.save_state();
            return CycleOutcome::HorizonReached { elapsed_label };
        }

        if had_edits_this_turn {
            self.has_verified_since_last_edit = false;
        } else if matches!(
            self.phase,
            PersistentPhase::CriticAndVerify | PersistentPhase::FinalAudit
        ) {
            self.has_verified_since_last_edit = true;
            self.verified_clean_cycles = self.verified_clean_cycles.saturating_add(1);
        }

        let parsed = parse_verdict_marker(reply_text);
        if let Some(ref v) = parsed {
            if !v.phase_summary.is_empty() {
                self.last_summary = v.phase_summary.clone();
            }
            if !v.next_focus.is_empty() {
                self.last_next_focus = v.next_focus.clone();
            }
            if v.score.is_some() {
                self.satisfaction_score = v.score;
            }
        } else {
            self.last_summary = format!("Completed {} cycle {}", self.phase.label(), self.cycle);
        }

        let _ = self.append_journal(
            "cycle_done",
            parsed.as_ref().and_then(|v| v.score),
            &self.last_summary,
        );

        let wants_satisfied = parsed.as_ref().map(|v| v.satisfied).unwrap_or(false);
        let score_ok = parsed
            .as_ref()
            .and_then(|v| v.score)
            .map(|s| s >= self.config.min_satisfaction_score)
            .unwrap_or(false);
        let cycles_ok = self.cycle >= self.config.min_cycles_before_satisfied;
        let verified_ok = self.has_verified_since_last_edit
            && (self.phase == PersistentPhase::CriticAndVerify
                || self.phase == PersistentPhase::FinalAudit);

        if wants_satisfied && cycles_ok && verified_ok && score_ok {
            if let Some(started) = self.active_since.take() {
                self.accumulated_active_secs = self
                    .accumulated_active_secs
                    .saturating_add(started.elapsed().as_secs());
            }
            self.status = PersistentStatus::Satisfied;
            let reason = format!(
                "Completed {} cycle(s) in {} (self-audit score: {}/100). {}",
                self.cycle,
                format_hhmm(self.total_elapsed_secs()),
                self.satisfaction_score.unwrap_or(100),
                self.last_summary
            );
            let _ = self.save_state();
            return CycleOutcome::Satisfied { reason };
        }

        let mut notice = None;
        let next_phase = if wants_satisfied {
            // Premature-stop guard: force adversarial verification / final audit first!
            notice = Some(format!(
                "Critic Gate rejected early stop at cycle {} -> forcing Critic & Verify pass",
                self.cycle
            ));
            PersistentPhase::CriticAndVerify
        } else {
            self.phase.next_after(had_edits_this_turn)
        };

        self.cycle = self.cycle.saturating_add(1);
        self.phase = next_phase;
        self.status = PersistentStatus::Running;
        let prompt = self.build_cycle_prompt(wants_satisfied);
        let _ = self.save_state();

        CycleOutcome::ContinueNextCycle {
            next_phase,
            prompt,
            notice,
        }
    }

    /// Returns `Some(delay_secs)` if transient error should be retried with backoff;
    /// returns `None` if fatal or max consecutive errors reached.
    pub fn on_turn_failed(&mut self, err: &str) -> Option<u64> {
        self.consecutive_errors = self.consecutive_errors.saturating_add(1);
        self.last_error = err.to_string();

        if self.consecutive_errors > self.config.max_consecutive_errors || !classify_transient_error(err) {
            if let Some(started) = self.active_since.take() {
                self.accumulated_active_secs = self
                    .accumulated_active_secs
                    .saturating_add(started.elapsed().as_secs());
            }
            self.status = PersistentStatus::Failed;
            let _ = self.append_journal("failed", None, err);
            let _ = self.save_state();
            return None;
        }

        let delay_secs = match self.retry_attempt {
            0 => 15,
            1 => 30,
            2 => 60,
            3 => 120,
            _ => 300,
        };
        self.retry_attempt = self.retry_attempt.saturating_add(1);
        self.status = PersistentStatus::WaitingBackoff;
        self.next_retry_at_unix = Some(unix_now().saturating_add(delay_secs));
        let _ = self.append_journal("backoff", None, &format!("Retry in {delay_secs}s: {err}"));
        let _ = self.save_state();
        Some(delay_secs)
    }

    pub fn build_cycle_prompt(&self, rejected_premature_stop: bool) -> String {
        let dir = self.ledger_path();
        let state_md = self.state_markdown_path();
        let elapsed = format_hhmm(self.total_elapsed_secs());
        let horizon = self.horizon_label();

        let directive = match self.phase {
            PersistentPhase::AnalyzeAndInvent => {
                "Phase: **Analyze & Invent**.\n\
                 1. Re-read `OBJECTIVE.md` and `PERSISTENT_STATE.md`. Inspect the codebase freshly.\n\
                 2. Invent genuinely better ideas, missing capabilities, reliability/performance upgrades, edge-case coverage, or UX refinements beyond what exists now.\n\
                 3. Record new ideas in `PERSISTENT_STATE.md` (and avoid repeating items listed under Rejected Attempts).\n\
                 4. Start executing the highest-value new upgrade cleanly."
            }
            PersistentPhase::ImplementUpgrade => {
                "Phase: **Implement & Evolve**.\n\
                 1. Pull the highest-impact pending invention from `PERSISTENT_STATE.md` (`next_focus`).\n\
                 2. Write clean, modular, production-grade code and comprehensive tests — do not duplicate logic or cut corners.\n\
                 3. Update `PERSISTENT_STATE.md` with files changed and next verification steps."
            }
            PersistentPhase::CriticAndVerify => {
                if rejected_premature_stop {
                    "Phase: **Critic & Verify Gate** (early completion claim was intercepted!).\n\
                     Do NOT trust memory. Act as an adversarial senior reviewer:\n\
                     1. Check `git diff` / modified files line-by-line for bugs, dead code, race conditions, UX glitches, or missing edge cases.\n\
                     2. Run ALL relevant compilers, linters, and test suites (`cargo test`, `npm test`, `node --check`, etc.) cleanly and fix any failure.\n\
                     3. If gaps or new high-leverage improvements remain, log them in `PERSISTENT_STATE.md` and set `status=\"CONTINUE\"`. Only set `status=\"SATISFIED\"` (with `score >= 85`) if deterministic checks pass 100% AND nothing meaningful remains to invent."
                } else {
                    "Phase: **Adversarial Critic & Deterministic Verify**.\n\
                     1. Independently audit the recent changes like a strict reviewer — check edge cases, error paths, types, and UI polish.\n\
                     2. Run the project's real build/lint/test suite and capture exact pass/fail evidence.\n\
                     3. If anything fails or feels sub-par, fix it or log the failure in `PERSISTENT_STATE.md` (`Rejected Attempts` if rolling back). Update `PERSISTENT_STATE.md`."
                }
            }
            PersistentPhase::PruneAndRefine => {
                "Phase: **Prune & Polish**.\n\
                 1. Simplify complex code paths, eliminate duplicated logic, remove dead helpers/unused imports, and sharpen docstrings.\n\
                 2. Audit UI/UX polish, keyboard ergonomics, and responsiveness.\n\
                 3. Re-run checks to confirm simplifications stay 100% green and update `PERSISTENT_STATE.md`."
            }
            PersistentPhase::FinalAudit => {
                "Phase: **Final Audit & Morning Report**.\n\
                 1. Run the full verification suite cleanly across the whole project.\n\
                 2. Summarize every verified invention, file changed, and test result clearly for the user.\n\
                 3. Emit `status=\"SATISFIED\"` if completely green."
            }
        };

        format!(
            "<wiggle_persistent_harness cycle=\"{}\" phase=\"{}\" elapsed=\"{elapsed}\" horizon=\"{horizon}\">\n\
             Ledger: `{}` | State file: `{}`\n\
             Last summary: {}\n\
             Suggested next focus: {}\n\n\
             {directive}\n\n\
             At the end of this turn, output this exact single-line marker:\n\
             `<!-- WIGGLE_PERSISTENT status=\"CONTINUE|SATISFIED\" score=\"0-100\" phase_summary=\"what you did/verified\" next_focus=\"next concrete step\" -->`\n\
             </wiggle_persistent_harness>",
            self.cycle,
            self.phase.label(),
            dir.display(),
            state_md.display(),
            self.last_summary,
            self.last_next_focus,
        )
    }

    pub fn save_state(&self) -> std::io::Result<()> {
        let dir = self.ledger_path();
        fs::create_dir_all(&dir)?;
        let path = dir.join("state.json");
        let tmp = dir.join("state.json.tmp");
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        fs::write(&tmp, json)?;
        fs::rename(tmp, path)
    }

    fn ensure_ledger_initialized(&self) -> std::io::Result<()> {
        let dir = self.ledger_path();
        fs::create_dir_all(&dir)?;
        let obj_path = dir.join("OBJECTIVE.md");
        if !obj_path.exists() {
            let content = format!(
                "# Persistent Run Objective (Locked)\n\n\
                 - **Session:** `{}`\n\
                 - **Horizon:** `{}`\n\
                 - **Objective:**\n\n{}\n",
                self.session_key,
                self.horizon_label(),
                self.objective
            );
            fs::write(obj_path, content)?;
        }
        let state_md = self.state_markdown_path();
        if !state_md.exists() {
            let initial = "# Persistent State & Invention Backlog\n\n\
                           ## Current Status\n- Initialized Cycle 1 (Analyze & Invent)\n\n\
                           ## Prioritized Invention Backlog\n- (Agent: populate during Cycle 1)\n\n\
                           ## Accepted Inventions & Verified Wins\n- (None yet)\n\n\
                           ## Rejected Attempts (Do Not Repeat)\n- (None yet)\n";
            fs::write(state_md, initial)?;
        }
        let journal = dir.join("JOURNAL.jsonl");
        if !journal.exists() {
            fs::write(journal, "")?;
        }
        Ok(())
    }

    fn append_journal(&self, event: &str, score: Option<u8>, summary: &str) -> std::io::Result<()> {
        let dir = self.ledger_path();
        fs::create_dir_all(&dir)?;
        let path = dir.join("JOURNAL.jsonl");
        let entry = serde_json::json!({
            "ts": unix_now(),
            "cycle": self.cycle,
            "phase": self.phase.label(),
            "status": self.status.as_str(),
            "event": event,
            "score": score,
            "elapsed_secs": self.total_elapsed_secs(),
            "summary": summary,
        });
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(f, "{entry}")?;
        Ok(())
    }
}

pub fn ledger_dir(workspace: &Path, session_key: &str) -> PathBuf {
    let safe_key: String = session_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(64)
        .collect();
    let folder = if safe_key.is_empty() {
        "default".to_string()
    } else {
        safe_key
    };
    workspace.join(".wiggle").join("persistent").join(folder)
}

pub fn parse_verdict_marker(text: &str) -> Option<ParsedVerdict> {
    let marker = "WIGGLE_PERSISTENT";
    let idx = text.rfind(marker)?;
    let tail = &text[idx + marker.len()..];
    let mut end = tail.find("-->").unwrap_or_else(|| tail.len().min(600));
    while end > 0 && !tail.is_char_boundary(end) {
        end -= 1;
    }
    let raw = &tail[..end];

    let status = extract_attr(raw, "status")
        .unwrap_or_else(|| "CONTINUE".to_string())
        .to_ascii_uppercase();
    let score = extract_attr(raw, "score")
        .and_then(|s| s.trim_end_matches('%').parse::<u8>().ok())
        .map(|s| s.min(100));
    let phase_summary = extract_attr(raw, "phase_summary").unwrap_or_default();
    let next_focus = extract_attr(raw, "next_focus").unwrap_or_default();

    Some(ParsedVerdict {
        satisfied: status == "SATISFIED",
        score,
        phase_summary,
        next_focus,
    })
}

fn extract_attr(raw: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=");
    let pos = raw.find(&pattern)?;
    let after = raw[pos + pattern.len()..].trim_start();
    if let Some(rest) = after.strip_prefix('"') {
        let close = rest.find('"')?;
        return Some(rest[..close].trim().to_string());
    }
    if let Some(rest) = after.strip_prefix('\'') {
        let close = rest.find('\'')?;
        return Some(rest[..close].trim().to_string());
    }
    let token: String = after
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '-' && *c != '>')
        .collect();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

pub fn classify_transient_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    if lower.contains("unauthorized")
        || lower.contains("invalid api key")
        || lower.contains("authentication")
        || lower.contains("billing")
        || lower.contains("binary not found")
    {
        return false;
    }
    [
        "429",
        "rate limit",
        "rate_limit",
        "too many requests",
        "overloaded",
        "timeout",
        "timed out",
        "temporarily unavailable",
        "502",
        "503",
        "504",
        "connection reset",
        "connection refused",
        "network",
        "broken pipe",
        "unexpected eof",
        "try again",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn format_hhmm(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(windows)]
pub fn set_system_keep_awake(active: bool) {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }
    unsafe {
        if active {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(not(windows))]
pub fn set_system_keep_awake(_active: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_verdict_marker_cleanly() {
        let reply = "All done!\n<!-- WIGGLE_PERSISTENT status=\"SATISFIED\" score=\"92\" phase_summary=\"Built feature + passed 42 tests\" next_focus=\"none\" -->";
        let v = parse_verdict_marker(reply).expect("marker");
        assert!(v.satisfied);
        assert_eq!(v.score, Some(92));
        assert_eq!(v.phase_summary, "Built feature + passed 42 tests");
        assert_eq!(v.next_focus, "none");
    }

    #[test]
    fn blocks_premature_satisfied_until_min_cycles_and_critic_verify() {
        let tmp = std::env::temp_dir().join(format!("wiggle-pers-test-{}", unix_now()));
        let mut run = PersistentRun::start_new(
            "sess_1",
            &tmp,
            "Build an awesome compiler feature",
            PersistentConfig {
                max_hours: 48,
                min_cycles_before_satisfied: 3,
                min_satisfaction_score: 85,
                max_consecutive_errors: 5,
            },
        );
        let early_reply = "<!-- WIGGLE_PERSISTENT status=\"SATISFIED\" score=\"98\" phase_summary=\"Looks fine\" next_focus=\"done\" -->";
        match run.on_turn_completed(early_reply, true) {
            CycleOutcome::ContinueNextCycle { next_phase, notice, .. } => {
                assert_eq!(next_phase, PersistentPhase::CriticAndVerify);
                assert!(notice.is_some());
            }
            other => panic!("expected critic gate continue, got {other:?}"),
        }

        // Simulate completing CriticAndVerify cleanly at cycle 2, still < 3 min cycles:
        match run.on_turn_completed(early_reply, false) {
            CycleOutcome::ContinueNextCycle { next_phase, .. } => {
                assert_eq!(next_phase, PersistentPhase::CriticAndVerify);
            }
            other => panic!("expected continue before cycle 3, got {other:?}"),
        }

        // Now cycle 3 in CriticAndVerify with no unverified edits and score >= 85 -> allowed!
        match run.on_turn_completed(early_reply, false) {
            CycleOutcome::Satisfied { .. } => {}
            other => panic!("expected Satisfied at cycle 3 after clean verify, got {other:?}"),
        }
        let loaded = PersistentRun::load_for_session(&tmp, "sess_1").expect("saved state");
        assert_eq!(loaded.status, PersistentStatus::Satisfied);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn transient_error_uses_exponential_backoff_and_fatal_stops() {
        let tmp = std::env::temp_dir().join(format!("wiggle-pers-err-{}", unix_now()));
        let mut run = PersistentRun::start_new("sess_e", &tmp, "Task", PersistentConfig::default());
        assert_eq!(run.on_turn_failed("HTTP 429 rate limit exceeded"), Some(15));
        assert_eq!(run.status, PersistentStatus::WaitingBackoff);
        assert_eq!(run.on_turn_failed("503 overloaded"), Some(30));
        assert_eq!(run.on_turn_failed("invalid api key"), None);
        assert_eq!(run.status, PersistentStatus::Failed);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn enforces_horizon_cap() {
        let tmp = std::env::temp_dir().join(format!("wiggle-pers-hor-{}", unix_now()));
        let mut run = PersistentRun::start_new("sess_h", &tmp, "Task", PersistentConfig::default());
        run.accumulated_active_secs = 48 * 3600;
        match run.on_turn_completed("progress", false) {
            CycleOutcome::HorizonReached { .. } => {}
            other => panic!("expected HorizonReached, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
