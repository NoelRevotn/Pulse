//! Agent-agnostic session state: normalized events and status, and atomic
//! writes to `~/.pulse/sessions/<agent>-<session_id>.json`.
//!
//! Adapters in `agents/` turn each agent's payloads into an [`Event`]; this
//! module only knows normalized types, so the bar works the same for any agent.

pub mod models;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Version of the session file format. Bump it on incompatible changes.
pub const SCHEMA_VERSION: u32 = 1;
/// Tool details are truncated to this many characters (privacy rule).
pub const DETAIL_MAX_CHARS: usize = 40;
/// How many recent tool calls a session keeps.
pub const TOOLS_KEPT: usize = 20;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Session open, waiting for the user's next prompt.
    #[default]
    Ready,
    Thinking,
    /// Running a tool; `Session::status_detail` names it.
    Running,
    /// Blocked on the user (permission prompt).
    Waiting,
    Compacting,
    /// Finished the turn.
    Done,
    /// Session ended.
    Idle,
}

impl Status {
    /// Mid-turn: `WORKING` in src/lib/session.ts.
    pub fn working(self) -> bool {
        matches!(
            self,
            Status::Thinking | Status::Running | Status::Waiting | Status::Compacting
        )
    }
}

/// What happened, already translated from the agent's own event names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SessionStart,
    PromptSubmitted,
    ToolStart {
        tool: String,
        detail: Option<String>,
        /// The agent's id for this call, to match its end.
        id: Option<String>,
    },
    ToolEnd {
        id: Option<String>,
    },
    WaitingForUser,
    Compacting,
    Stop,
    /// The user cut the turn short (Esc, a rejected permission): Claude sends
    /// no `Stop` then. Seen in the transcript.
    Interrupted,
    /// The prompt sat idle a while (`idle_prompt`): a turn still "working"
    /// was cut short unseen. Not while waiting on a permission.
    Idle,
    SessionEnd,
}

/// `Session::status_detail` of a turn the user cut short: Done, no alert.
pub const INTERRUPTED: &str = "interrupted";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Tokens {
    #[serde(rename = "in")]
    pub input: u64,
    pub out: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Limit {
    pub pct: f64,
    /// Unix seconds, as agents report it.
    pub resets_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Limits {
    pub five_h: Option<Limit>,
    pub seven_d: Option<Limit>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub name: String,
    pub detail: Option<String>,
    /// Unix milliseconds.
    pub at: u64,
}

/// One session file. Every metric is optional: the UI hides what an agent
/// does not report. `#[serde(default)]` lets newer optional fields be added
/// without breaking files written by older versions.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Session {
    pub v: u32,
    pub agent: String,
    pub session_id: String,
    pub cwd: Option<String>,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub status: Status,
    pub status_detail: Option<String>,
    /// Unix milliseconds.
    pub started_at: u64,
    /// Unix milliseconds; also tells how long the session has been in `status`.
    pub updated_at: u64,
    /// Unix milliseconds of the latest prompt: the current task's start.
    pub turn_started_at: Option<u64>,
    /// Display name when known ("Opus 5.5"), from the statusLine.
    pub model: Option<String>,
    /// API id ("claude-opus-5-5"), from hooks or the transcript.
    pub model_id: Option<String>,
    /// Reasoning effort ("low", "medium", "high"...), as the agent reports it.
    pub effort: Option<String>,
    pub ctx_pct: Option<f64>,
    /// How `ctx_pct` was obtained; the UI can mark estimates.
    pub ctx_source: Option<models::Source>,
    /// Seen starting a new conversation (not resumed, not joined midway):
    /// only such a session can prove its surface's window.
    pub fresh: bool,
    /// Most context tokens this conversation has had (see `models::resolve`).
    pub peak_tokens: u64,
    pub tokens: Option<Tokens>,
    pub cost_usd: Option<f64>,
    pub limits: Option<Limits>,
    pub transcript_path: Option<String>,
    /// Most recent last, at most `TOOLS_KEPT`.
    pub tools: Vec<ToolCall>,
    /// Calls started and not ended yet, as (id, tool): tools run in
    /// parallel, and one ending leaves the others running.
    pub open_tools: Vec<(String, String)>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            v: SCHEMA_VERSION,
            agent: String::new(),
            session_id: String::new(),
            cwd: None,
            project: None,
            branch: None,
            status: Status::default(),
            status_detail: None,
            started_at: 0,
            updated_at: 0,
            turn_started_at: None,
            model: None,
            model_id: None,
            effort: None,
            ctx_pct: None,
            ctx_source: None,
            fresh: false,
            peak_tokens: 0,
            tokens: None,
            cost_usd: None,
            limits: None,
            transcript_path: None,
            tools: Vec::new(),
            open_tools: Vec::new(),
        }
    }
}

impl Session {
    pub fn new(agent: &str, session_id: &str, now_ms: u64) -> Self {
        Self {
            agent: agent.into(),
            session_id: session_id.into(),
            started_at: now_ms,
            updated_at: now_ms,
            ..Self::default()
        }
    }

    /// The status map: how each normalized event moves the session.
    pub fn apply(&mut self, event: Event, now_ms: u64) {
        let cut = match event {
            Event::Interrupted => self.status.working(),
            Event::Idle => matches!(self.status, Status::Thinking | Status::Running),
            _ => true,
        };
        if !cut {
            return; // nothing left to cut short
        }
        self.status_detail = None;
        // A turn's start or end: nothing of the last one is still running.
        if !matches!(
            event,
            Event::ToolStart { .. }
                | Event::ToolEnd { .. }
                | Event::WaitingForUser
                | Event::Compacting
        ) {
            self.open_tools.clear();
        }
        self.status = match event {
            Event::SessionStart => Status::Ready,
            Event::PromptSubmitted => {
                self.turn_started_at = Some(now_ms);
                Status::Thinking
            }
            Event::ToolEnd { id } => {
                self.open_tools
                    .retain(|(open, _)| Some(open) != id.as_ref());
                match self.open_tools.last() {
                    Some((_, tool)) => {
                        self.status_detail = Some(tool.clone());
                        Status::Running
                    }
                    None => Status::Thinking,
                }
            }
            Event::ToolStart { tool, detail, id } => {
                if let Some(id) = id {
                    self.open_tools.push((id, tool.clone()));
                    // A lost end (a crash) must not keep it Running forever.
                    let excess = self.open_tools.len().saturating_sub(TOOLS_KEPT);
                    self.open_tools.drain(..excess);
                }
                let detail = detail.map(|d| truncate(&d, DETAIL_MAX_CHARS));
                self.status_detail = Some(tool.clone());
                self.tools.push(ToolCall {
                    name: tool,
                    detail,
                    at: now_ms,
                });
                let excess = self.tools.len().saturating_sub(TOOLS_KEPT);
                self.tools.drain(..excess);
                Status::Running
            }
            Event::WaitingForUser => Status::Waiting,
            Event::Compacting => Status::Compacting,
            Event::Stop => Status::Done,
            Event::Interrupted | Event::Idle => {
                self.status_detail = Some(INTERRUPTED.into());
                Status::Done
            }
            Event::SessionEnd => Status::Idle,
        };
        self.updated_at = now_ms;
    }

    /// Writes the session atomically: readers see the old file or the new one,
    /// never half of each.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let path = session_path(dir, &self.agent, &self.session_id)?;
        fs::create_dir_all(dir)?;
        write_atomic(&path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn load(dir: &Path, agent: &str, session_id: &str) -> io::Result<Self> {
        let bytes = fs::read(session_path(dir, agent, session_id)?)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// How the cost slot is shown. Chosen in settings (#16).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CostMode {
    /// Usage limits: what a subscription actually spends. Falls back to USD without limits.
    #[default]
    LimitPct,
    Usd,
    Hidden,
}

/// The cost text for the bar, or `None` when there is nothing to show.
pub fn cost_label(s: &Session, mode: CostMode) -> Option<String> {
    let limits = s.limits.as_ref();
    match mode {
        CostMode::Hidden => None,
        CostMode::LimitPct if limits.is_some() => {
            let parts: Vec<String> = [("5h", &limits?.five_h), ("7d", &limits?.seven_d)]
                .into_iter()
                .filter_map(|(name, l)| Some(format!("{name} {:.0}%", l.as_ref()?.pct)))
                .collect();
            (!parts.is_empty()).then(|| parts.join(" · "))
        }
        CostMode::LimitPct | CostMode::Usd => {
            let usd = s.cost_usd?;
            let amount = if usd > 0.0 && usd < 0.01 {
                "<$0.01".to_string()
            } else {
                format!("${usd:.2}")
            };
            // Limits are only reported to subscriptions, where the USD figure is
            // what the same usage would cost on the API, not what was paid.
            Some(if limits.is_some() {
                format!("{amount} API equiv.")
            } else {
                amount
            })
        }
    }
}

/// Loads a session (or starts a new one), lets `change` modify it and saves
/// it, all while holding a lock file. Hooks and the statusLine run as separate
/// processes; without the lock one could overwrite the other's change.
pub fn update(
    dir: &Path,
    agent: &str,
    session_id: &str,
    now_ms: u64,
    change: impl FnOnce(&mut Session),
) -> io::Result<()> {
    let path = session_path(dir, agent, session_id)?; // rejects unsafe ids first
    fs::create_dir_all(dir)?;
    let _lock = Lock::acquire(path.with_extension("lock"))?;
    // A missing or unreadable file starts over rather than staying stuck.
    let mut s = Session::load(dir, agent, session_id)
        .unwrap_or_else(|_| Session::new(agent, session_id, now_ms));
    change(&mut s);
    s.save(dir)
}

/// Writes through a temp file and a rename: readers see the old file or the
/// new one, never half of each.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Unique per process and per write, so two writers (processes or a
    // bar's threads) never share a temp file.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    // On Windows the rename fails while a reader has the file open (the bar
    // reading it, an antivirus scan): such reads take a moment, so retry.
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
}

/// A lock file that exists while held and is removed on drop.
struct Lock(PathBuf);

impl Lock {
    fn acquire(path: PathBuf) -> io::Result<Self> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(500) {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Ok(Self(path)),
                // Windows reports a lock that is still being deleted as PermissionDenied.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
                    ) =>
                {
                    // A writer that crashed leaves its lock behind: break it after 2 s.
                    let stale = fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(2));
                    if stale {
                        let _ = fs::remove_file(&path);
                    } else {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Current time in Unix milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// `~/.pulse`: everything Pulse stores or reads lives here.
pub fn pulse_dir() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".pulse"))
}

/// `~/.pulse/sessions`.
pub fn sessions_dir() -> Option<PathBuf> {
    Some(pulse_dir()?.join("sessions"))
}

/// No hook event and no transcript change for this long: the session is
/// inactive (left open, or its agent died without `SessionEnd`). The
/// default; the user sets it in settings.
pub const INACTIVE_AFTER_MS: u64 = 15 * 60 * 1000;

/// No sign of life for this long: the session is gone (its agent died
/// without `SessionEnd`). It is no longer shown, and its file is removed.
pub const GONE_AFTER_MS: u64 = 24 * 60 * 60 * 1000;

/// Clears `~/.pulse/sessions` when the bar starts: ended sessions an hour
/// on, gone ones, unreadable files, and temp and lock files a crashed writer
/// left. Recent files stay: a hook may be writing them.
pub fn prune(dir: &Path, now_ms: u64) {
    const SETTLED_MS: u64 = 60 * 60 * 1000;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let age = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(0, |d| d.as_millis() as u64);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let remove = if name.ends_with(".tmp") || name.ends_with(".lock") {
            age > 60_000
        } else if name.ends_with(".json") {
            match fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Session>(&b).ok())
            {
                None => age > SETTLED_MS,
                Some(s) => {
                    let quiet = now_ms.saturating_sub(last_activity(&s));
                    (s.status == Status::Idle && quiet > SETTLED_MS) || quiet > GONE_AFTER_MS
                }
            }
        } else {
            false
        };
        if remove {
            let _ = fs::remove_file(&path);
        }
    }
}

/// A session as the bar shows it. Not saved: `inactive` depends on the clock.
#[derive(Serialize, Debug, Clone)]
pub struct Shown {
    #[serde(flatten)]
    pub session: Session,
    pub inactive: bool,
}

/// The latest sign of life: a hook or statusLine update, or the transcript
/// being written (a long turn can go a while without hooks). Only the
/// transcript's modification time is read, never its content.
fn last_activity(s: &Session) -> u64 {
    let written = s
        .transcript_path
        .as_ref()
        .and_then(|p| fs::metadata(p).ok()?.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    s.updated_at.max(written)
}

/// The branch checked out in the repository holding `cwd`, read from its
/// `HEAD` file (no git process, nothing written). A detached HEAD gives the
/// short commit; outside a repository, None.
pub fn git_branch(cwd: &Path) -> Option<String> {
    let (dir, git) = cwd
        .ancestors()
        .map(|d| (d, d.join(".git")))
        .find(|(_, g)| g.exists())?;
    let git_dir = if git.is_dir() {
        git
    } else {
        // A worktree or submodule: `.git` is a file naming the real git dir.
        let text = fs::read_to_string(&git).ok()?;
        dir.join(text.strip_prefix("gitdir:")?.trim())
    };
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
        return (!branch.is_empty()).then(|| branch.to_string());
    }
    // Detached: a commit id. Anything else (another kind of ref) shows nothing.
    (head.len() >= 7 && head.bytes().all(|b| b.is_ascii_hexdigit())).then(|| head[..7].to_string())
}

/// The user's order and removals, set in Details. Kept in the sessions
/// folder so a change refreshes the bar like a session does, and named
/// without `.json` so it is never read as a session.
#[derive(Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct View {
    /// Session ids, most important first. Breaks ties within a status.
    pub order: Vec<String>,
    /// Removed sessions, with their last activity then: hidden until newer.
    pub dismissed: BTreeMap<String, u64>,
}

const VIEW_FILE: &str = "view";

/// The latest usage limits seen, for sessions that have none yet. No `.json`,
/// like `view`, so it is never read as a session nor pruned.
const LIMITS_FILE: &str = "limits";

impl View {
    /// A missing or broken file is an empty view.
    pub fn load(dir: &Path) -> View {
        fs::read(dir.join(VIEW_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Saves it, dropping ids whose session file is gone.
    fn save(mut self, dir: &Path) -> io::Result<()> {
        let live: std::collections::HashSet<String> = read_sessions(dir)
            .into_iter()
            .map(|s| s.session_id)
            .collect();
        self.order.retain(|id| live.contains(id));
        self.dismissed.retain(|id, _| live.contains(id));
        fs::create_dir_all(dir)?;
        write_atomic(&dir.join(VIEW_FILE), &serde_json::to_vec_pretty(&self)?)
    }
}

/// Sets the order from Details, most important first. Sessions not in
/// `ids` (removed ones, for now) keep their places after them.
pub fn set_order(dir: &Path, ids: Vec<String>) -> io::Result<()> {
    let mut view = View::load(dir);
    let before = std::mem::take(&mut view.order);
    for id in ids.into_iter().chain(before) {
        if is_safe_id(&id) && !view.order.contains(&id) {
            view.order.push(id);
        }
    }
    view.save(dir)
}

/// Hides a session until it shows newer activity (a stuck or dead one).
pub fn dismiss(dir: &Path, agent: &str, session_id: &str) -> io::Result<()> {
    let at = last_activity(&Session::load(dir, agent, session_id)?);
    let mut view = View::load(dir);
    view.dismissed.insert(session_id.to_string(), at);
    view.save(dir)
}

/// Every readable session file. Unreadable files are skipped.
fn read_sessions(dir: &Path) -> Vec<Session> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Session>(&fs::read(e.path()).ok()?).ok())
        .collect()
}

/// Sessions still open (not ended) and not removed, the one that most needs
/// the user first: waiting on them, then working, then done, then ready;
/// then the user's order, then the latest change. Inactive sessions go last,
/// so a forgotten one does not hold the pill.
pub fn active_sessions(dir: &Path, now_ms: u64, inactive_after_ms: u64) -> Vec<Shown> {
    let view = View::load(dir);
    let mut sessions: Vec<Shown> = read_sessions(dir)
        .into_iter()
        .filter(|s| s.status != Status::Idle && !s.session_id.is_empty())
        .filter_map(|mut s| {
            let last = last_activity(&s);
            if view
                .dismissed
                .get(&s.session_id)
                .is_some_and(|&at| last <= at)
            {
                return None;
            }
            let quiet = now_ms.saturating_sub(last);
            if quiet >= GONE_AFTER_MS {
                return None;
            }
            let inactive = quiet >= inactive_after_ms;
            // Only active sessions get a card, so only they need their branch.
            if s.branch.is_none() && !inactive {
                s.branch = s.cwd.as_deref().and_then(|c| git_branch(Path::new(c)));
            }
            Some(Shown {
                inactive,
                session: s,
            })
        })
        .collect();
    let place = |id: &str| {
        view.order
            .iter()
            .position(|o| o == id)
            .unwrap_or(usize::MAX)
    };
    // Limits belong to the account, but Claude sends them only after a
    // session's first reply: a new session borrows the latest known ones,
    // kept in a file so they outlive the sessions that reported them.
    // Within a window the % only rises, so the highest unexpired one is the latest.
    // Only limits with a reset time are kept: one without could never expire.
    let timed = |l: &Option<Limit>| l.clone().filter(|l| l.resets_at.is_some());
    let stored: Limits = fs::read(dir.join(LIMITS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<Limits>(&b).ok())
        .map(|l| Limits {
            five_h: timed(&l.five_h),
            seven_d: timed(&l.seven_d),
        })
        .unwrap_or_default();
    let latest = |pick: fn(&Limits) -> &Option<Limit>| {
        sessions
            .iter()
            .filter_map(|s| s.session.limits.as_ref())
            .chain([&stored])
            .filter_map(|l| pick(l).clone())
            .filter(|l| l.resets_at.is_none_or(|r| r.saturating_mul(1000) > now_ms))
            .max_by(|a, b| a.pct.total_cmp(&b.pct))
    };
    let (five_h, seven_d) = (latest(|l| &l.five_h), latest(|l| &l.seven_d));
    let known = Limits {
        five_h: timed(&five_h),
        seven_d: timed(&seven_d),
    };
    // Only on a change: the write refreshes the bar, which reads this again.
    if known != stored && (known.five_h.is_some() || known.seven_d.is_some()) {
        let _ = serde_json::to_vec(&known).map(|b| write_atomic(&dir.join(LIMITS_FILE), &b));
    }
    if five_h.is_some() || seven_d.is_some() {
        for s in &mut sessions {
            let l = s.session.limits.get_or_insert_default();
            if l.five_h.is_none() {
                l.five_h = five_h.clone();
            }
            if l.seven_d.is_none() {
                l.seven_d = seven_d.clone();
            }
        }
    }
    let urgency = |s: &Session| match s.status {
        Status::Waiting => 0,
        Status::Thinking | Status::Running | Status::Compacting => 1,
        Status::Done => 2,
        Status::Ready | Status::Idle => 3,
    };
    sessions.sort_by_key(|s| {
        let s_ = &s.session;
        (
            s.inactive,
            urgency(s_),
            place(&s_.session_id),
            std::cmp::Reverse(s_.updated_at),
        )
    });
    sessions
}

/// Ids come from agent payloads and become file names, so only a safe
/// character set is accepted (no `..`, slashes or drive letters).
pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn session_path(dir: &Path, agent: &str, session_id: &str) -> io::Result<PathBuf> {
    if !is_safe_id(agent) || !is_safe_id(session_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsafe agent or session id",
        ));
    }
    Ok(dir.join(format!("{agent}-{session_id}.json")))
}

fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_branch_is_read_from_git_head() {
        let repo = temp_dir("git-branch");
        let sub = repo.join("src").join("deep");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(
            repo.join(".git/HEAD"),
            "ref: refs/heads/feat/13-hover-card
",
        )
        .unwrap();
        assert_eq!(git_branch(&sub).as_deref(), Some("feat/13-hover-card"));

        fs::write(
            repo.join(".git/HEAD"),
            "3f2a9c1d0e4b5a6978
",
        )
        .unwrap();
        assert_eq!(git_branch(&repo).as_deref(), Some("3f2a9c1"), "detached");

        // A worktree: `.git` is a file pointing at the real git dir.
        let wt = repo.join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(
            repo.join(".git/HEAD"),
            "ref: refs/heads/main
",
        )
        .unwrap();
        fs::write(
            wt.join(".git"),
            format!(
                "gitdir: {}
",
                repo.join(".git").display()
            ),
        )
        .unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("main"));
        // Relative, as `git worktree` may write it: from the folder holding `.git`.
        fs::write(
            wt.join(".git"),
            "gitdir: ../.git
",
        )
        .unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("main"));
        fs::write(
            repo.join(".git/HEAD"),
            "ref: refs/remotes/origin/main
",
        )
        .unwrap();
        assert_eq!(git_branch(&repo), None, "not a branch, not a commit");
        let _ = fs::remove_dir_all(&repo);
    }

    fn ids(shown: &[Shown]) -> Vec<&str> {
        shown
            .iter()
            .map(|s| s.session.session_id.as_str())
            .collect()
    }

    #[test]
    fn the_users_order_breaks_ties_but_never_beats_urgency() {
        let dir = temp_dir("order");
        let now = now_ms();
        for (id, status) in [
            ("a", Status::Ready),
            ("b", Status::Ready),
            ("w", Status::Waiting),
        ] {
            let mut s = Session::new("claude", id, now);
            s.status = status;
            s.save(&dir).unwrap();
        }
        set_order(
            &dir,
            vec![
                "b".into(),
                "a".into(),
                "a".into(),
                "../x".into(),
                "w".into(),
            ],
        )
        .unwrap();
        let shown = active_sessions(&dir, now, INACTIVE_AFTER_MS);
        assert_eq!(ids(&shown), ["w", "b", "a"]);
        // Kept as given, without repeats, unsafe ids or gone sessions.
        assert_eq!(View::load(&dir).order, ["b", "a", "w"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_removed_session_comes_back_only_with_newer_activity() {
        let dir = temp_dir("dismiss");
        let now = now_ms();
        let mut s = Session::new("claude", "s", now - 1000);
        s.status = Status::Thinking;
        s.save(&dir).unwrap();
        dismiss(&dir, "claude", "s").unwrap();
        assert!(active_sessions(&dir, now, INACTIVE_AFTER_MS).is_empty());
        // The same state written again (a statusLine render) keeps it hidden.
        s.save(&dir).unwrap();
        assert!(active_sessions(&dir, now, INACTIVE_AFTER_MS).is_empty());
        // A hook: new activity.
        update(&dir, "claude", "s", now, |s| s.apply(Event::Stop, now)).unwrap();
        assert_eq!(ids(&active_sessions(&dir, now, INACTIVE_AFTER_MS)), ["s"]);
        assert!(dismiss(&dir, "claude", "missing").is_err());
        // A session whose file is gone is dropped from the view on the next save.
        dismiss(&dir, "claude", "s").unwrap();
        fs::remove_file(dir.join("claude-s.json")).unwrap();
        set_order(&dir, vec![]).unwrap();
        assert_eq!(View::load(&dir), View::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_view_file_is_ignored() {
        let dir = temp_dir("view");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(VIEW_FILE), b"{\"order\": 7").unwrap();
        let mut s = Session::new("claude", "s", now_ms());
        s.status = Status::Ready;
        s.save(&dir).unwrap();
        assert_eq!(View::load(&dir), View::default());
        assert_eq!(active_sessions(&dir, now_ms(), INACTIVE_AFTER_MS).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Sets a file's modification time `ago_ms` back.
    fn age(path: &Path, ago_ms: u64) {
        let t = std::time::SystemTime::now() - Duration::from_millis(ago_ms);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn prune_clears_ended_gone_broken_and_leftover_files_only() {
        let dir = temp_dir("prune");
        let now = now_ms();
        const H: u64 = 60 * 60 * 1000;
        let save = |id: &str, status: Status, at: u64| {
            let mut s = Session::new("claude", id, at);
            s.status = status;
            s.save(&dir).unwrap();
            dir.join(format!("claude-{id}.json"))
        };
        let ended_old = save("ended-old", Status::Idle, now - 2 * H);
        let ended_new = save("ended-new", Status::Idle, now - 60_000);
        let gone = save("gone", Status::Thinking, now - 25 * H);
        let quiet = save("quiet", Status::Done, now - 5 * H);
        let broken = dir.join("claude-broken.json");
        fs::write(&broken, b"{not json").unwrap();
        age(&broken, 2 * H);
        let empty = dir.join("claude-empty.json");
        fs::write(&empty, b"").unwrap();
        let tmp = dir.join("claude-x.123.tmp");
        fs::write(&tmp, b"").unwrap();
        age(&tmp, 120_000);
        let lock = dir.join("claude-y.lock");
        fs::write(&lock, b"").unwrap();
        let view = dir.join(VIEW_FILE);
        fs::write(&view, b"{}").unwrap();
        age(&view, 48 * H);

        prune(&dir, now);
        for (path, kept) in [
            (&ended_old, false),
            (&ended_new, true),
            (&gone, false),
            (&quiet, true),
            (&broken, false),
            (&empty, true), // new: a hook may be mid-write
            (&tmp, false),
            (&lock, true),
            (&view, true),
        ] {
            assert_eq!(path.exists(), kept, "{}", path.display());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_or_empty_files_never_stop_the_bar_or_a_hook() {
        let dir = temp_dir("broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("claude-a.json"), b"").unwrap();
        fs::write(dir.join("claude-b.json"), b"{\"status\": 12").unwrap();
        fs::write(dir.join("claude-c.json"), [0xff, 0xfe, 0x00]).unwrap();
        let now = now_ms();
        assert!(active_sessions(&dir, now, INACTIVE_AFTER_MS).is_empty());
        // A hook on a broken file starts the session over.
        update(&dir, "claude", "b", now, |s| s.status = Status::Thinking).unwrap();
        let s = Session::load(&dir, "claude", "b").unwrap();
        assert_eq!(s.status, Status::Thinking);
        assert_eq!(active_sessions(&dir, now, INACTIVE_AFTER_MS).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_session_gone_a_day_is_not_shown() {
        let dir = temp_dir("gone");
        let mut s = Session::new("claude", "old", 1);
        s.status = Status::Waiting;
        s.save(&dir).unwrap();
        assert!(active_sessions(&dir, GONE_AFTER_MS + 2, INACTIVE_AFTER_MS).is_empty());
        assert_eq!(
            active_sessions(&dir, GONE_AFTER_MS - 2, INACTIVE_AFTER_MS).len(),
            1
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_session_borrows_the_latest_unexpired_limits() {
        let dir = temp_dir("borrow");
        let now = now_ms();
        let future = now / 1000 + 3600;
        let lim = |pct, resets_at| Some(Limit { pct, resets_at });
        for (id, limits) in [
            ("new", None),
            (
                "old",
                Some(Limits {
                    five_h: lim(30.0, Some(future)),
                    seven_d: lim(99.0, Some(1)),
                }),
            ),
            (
                "mid",
                Some(Limits {
                    five_h: lim(93.0, Some(future)),
                    seven_d: None,
                }),
            ),
            (
                "week",
                Some(Limits {
                    five_h: None,
                    seven_d: lim(62.0, Some(future)),
                }),
            ),
        ] {
            let mut s = Session::new("claude", id, now);
            s.status = Status::Ready;
            s.limits = limits;
            s.save(&dir).unwrap();
        }
        let shown = active_sessions(&dir, now, INACTIVE_AFTER_MS);
        let pcts = |id: &str| {
            let s = shown.iter().find(|s| s.session.session_id == id).unwrap();
            let l = s.session.limits.as_ref().unwrap();
            (
                l.five_h.as_ref().map(|l| l.pct),
                l.seven_d.as_ref().map(|l| l.pct),
            )
        };
        // The expired 99% weekly window is never borrowed.
        assert_eq!(pcts("new"), (Some(93.0), Some(62.0)));
        // A session missing only one window borrows just that one.
        assert_eq!(pcts("mid"), (Some(93.0), Some(62.0)));
        // Once the sessions that reported them are gone, a new one still gets them.
        for id in ["old", "mid", "week"] {
            fs::remove_file(dir.join(format!("claude-{id}.json"))).unwrap();
        }
        let shown = active_sessions(&dir, now, INACTIVE_AFTER_MS);
        let l = shown[0].session.limits.as_ref().unwrap();
        assert_eq!(l.five_h.as_ref().map(|l| l.pct), Some(93.0));
        assert_eq!(l.seven_d.as_ref().map(|l| l.pct), Some(62.0));
        // A stored limit with no reset time could never expire: not kept.
        let untimed = Limit {
            pct: 50.0,
            resets_at: None,
        };
        let stored = Limits {
            five_h: Some(untimed.clone()),
            seven_d: Some(untimed),
        };
        fs::write(dir.join(LIMITS_FILE), serde_json::to_vec(&stored).unwrap()).unwrap();
        let shown = active_sessions(&dir, now, INACTIVE_AFTER_MS);
        let l = shown[0].session.limits.clone().unwrap_or_default();
        assert_eq!((l.five_h, l.seven_d), (None, None));
        let _ = fs::remove_dir_all(&dir);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pulse-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn active_sessions_put_the_one_needing_the_user_first() {
        let dir = temp_dir("active");
        let save = |id: &str, status: Status, at: u64| {
            let mut s = Session::new("claude", id, at);
            (s.status, s.updated_at) = (status, at);
            s.save(&dir).unwrap();
        };
        save("ended", Status::Idle, 9);
        save("ready", Status::Ready, 8);
        save("done", Status::Done, 7);
        save("old-run", Status::Running, 1);
        save("new-run", Status::Thinking, 5);
        save("waiting", Status::Waiting, 2);
        fs::write(dir.join("claude-broken.json"), "{").unwrap();
        fs::write(dir.join("other.json"), "{}").unwrap(); // valid JSON, not a session
        fs::write(dir.join("claude-x.lock"), "").unwrap();
        let ids = |now| -> Vec<String> {
            active_sessions(&dir, now, INACTIVE_AFTER_MS)
                .into_iter()
                .map(|s| s.session.session_id)
                .collect()
        };
        assert_eq!(ids(10), ["waiting", "new-run", "old-run", "done", "ready"]);
        // 15 min on: the waiting and the old run are inactive and go last.
        let later = 2 + INACTIVE_AFTER_MS;
        assert_eq!(
            ids(later),
            ["new-run", "done", "ready", "waiting", "old-run"]
        );
        assert!(active_sessions(&dir.join("missing"), 10, INACTIVE_AFTER_MS).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_transcript_being_written_keeps_a_session_active() {
        let dir = temp_dir("transcript-activity");
        fs::create_dir_all(&dir).unwrap();
        let transcript = dir.join("t.jsonl");
        fs::write(&transcript, "{}").unwrap();
        let mut s = Session::new("claude", "long-turn", 1);
        s.status = Status::Running;
        s.transcript_path = Some(transcript.to_string_lossy().into_owned());
        s.save(&dir).unwrap();
        // The hooks are old, but the transcript was just written.
        let shown = active_sessions(&dir, now_ms(), INACTIVE_AFTER_MS);
        assert!(!shown[0].inactive);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn status_map() {
        let mut s = Session::new("claude", "s1", 1);
        let cases = [
            (Event::SessionStart, Status::Ready),
            (Event::PromptSubmitted, Status::Thinking),
            (
                Event::ToolStart {
                    tool: "Bash".into(),
                    detail: None,
                    id: None,
                },
                Status::Running,
            ),
            (Event::WaitingForUser, Status::Waiting),
            (Event::ToolEnd { id: None }, Status::Thinking),
            (Event::Compacting, Status::Compacting),
            (Event::Stop, Status::Done),
            (Event::SessionEnd, Status::Idle),
        ];
        for (i, (event, expected)) in cases.into_iter().enumerate() {
            s.apply(event, 10 + i as u64);
            assert_eq!(s.status, expected);
        }
        assert_eq!(s.updated_at, 17);
        assert_eq!(s.started_at, 1);
        assert_eq!(s.turn_started_at, Some(11)); // the prompt, not later events
    }

    #[test]
    fn tool_start_records_tool_and_truncates_detail() {
        let mut s = Session::new("claude", "s1", 0);
        let long = "é".repeat(50); // multi-byte: truncation must respect char boundaries
        s.apply(
            Event::ToolStart {
                tool: "Bash".into(),
                detail: Some(long),
                id: None,
            },
            5,
        );
        assert_eq!(s.status_detail.as_deref(), Some("Bash"));
        let detail = s.tools[0].detail.as_deref().unwrap();
        assert_eq!(detail.chars().count(), DETAIL_MAX_CHARS + 1); // + "…"
        s.apply(Event::Stop, 6);
        assert_eq!(s.status_detail, None);
    }

    #[test]
    fn parallel_tools_keep_it_running_until_the_last_ends() {
        let mut s = Session::new("claude", "s1", 0);
        let start = |tool: &str, id: &str| Event::ToolStart {
            tool: tool.into(),
            detail: None,
            id: Some(id.into()),
        };
        let end = |id: &str| Event::ToolEnd {
            id: Some(id.into()),
        };
        s.apply(Event::PromptSubmitted, 1);
        s.apply(start("Read", "a"), 2);
        s.apply(start("Bash", "b"), 3);
        // One ends: the other is still running, and named.
        s.apply(end("b"), 4);
        assert_eq!(
            (s.status, s.status_detail.as_deref()),
            (Status::Running, Some("Read"))
        );
        // A permission wait in between keeps the open calls.
        s.apply(Event::WaitingForUser, 5);
        s.apply(end("a"), 6);
        assert_eq!(s.status, Status::Thinking);
        // A turn cut short with a call open: the next turn starts clean.
        s.apply(start("Bash", "c"), 7);
        s.apply(Event::Interrupted, 8);
        assert!(s.open_tools.is_empty());
    }

    #[test]
    fn keeps_only_recent_tools() {
        let mut s = Session::new("claude", "s1", 0);
        for i in 0..25 {
            s.apply(
                Event::ToolStart {
                    tool: format!("t{i}"),
                    detail: None,
                    id: None,
                },
                i,
            );
        }
        assert_eq!(s.tools.len(), TOOLS_KEPT);
        assert_eq!(s.tools[0].name, "t5");
        assert_eq!(s.tools.last().unwrap().name, "t24");
    }

    #[test]
    fn save_then_load_roundtrip_and_overwrite() {
        let dir = temp_dir("roundtrip");
        let mut s = Session::new("claude", "abc-123", 1);
        s.tokens = Some(Tokens {
            input: 5,
            ..Tokens::default()
        });
        s.save(&dir).unwrap();
        s.apply(Event::Stop, 2);
        s.save(&dir).unwrap(); // replaces the existing file
        assert_eq!(Session::load(&dir, "claude", "abc-123").unwrap(), s);
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["claude-abc-123.json"]); // no temp file left behind
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schema_field_names() {
        let mut s = Session::new("claude", "s1", 0);
        s.tokens = Some(Tokens::default());
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["v"], 1);
        assert_eq!(json["agent"], "claude");
        assert_eq!(json["status"], "ready");
        assert!(json["tokens"].get("in").is_some());
        // Missing fields fall back to defaults (forward compatibility).
        let old: Session = serde_json::from_str(r#"{"agent":"claude","session_id":"x"}"#).unwrap();
        assert_eq!(old.v, SCHEMA_VERSION);
        assert_eq!(old.status, Status::Ready);
    }

    #[test]
    fn rejects_unsafe_ids() {
        let dir = temp_dir("unsafe");
        for bad in ["", "../x", "a/b", "a\\b", "C:x", "a.b"] {
            assert!(!is_safe_id(bad), "{bad}");
            assert_eq!(
                Session::new("claude", bad, 0)
                    .save(&dir)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert!(is_safe_id("00000000-0000-4000-8000-000000000001"));
        assert!(!dir.exists());
    }

    #[test]
    fn cost_label_modes() {
        let mut s = Session::new("claude", "s1", 0);
        assert_eq!(cost_label(&s, CostMode::LimitPct), None);
        s.cost_usd = Some(0.004);
        assert_eq!(cost_label(&s, CostMode::Usd).as_deref(), Some("<$0.01"));
        // API user (no limits): LimitPct falls back to plain USD.
        s.cost_usd = Some(0.31);
        assert_eq!(cost_label(&s, CostMode::LimitPct).as_deref(), Some("$0.31"));
        // Subscription: limits first; USD is labelled as an API equivalent.
        s.limits = Some(Limits {
            five_h: Some(Limit {
                pct: 31.0,
                resets_at: None,
            }),
            seven_d: Some(Limit {
                pct: 12.4,
                resets_at: None,
            }),
        });
        assert_eq!(
            cost_label(&s, CostMode::LimitPct).as_deref(),
            Some("5h 31% · 7d 12%")
        );
        assert_eq!(
            cost_label(&s, CostMode::Usd).as_deref(),
            Some("$0.31 API equiv.")
        );
        assert_eq!(cost_label(&s, CostMode::Hidden), None);
        assert_eq!(
            serde_json::to_string(&CostMode::LimitPct).unwrap(),
            "\"limit_pct\""
        );
    }

    #[test]
    fn concurrent_updates_are_not_lost() {
        let dir = temp_dir("concurrent");
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    for _ in 0..10 {
                        update(&dir, "claude", "s1", 0, |s| {
                            *s.cost_usd.get_or_insert(0.0) += 1.0;
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let s = Session::load(&dir, "claude", "s1").unwrap();
        assert_eq!(s.cost_usd, Some(80.0));
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["claude-s1.json"]); // no lock or temp file left
        fs::remove_dir_all(&dir).unwrap();
    }
}
