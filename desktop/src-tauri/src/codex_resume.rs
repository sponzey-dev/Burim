use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::mem::{MaybeUninit, size_of};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{CommandBuilder, MasterPty};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Text, i18n::Message, project_path, watch};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Resume {
    // Explicit null means a fresh prompt. A missing field is a malformed record.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub(super) id: Option<String>,
    cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home: Option<PathBuf>,
    executable: PathBuf,
    installation: Installation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launcher: Option<PathBuf>,
    no_daemon: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Installation {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Candidate {
    launcher: PathBuf,
    executable: PathBuf,
    installation: Installation,
}

impl Candidate {
    pub(super) fn at(path: &Path, projects: &[PathBuf]) -> Option<Self> {
        if !path.is_absolute() || projects.iter().any(|p| path.starts_with(p)) {
            return None;
        }
        let launcher = path.parent()?.canonicalize().ok()?.join(path.file_name()?);
        let executable = launcher.canonicalize().ok()?;
        if projects
            .iter()
            .any(|p| launcher.starts_with(p) || executable.starts_with(p))
        {
            return None;
        }
        let installation = Installation::read(&executable)?;
        Some(Self {
            launcher,
            executable,
            installation,
        })
    }

    pub(super) fn launcher(&self) -> &Path {
        &self.launcher
    }

    pub(super) fn is_current(&self) -> bool {
        Self::at(&self.launcher, &[]).as_ref() == Some(self)
    }

    // Verify the binary as data, never by invoking its --version command.
    pub(super) fn signed_by(&self, agent: crate::agent_launch::Agent) -> bool {
        use crate::agent_launch::Agent;
        let requirement = match agent {
            Agent::Codex => {
                r#"anchor apple generic and identifier "codex" and certificate leaf[subject.OU] = "2DC432GLL2""#
            }
            Agent::Claude => {
                r#"anchor apple generic and identifier "com.anthropic.claude-code" and certificate leaf[subject.OU] = "Q6L2SF6YDW""#
            }
        };
        std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "-R"])
            .arg(format!(
                "={requirement} and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
            ))
            .arg(&self.executable)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    pub(super) fn accepts(&self, next: &Self, verify: impl FnOnce(&Self) -> bool) -> bool {
        if self.launcher != next.launcher {
            return false;
        }
        // Only a version component may change behind the same entry point.
        let old = self.executable.components().collect::<Vec<_>>();
        let new = next.executable.components().collect::<Vec<_>>();
        let version = |part: &std::path::Component<'_>| {
            let s = part.as_os_str().as_bytes();
            s.first().is_some_and(u8::is_ascii_digit)
                && s.iter()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(b))
        };
        old.len() == new.len()
            && old
                .iter()
                .zip(&new)
                .all(|(a, b)| a == b || (version(a) && version(b)))
            && (self == next || verify(next))
            && next.is_current()
    }

    fn find_in(paths: impl IntoIterator<Item = PathBuf>, projects: &[PathBuf]) -> Option<Self> {
        paths.into_iter().find_map(|dir| {
            if !dir.is_absolute() || projects.iter().any(|root| dir.starts_with(root)) {
                return None;
            }
            let candidate = Self::at(&dir.join("codex"), projects)?;
            (candidate.executable.file_name() == Some(OsStr::new("codex"))).then_some(candidate)
        })
    }

    pub(super) fn find(projects: &[PathBuf]) -> Option<Self> {
        let path = env::var_os("PATH").unwrap_or_default();
        // Apps opened from Finder may not inherit the login shell's Homebrew path.
        let home_bin = crate::skills::Repository::skills_home()
            .ok()
            .map(|home| home.join(".local/bin"));
        Self::find_in(
            env::split_paths(&path)
                .chain([
                    PathBuf::from("/opt/homebrew/bin"),
                    PathBuf::from("/usr/local/bin"),
                ])
                .chain(home_bin),
            projects,
        )
    }

    pub(super) fn conversation(self, cwd: PathBuf, id: String) -> Resume {
        Resume {
            id: Some(id),
            home: crate::codex_title::codex_home().ok(),
            cwd,
            executable: self.executable,
            launcher: Some(self.launcher),
            installation: self.installation,
            no_daemon: false,
        }
    }

    pub(super) fn executable(&self) -> &Path {
        &self.executable
    }
}

impl Installation {
    fn read(path: &Path) -> Option<Self> {
        let file = fs::metadata(path).ok()?;
        (file.is_file() && file.mode() & 0o111 != 0).then(|| Self {
            device: file.dev(),
            inode: file.ino(),
            size: file.len(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}

pub(super) fn session_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

impl Resume {
    pub(super) fn executable(&self) -> &Path {
        &self.executable
    }

    pub(super) fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub(super) fn same_profile(&self) -> bool {
        self.home
            .as_ref()
            .is_none_or(|home| crate::codex_title::codex_home().as_ref().ok() == Some(home))
    }

    pub(super) fn matches_restore(&self, live: &Self) -> bool {
        self.id.is_some()
            && self.id == live.id
            && self.cwd == live.cwd
            && self.home == live.home
            && self.executable == live.executable
            && self.installation == live.installation
            && self.no_daemon == live.no_daemon
    }

    fn validate_scope(&self, workspace: &Path) -> Result<(), Text> {
        if !self.same_profile() {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        let valid_cwd = project_path::project_directory(&self.cwd)
            .is_ok_and(|path| path == self.cwd && path.starts_with(workspace));
        if !valid_cwd || self.id.as_deref().is_some_and(|id| !session_id(id)) {
            return Err(Message::new("workspace_restore.codex_path_changed").into());
        }
        Ok(())
    }

    fn installation_matches(&self, workspace: &Path) -> bool {
        let homebrew = Path::new("/opt/homebrew/Caskroom/codex");
        let homebrew_launcher = Path::new("/opt/homebrew/bin/codex");
        let launcher = self.launcher.as_deref().or_else(|| {
            // Older records only saved the resolved binary.
            (self.executable.starts_with(homebrew)
                && homebrew_launcher
                    .canonicalize()
                    .is_ok_and(|bin| bin.starts_with(homebrew)))
            .then_some(homebrew_launcher)
        });
        self.executable.is_absolute()
            && self.executable.file_name() == Some(OsStr::new("codex"))
            && !self.executable.starts_with(workspace)
            && self.executable.canonicalize().as_ref().ok() == Some(&self.executable)
            && Installation::read(&self.executable).as_ref() == Some(&self.installation)
            && launcher.is_none_or(|path| {
                path.is_absolute()
                    && !path.starts_with(workspace)
                    && path.canonicalize().as_ref().ok() == Some(&self.executable)
            })
    }

    fn adopt(&mut self, candidate: Candidate) {
        self.launcher = Some(candidate.launcher);
        self.executable = candidate.executable;
        self.installation = candidate.installation;
    }

    // An install confirmation authorizes the binary only. Never use it as
    // permission to resume an unverified ID or a different workspace.
    fn verified_source(&self, root: &Path, projects: &[PathBuf]) -> bool {
        self.id.as_deref().is_some_and(|id| {
            crate::conversation_recovery::belongs(root, &self.cwd, projects)
                && matches!(
                    crate::conversation_recovery::codex_source(&self.cwd, id),
                    Some(crate::codex_history::Source::File(_))
                )
        })
    }

    pub(super) fn resolve_update(
        &mut self,
        root: &Path,
        projects: &[PathBuf],
        program: Option<&Path>,
    ) -> Result<(), Text> {
        if !self.needs_confirmation(root) {
            return Ok(());
        }
        // Approving a different binary cannot repair a missing rollout.
        if !self.verified_source(root, projects) {
            return Err(Message::new("workspace_restore.codex_source_missing").into());
        }
        if self.home.is_none() {
            return Ok(());
        }
        let launcher = match self.launcher.as_deref() {
            Some(path) => path,
            None if self.executable.starts_with("/opt/homebrew/Caskroom/codex") => {
                Path::new("/opt/homebrew/bin/codex")
            }
            None => return Ok(()),
        };
        let old = Candidate {
            launcher: launcher.to_owned(),
            executable: self.executable.clone(),
            installation: self.installation.clone(),
        };
        let Some(next) = Candidate::at(program.unwrap_or(launcher), projects) else {
            return Ok(());
        };
        if next.executable.file_name() == Some(OsStr::new("codex"))
            && old.accepts(&next, |bin| {
                bin.signed_by(crate::agent_launch::Agent::Codex)
            })
        {
            self.adopt(next);
        }
        Ok(())
    }

    pub(super) fn needs_confirmation(&self, workspace: &Path) -> bool {
        self.id.is_some()
            && self.validate_scope(workspace).is_ok()
            && !self.installation_matches(workspace)
    }

    pub(super) fn command(&self, workspace: &Path) -> Result<CommandBuilder, Text> {
        self.validate_scope(workspace)?;
        if !self.installation_matches(workspace) {
            return Err(Message::new("workspace_restore.codex_installation_changed").into());
        }
        Ok(self.command_for(&self.executable))
    }

    pub(super) fn retry_command(
        &self,
        workspace: &Path,
        projects: &[PathBuf],
        confirmed: &Candidate,
    ) -> Result<CommandBuilder, Text> {
        self.validate_scope(workspace)?;
        if !self.verified_source(workspace, projects) {
            return Err(Message::new("workspace_restore.codex_source_missing").into());
        }
        if Candidate::find(projects).as_ref() != Some(confirmed) {
            return Err(Message::new("workspace_restore.codex_candidate_changed").into());
        }
        Ok(self.command_for(&confirmed.executable))
    }

    fn command_for(&self, executable: &Path) -> CommandBuilder {
        let mut command = CommandBuilder::new(executable);
        if let Some(id) = &self.id {
            command.args(["resume", id]);
        }
        if self.no_daemon {
            command.arg("--no-daemon");
        }
        command.cwd(&self.cwd);
        command
    }
}

// Recognize only OSC 7577 in PTY order. The WebView may be hidden, busy
// rendering scrollback or disposed. Keep at most one bounded ASCII packet.
#[derive(Default)]
pub(super) struct ReportStream {
    matched: usize,
    body: String,
    escape: bool,
}

impl ReportStream {
    pub(super) fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(&str)) {
        const PREFIX: &[u8] = b"\x1b]7577;";
        for &byte in bytes {
            if self.matched == PREFIX.len() {
                if (self.escape && byte == b'\\') || (!self.escape && byte == 7) {
                    emit(&self.body);
                } else if !self.escape {
                    if byte == 27 {
                        self.escape = true;
                        continue;
                    }
                    if self.body.len() < 2048 && byte.is_ascii_graphic() {
                        self.body.push(byte as char);
                        continue;
                    }
                }
                self.matched = usize::from(self.escape);
                self.body.clear();
                self.escape = false;
            }
            if byte == PREFIX[self.matched] {
                self.matched += 1;
            } else {
                self.matched = usize::from(byte == 27);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Reports {
    token: String,
    // Only the initial command issued to restore this PTY, never a fallback
    // for a later clear, registration, or user-submitted command.
    pub(super) restored: Option<Resume>,
    owner: Option<Owner>,
    last_time: i64,
    generation: u64,
    confirmed: bool,
    // Only an authenticated clear permits a new, explicit picker choice.
    // An unsupported registration also leaves resume empty, but must not.
    cleared: bool,
    manual: bool,
    recovered: bool,
    resume: Option<Resume>,
    previous: Option<PreviousDisplay>,
}

// A revoked registration must never become a launch command. Only a view
// that observed this revision may retain its label across the interruption.
struct PreviousDisplay {
    revision: u64,
    id: String,
    cwd: PathBuf,
    home: Option<PathBuf>,
    since: std::time::Instant,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub(super) struct Owner {
    pid: i32,
    started: (u64, u64),
}

// Optional, read-only fallback for Codex versions exposing this metadata.
// Unknown schemas, unavailable stores and ambiguous results fail closed.
fn metadata_row(home: &Path, file: &str, sql: String) -> Option<String> {
    let path = home.join(file);
    if !path.is_file() || path.canonicalize().ok()? != path {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/sqlite3")
        .args(["-batch", "-readonly", "-init", "/dev/null", "-safe"])
        .arg(path)
        .arg(sql)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    (out.status.success() && text.lines().count() == 1).then(|| text.trim_end().to_owned())
}

fn only_thread(home: &Path, cwd: &Path) -> Option<(String, u64)> {
    let dir = cwd.to_str()?.replace('\'', "''");
    let state = metadata_row(
        home,
        "state_5.sqlite",
        format!("SELECT id,updated_at_ms FROM threads WHERE archived=0 AND cwd='{dir}' LIMIT 2"),
    )?;
    let (id, updated) = state.split_once('|')?;
    Some((id.to_owned(), updated.parse().ok()?))
}

impl Resume {
    // A previously saved name and its link can survive in separate stores
    // when an older version persisted the tab with a null ID.
    pub(super) fn matching_saved_tab(&self, root: &Path, name: &str) -> Option<Self> {
        use crate::agent_launch::{Agent, Conversation};
        if self.id.is_some()
            || self.cwd != root
            || !self.same_profile()
            || !self.installation_matches(root)
        {
            return None;
        }
        let Conversation::Codex(saved) = Conversation::latest(root, Agent::Codex).ok()? else {
            return None;
        };
        let id = saved.id.as_ref()?;
        if saved.cwd != root
            || saved.executable != self.executable
            || !saved.installation_matches(root)
            || !saved.same_profile()
            || crate::codex_title::titles().get(id)?.as_str() != name
            || only_thread(saved.home.as_deref()?, root)?.0 != *id
        {
            return None;
        }
        let crate::codex_history::Source::File(_) =
            crate::conversation_recovery::codex_source(root, id)?
        else {
            return None;
        };
        Some(saved)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Recovery {
    History,
    Restored,
}

impl Owner {
    // A shared daemon can serve many terminals. Only this foreground TUI's
    // own history reads count, and only for the lifetime of this exact PID.
    pub(super) fn resumed_thread(
        &self,
        cwd: &Path,
        restored: Option<&str>,
    ) -> Option<(String, Recovery)> {
        let home = watch::codex_profile(self.pid)?;
        if home != crate::codex_title::codex_home().ok()? {
            return None;
        }
        let (sec, micros) = self.started;
        let pid = self.pid;
        let nanos = micros * 1000;
        let row = metadata_row(
            &home,
            "logs_2.sqlite",
            format!(
                "SELECT count(*),min(thread_id),min(process_uuid) FROM (
             SELECT DISTINCT thread_id,process_uuid FROM logs
             WHERE ts >= {sec} AND (ts > {sec} OR ts_nanos >= {nanos})
             AND process_uuid GLOB 'pid:{pid}:*'
             AND target='codex_tui::app::history_pagination' AND thread_id IS NOT NULL LIMIT 2)"
            ),
        )?;
        // An empty result is distinct from an unreadable log or conflicting
        // reads. Only a Burim restore can supply the ID in that case.
        let (id, proof) = if row == "0||" {
            (restored?, Recovery::Restored)
        } else {
            let (id, process) = row.strip_prefix("1|")?.split_once('|')?;
            if !session_id(process.strip_prefix(&format!("pid:{pid}:"))?) {
                return None;
            }
            (id, Recovery::History)
        };
        if !session_id(id) {
            return None;
        }
        // A read from this process and an explicit resume must agree. Other
        // threads in the directory don't disqualify that exact active ID.
        if let Some((arg, _)) = watch::codex_resume_args(pid) {
            if arg != id {
                return None;
            }
            let dir = cwd.to_str()?.replace('\'', "''");
            let active = metadata_row(
                &home,
                "state_5.sqlite",
                format!(
                    "SELECT id FROM threads WHERE id='{id}' AND archived=0 AND cwd='{dir}' LIMIT 2"
                ),
            )?;
            return (active == id).then_some((active, proof));
        }
        if proof == Recovery::Restored {
            return None;
        }
        // A bare invocation can have opened a picker. Require one active
        // thread updated since launch before inferring its identity.
        let (live, updated) = only_thread(&home, cwd)?;
        (live == id && updated >= sec * 1000 + micros / 1000).then(|| (id.to_owned(), proof))
    }

    pub(super) fn started_at(&self) -> u64 {
        self.started.0
    }
    pub(super) fn in_group(pid: i32, group: i32) -> Option<Self> {
        if pid <= 1 || group <= 1 {
            return None;
        }
        let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // proc_pidinfo initializes the entire structure when it returns its full size.
        if unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        } != size
        {
            return None;
        }
        let info = unsafe { info.assume_init() };
        (info.pbi_uid == unsafe { libc::getuid() }
            && info.pbi_pgid == group as u32
            && info.e_tpgid == group as u32
            && info.pbi_status != libc::SZOMB as u32)
            .then_some(Self {
                pid,
                started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
            })
    }

    pub(super) fn foreground(pid: i32, pty: &dyn MasterPty) -> Option<Self> {
        Self::in_group(pid, pty.process_group_leader()?)
    }
}

pub(super) fn executable_path(pid: i32) -> Option<PathBuf> {
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // proc_pidpath writes a NUL-terminated path into the supplied buffer.
    if unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) } <= 0 {
        return None;
    }
    let end = buffer.iter().position(|&byte| byte == 0)?;
    Path::new(OsStr::from_bytes(&buffer[..end]))
        .canonicalize()
        .ok()
}

fn decode(value: &str) -> Option<String> {
    let decoded = STANDARD.decode(value).ok()?;
    let text = String::from_utf8(decoded).ok()?;
    (!text.contains(char::is_control)).then_some(text)
}

fn verified_fields<'a>(
    report: &'a str,
    token: &str,
    now: i64,
) -> Option<BTreeMap<&'a str, &'a str>> {
    if report.len() > 2048 || token.is_empty() {
        return None;
    }
    let (body, mac) = report.rsplit_once(":mac=")?;
    let digest = Sha256::new_with_prefix(body)
        .chain_update(":")
        .chain_update(token)
        .finalize();
    if mac.len() != 64 || format!("{digest:x}") != mac {
        return None;
    }
    let mut fields = BTreeMap::new();
    for pair in body.split(':') {
        let (key, value) = pair.split_once('=')?;
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b))
            || key == "mac"
            || fields.insert(key, value).is_some()
        {
            return None;
        }
    }
    let time: i64 = fields.get("time")?.parse().ok()?;
    (time > 0 && now.abs_diff(time) <= 60).then_some(fields)
}

impl Reports {
    #[cfg(test)]
    pub(super) fn fixture_report(&mut self, pid: i32, args: Option<(&Path, &str)>) -> String {
        self.token = "isolated-pty".into();
        let time = chrono::Utc::now().timestamp();
        let action = match args {
            None => "clear=1".to_owned(),
            Some((exe, id)) => format!(
                "argv={},{},{}",
                STANDARD.encode(exe.as_os_str().as_bytes()),
                STANDARD.encode("resume"),
                STANDARD.encode(id)
            ),
        };
        let body = format!("pid={pid}:time={time}:{action}");
        let digest = Sha256::new_with_prefix(&body)
            .chain_update(":")
            .chain_update(&self.token)
            .finalize();
        format!("{body}:mac={digest:x}")
    }

    pub(super) fn install(command: &mut CommandBuilder) -> Self {
        let mut random = [0u8; 32];
        let mut reports = Self::default();
        // A different token is generated for every PTY. It lives only in native memory and the child environment.
        command.env_remove("OSC7577_TOKEN");
        command.env_remove("PROGRAM_RESUME_TOKEN");
        if getrandom::fill(&mut random).is_ok() {
            reports.token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
            command.env("OSC7577_TOKEN", &reports.token);
        }
        reports
    }

    pub(super) fn record(
        &mut self,
        report: &str,
        workspace: &Path,
        pty: &dyn MasterPty,
    ) -> Option<u64> {
        let fields = verified_fields(report, &self.token, chrono::Utc::now().timestamp())?;
        let pid = fields.get("pid")?.parse().ok()?;
        let time = fields.get("time")?.parse().ok()?;
        let owner = Owner::foreground(pid, pty)?;
        let executable = executable_path(pid)?;
        if executable.file_name() != Some(OsStr::new("codex")) {
            return None;
        }
        if fields.get("clear") == Some(&"1") {
            self.clear(owner, time, workspace);
            return None;
        }
        let next = parse_resume(&fields, executable, workspace, pid).and_then(|mut resume| {
            resume.home = Some(watch::codex_profile(pid)?);
            Some(resume)
        });
        self.advance(owner, time, next, workspace)
    }

    fn clear(&mut self, owner: Owner, time: i64, workspace: &Path) {
        let same = self.owner.as_ref() == Some(&owner);
        if same && time < self.last_time {
            return;
        }
        let previous = if !same {
            None
        } else if self.confirmed {
            self.resume.as_ref().and_then(|r| {
                Some(PreviousDisplay {
                    revision: self.generation,
                    id: r.id.clone()?,
                    cwd: r.cwd.clone(),
                    home: r.home.clone(),
                    since: std::time::Instant::now(),
                })
            })
        } else {
            self.previous.take()
        };
        self.advance(owner, time, None, workspace);
        self.cleared = true;
        self.previous = previous;
    }

    pub(super) fn previous_display(
        &self,
        pid: i32,
        pty: &dyn MasterPty,
        workspace: &Path,
    ) -> Option<(u64, bool)> {
        let old = self.previous.as_ref()?;
        let owner = self.owner.as_ref()?;
        let home = old.home.as_ref()?;
        if owner.pid != pid
            || Owner::foreground(pid, pty).as_ref() != Some(owner)
            || !old.cwd.starts_with(workspace)
            || watch::working_directory(pid)?.canonicalize().ok()? != old.cwd
            || &crate::codex_title::codex_home().ok()? != home
            || &watch::codex_profile(pid)? != home
        {
            return None;
        }
        Some((
            old.revision,
            old.since.elapsed() < std::time::Duration::from_secs(2),
        ))
    }

    fn advance(
        &mut self,
        owner: Owner,
        time: i64,
        next: Option<Resume>,
        workspace: &Path,
    ) -> Option<u64> {
        if self.owner.as_ref() == Some(&owner) && time < self.last_time {
            return None;
        }
        let repeated = self.owner.as_ref() == Some(&owner)
            && self
                .resume
                .as_ref()
                .zip(next.as_ref())
                .is_some_and(|(old, new)| {
                    old.id == new.id
                        && old.cwd == new.cwd
                        && old.home == new.home
                        && old.executable == new.executable
                        && old.installation == new.installation
                });
        self.last_time = time;
        self.restored = None;
        self.cleared = false;
        self.manual = false;
        self.recovered = false;
        if repeated {
            return (!self.confirmed).then_some(self.generation);
        }
        if self.owner.as_ref() != Some(&owner)
            || !self
                .previous
                .as_ref()
                .zip(next.as_ref())
                .is_some_and(|(old, r)| {
                    r.id.as_ref() == Some(&old.id) && r.cwd == old.cwd && r.home == old.home
                })
        {
            self.previous = None;
        }
        self.generation += 1;
        self.confirmed = false;
        self.resume = next;
        if let Some(resume) = &mut self.resume {
            resume.launcher = Candidate::find(&[workspace.to_owned()])
                .filter(|candidate| candidate.executable == resume.executable)
                .map(|candidate| candidate.launcher);
        }
        self.owner = Some(owner);
        self.resume.as_ref().map(|_| self.generation)
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn manual(&self) -> bool {
        self.manual
    }

    pub(super) fn recovered(&self) -> bool {
        self.recovered
    }

    // Re-read the foreground invocation even when the picker was already open.
    pub(super) fn manual_candidate(
        &self,
        pid: i32,
        pty: &dyn MasterPty,
        root: &Path,
        cwd: &Path,
        id: &str,
    ) -> Option<(Owner, Resume)> {
        let owner = Owner::foreground(pid, pty)?;
        if !session_id(id) {
            return None;
        }
        let (mut resume, _) = self.linkable_invocation(pid, pty, root)?;
        if resume.id.as_deref().is_some_and(|arg| arg != id) {
            return None;
        }
        resume.home = Some(watch::codex_profile(pid)?);
        if resume.cwd() != cwd || !resume.same_profile() || !resume.installation_matches(root) {
            return None;
        }
        resume.id = Some(id.to_owned());
        (Owner::foreground(pid, pty)? == owner).then_some((owner, resume))
    }

    pub(super) fn assign(
        &mut self,
        owner: Owner,
        resume: Resume,
        revision: u64,
        recovered: bool,
    ) -> bool {
        let same = self.owner.as_ref() == Some(&owner);
        if self.generation != revision || (same && (!self.cleared || recovered)) {
            return false;
        }
        self.generation += 1;
        if !same {
            self.last_time = 0;
        }
        self.restored = None;
        self.cleared = false;
        self.previous = None;
        self.owner = Some(owner);
        self.resume = Some(resume);
        self.confirmed = true;
        self.manual = !recovered;
        self.recovered = recovered;
        true
    }

    pub(super) fn confirm(&mut self, generation: u64) -> bool {
        if self.generation != generation || self.confirmed || self.resume.is_none() {
            return false;
        }
        self.confirmed = true;
        true
    }

    pub(super) fn candidate(&self, pty: &dyn MasterPty, root: &Path) -> Option<&Resume> {
        let owner = self.owner.as_ref()?;
        let resume = self.resume.as_ref()?;
        (Owner::foreground(owner.pid, pty).as_ref() == Some(owner)
            && resume.same_profile()
            && resume.home.is_some()
            && executable_path(owner.pid).as_ref() == Some(&resume.executable)
            && resume.installation_matches(root)
            && watch::working_directory(owner.pid)?.canonicalize().ok()? == resume.cwd)
            .then_some(resume)
    }

    pub(super) fn owner(&self) -> Option<&Owner> {
        self.owner.as_ref()
    }

    pub(super) fn reported(&self, pty: &dyn MasterPty) -> Option<&Resume> {
        let owner = self.owner.as_ref()?;
        (self.confirmed && Owner::foreground(owner.pid, pty).as_ref() == Some(owner))
            .then_some(self.resume.as_ref())
            .flatten()
    }

    pub(super) fn current(&self, pty: &dyn MasterPty, workspace: &Path) -> Option<Resume> {
        if let Some(owner) = &self.owner
            && Owner::foreground(owner.pid, pty).as_ref() == Some(owner)
        {
            // An explicit clear or unsupported report also takes precedence.
            return self.reported(pty).cloned();
        }

        // Before the first message Codex emits no OSC 7577. Only reopen a
        // bare foreground invocation, never a shell command or a guessed ID.
        let group = pty.process_group_leader()?;
        let (pid, executable) = foreground_codex(group, pty)?;
        self.invocation(pid, executable, pty, workspace)
            .filter(|r| r.id.is_none())
    }

    // A cleared invocation is eligible for a fresh user choice only. It
    // never becomes a restore command or a target of automatic recovery.
    pub(super) fn linkable_invocation(
        &self,
        pid: i32,
        pty: &dyn MasterPty,
        workspace: &Path,
    ) -> Option<(Resume, bool)> {
        let owner = Owner::foreground(pid, pty)?;
        let same = self.owner.as_ref() == Some(&owner);
        if same && !self.cleared {
            return None;
        }
        let resume = self.invocation(pid, executable_path(pid)?, pty, workspace)?;
        (Owner::foreground(pid, pty)? == owner).then_some((resume, same))
    }

    fn invocation(
        &self,
        pid: i32,
        executable: PathBuf,
        pty: &dyn MasterPty,
        workspace: &Path,
    ) -> Option<Resume> {
        let owner = Owner::foreground(pid, pty)?;
        if executable.file_name() != Some(OsStr::new("codex")) || executable.starts_with(workspace)
        {
            return None;
        }
        let (id, no_daemon) = if bare_codex(&watch::process_argv(pid)?) {
            (None, false)
        } else {
            let (id, no_daemon) = watch::codex_resume_args(pid)?;
            if !session_id(&id) {
                return None;
            }
            (Some(id), no_daemon)
        };
        let cwd = project_path::project_directory(&watch::working_directory(pid)?).ok()?;
        let installation = Installation::read(&executable)?;
        if !cwd.starts_with(workspace) || Owner::foreground(pid, pty)? != owner {
            return None;
        }
        Some(Resume {
            id,
            home: None,
            cwd,
            executable,
            installation,
            launcher: None,
            no_daemon,
        })
    }
}

fn foreground_codex(group: i32, pty: &dyn MasterPty) -> Option<(i32, PathBuf)> {
    let executable = executable_path(group)?;
    if executable.file_name() == Some(OsStr::new("codex")) {
        return Some((group, executable));
    }
    // A Burim launcher keeps its lease while its Codex child uses the same PTY.
    if env::current_exe().ok()?.canonicalize().ok()? != executable {
        return None;
    }
    let tty = pty.tty_name()?;
    let tty = tty.file_name()?.to_str()?;
    watch::snapshot()
        .ok()?
        .into_iter()
        .find_map(|(process, location)| {
            (process.agent == watch::Agent::Codex && location.terminal == tty)
                .then(|| Owner::foreground(process.pid, pty))
                .flatten()?;
            Some((process.pid, executable_path(process.pid)?))
        })
}

fn bare_codex(args: &[Vec<u8>]) -> bool {
    matches!(args, [name] if Path::new(OsStr::from_bytes(name)).file_name() == Some(OsStr::new("codex")))
}

fn parse_resume(
    fields: &BTreeMap<&str, &str>,
    executable: PathBuf,
    workspace: &Path,
    pid: i32,
) -> Option<Resume> {
    if fields.contains_key("clear") || fields.get("need").is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let mut args = fields.get("argv")?.split(',').map(decode);
    if Path::new(&args.next()??) != executable || args.next()?? != "resume" {
        return None;
    }
    let id = args.next()??;
    let no_daemon = match args.next() {
        None => false,
        Some(Some(flag)) if flag == "--no-daemon" && args.next().is_none() => true,
        _ => return None,
    };
    let requested = match fields.get("cwd") {
        Some(path) => PathBuf::from(decode(path)?),
        None => watch::working_directory(pid)?,
    };
    if !requested.is_absolute() || !session_id(&id) || executable.starts_with(workspace) {
        return None;
    }
    let cwd = project_path::project_directory(&requested).ok()?;
    if !cwd.starts_with(workspace) {
        return None;
    }
    let installation = Installation::read(&executable)?;
    Some(Resume {
        id: Some(id),
        // Reports::record attaches the foreground process profile.
        home: None,
        cwd,
        executable,
        installation,
        launcher: None,
        no_daemon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn reports_are_ordered_across_all_read_boundaries() {
        let bytes = b"ordinary\x1b]7577;clear=1\x07\x1b]7577;next\x1b\\\x1b]12;ignore\x07";
        for split in 0..=bytes.len() {
            let mut stream = ReportStream::default();
            let mut seen = Vec::new();
            for part in [&bytes[..split], &bytes[split..]] {
                stream.feed(part, |packet| seen.push(packet.to_owned()));
            }
            assert_eq!(seen, ["clear=1", "next"]);
        }
        let mut stream = ReportStream::default();
        stream.feed(
            format!("\x1b]7577;{}\x07", "a".repeat(2049)).as_bytes(),
            |_| panic!(),
        );
        assert!(stream.body.is_empty());
    }

    #[test]
    fn late_results_cannot_cross_a_clear_switch_or_reused_pid() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let make = |id: &str| {
            Some(Resume {
                id: Some(id.to_owned()),
                cwd: tmp.path().to_owned(),
                home: None,
                executable: exe.clone(),
                installation: Installation::read(&exe).unwrap(),
                launcher: None,
                no_daemon: false,
            })
        };
        let mut reports = Reports::default();
        let owner = Owner {
            pid: 42,
            started: (10, 0),
        };
        let mut assigned = Reports::default();
        assert!(!assigned.assign(owner.clone(), make("x").unwrap(), 1, false));
        assert!(assigned.assign(owner.clone(), make("x").unwrap(), 0, false));
        assert!(assigned.manual());
        assert!(!assigned.assign(owner.clone(), make("y").unwrap(), 1, false));
        assert!(
            assigned
                .advance(owner.clone(), 11, make("x"), tmp.path())
                .is_none()
        );
        assert!(!assigned.manual());
        assert!(assigned.confirmed);
        assigned.advance(owner.clone(), 12, None, tmp.path());
        assert!(!assigned.confirmed);
        assert!(!assigned.assign(
            owner.clone(),
            make("x").unwrap(),
            assigned.generation(),
            false
        ));
        let x = reports
            .advance(owner.clone(), 11, make("x"), tmp.path())
            .unwrap();
        assert!(
            reports
                .advance(owner.clone(), 12, None, tmp.path())
                .is_none()
        );
        assert!(!reports.confirm(x));
        let y = reports
            .advance(owner.clone(), 12, make("y"), tmp.path())
            .unwrap();
        assert!(
            reports
                .advance(owner.clone(), 11, make("x"), tmp.path())
                .is_none()
        );
        assert!(!reports.confirm(x));
        assert!(reports.confirm(y));
        assert!(!reports.confirm(y));
        assert!(
            reports
                .advance(owner.clone(), 13, make("y"), tmp.path())
                .is_none()
        );
        let reused = Owner {
            pid: 42,
            started: (14, 0),
        };
        // A clear revokes execution immediately. Only the old display revision
        // survives, and only for this owner and this exact conversation.
        reports.clear(owner.clone(), 13, tmp.path());
        assert_eq!(reports.previous.as_ref().unwrap().revision, y);
        assert!(!reports.confirmed && reports.resume.is_none());
        assert!(!reports.confirm(y));
        reports.clear(owner.clone(), 13, tmp.path());
        let again = reports
            .advance(owner.clone(), 13, make("y"), tmp.path())
            .unwrap();
        assert_eq!(reports.previous.as_ref().unwrap().revision, y);
        assert!(reports.confirm(again));
        reports.clear(owner.clone(), 13, tmp.path());
        let other = reports
            .advance(owner.clone(), 13, make("x"), tmp.path())
            .unwrap();
        assert!(reports.previous.is_none());
        assert!(reports.confirm(other));
        reports.clear(owner, 13, tmp.path());
        let current = reports.advance(reused, 14, make("y"), tmp.path()).unwrap();
        assert!(reports.previous.is_none());
        assert!(!reports.confirm(y));
        assert!(reports.confirm(current));
    }

    #[test]
    fn verified_update_keeps_resume_target_and_rejects_unrelated_replacements() {
        use crate::agent_launch::Agent;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let project = root.join("work");
        fs::create_dir(&project).unwrap();
        for name in ["codex", "claude"] {
            let launcher = root.join(name);
            let bin = |v: &str| root.join("versions").join(v).join(name);
            for v in ["1", "2"] {
                let path = bin(v);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, v).unwrap();
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
            let link = |v| std::os::unix::fs::symlink(bin(v), &launcher).unwrap();
            link("1");
            let old = Candidate::at(&launcher, &[]).unwrap();
            fs::remove_file(&launcher).unwrap();
            link("2");
            let new = Candidate::at(&launcher, &[]).unwrap();
            assert!(!old.accepts(&new, |_| false));
            assert!(old.accepts(&new, |_| true));
            assert!(!new.signed_by(if name == "codex" {
                Agent::Codex
            } else {
                Agent::Claude
            }));
            assert!(Candidate::at(&launcher, &[root.clone()]).is_none());
            let mut other = new.clone();
            other.launcher = root.join("unrelated").join(name);
            assert!(!old.accepts(&other, |_| true));
            assert!(!old.is_current());
            assert!(new.is_current());
            if name == "codex" {
                let id = "12d88171-5094-4f38-bf17-a20e1d5bf06f";
                let mut resume = old.conversation(project.clone(), id.into());
                resume.no_daemon = true;
                assert!(resume.needs_confirmation(&project));
                resume.adopt(new);
                let command = resume.command(&project).unwrap();
                assert_eq!(command.get_argv()[0], bin("2"));
                assert_eq!(command.get_argv()[2], id);
                assert_eq!(command.get_argv()[3], "--no-daemon");
            }
            fs::remove_file(launcher).unwrap();
        }
    }

    #[test]
    fn launcher_switch_requires_confirmation_even_if_the_old_binary_still_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        let bin = root.join("bin");
        let old = root.join("old/codex");
        let new = root.join("new/codex");
        for directory in [
            &workspace,
            &bin,
            old.parent().unwrap(),
            new.parent().unwrap(),
        ] {
            fs::create_dir(directory).unwrap();
        }
        for binary in [&old, &new] {
            fs::write(binary, "fixture").unwrap();
            fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let launcher = bin.join("codex");
        std::os::unix::fs::symlink(&old, &launcher).unwrap();
        let resume = Resume {
            home: None,
            id: Some("12d88171-5094-4f38-bf17-a20e1d5bf06f".into()),
            cwd: workspace.clone(),
            installation: Installation::read(&old).unwrap(),
            executable: old,
            launcher: Some(launcher.clone()),
            no_daemon: false,
        };
        assert!(resume.command(&workspace).is_ok());
        fs::remove_file(&launcher).unwrap();
        std::os::unix::fs::symlink(&new, &launcher).unwrap();
        assert!(resume.command(&workspace).is_err());
        assert!(resume.needs_confirmation(&workspace));

        // Both the lookup directory and its resolved target must stay outside projects.
        std::os::unix::fs::symlink(&new, workspace.join("codex")).unwrap();
        let first =
            Candidate::find_in([workspace.clone(), bin.clone()], &[workspace.clone()]).unwrap();
        assert_eq!(first.executable, new);
        fs::write(&new, "updated fixture").unwrap();
        let second = Candidate::find_in([bin], &[workspace.clone()]).unwrap();
        assert!(first != second);
        assert!(
            Candidate::find_in([workspace.clone(), PathBuf::from(".")], &[workspace]).is_none()
        );
    }

    #[test]
    fn only_plain_codex_can_reopen_without_a_report() {
        assert!(bare_codex(&[b"codex".to_vec()]));
        assert!(bare_codex(&[b"/opt/homebrew/bin/codex".to_vec()]));
        assert!(!bare_codex(&[b"zsh".to_vec()]));
        for arg in ["exec", "resume", "prompt", "--no-daemon"] {
            assert!(!bare_codex(&[b"codex".to_vec(), arg.as_bytes().to_vec()]));
        }
    }

    #[test]
    fn fresh_prompt_round_trips_without_a_resume_command() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        fs::create_dir(&workspace).unwrap();
        let executable = root.join("codex");
        fs::write(&executable, "fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let fresh = Resume {
            id: None,
            home: None,
            cwd: workspace.clone(),
            installation: Installation::read(&executable).unwrap(),
            executable: executable.clone(),
            launcher: None,
            no_daemon: false,
        };
        let mut saved = serde_json::to_value(fresh).unwrap();
        let restored: Resume = serde_json::from_value(saved.clone()).unwrap();
        let command = restored.command(&workspace).unwrap();
        assert_eq!(command.get_argv(), &[executable.as_os_str()]);
        assert_eq!(command.get_cwd(), Some(&workspace.into_os_string()));
        saved.as_object_mut().unwrap().remove("id");
        assert!(serde_json::from_value::<Resume>(saved).is_err());
    }

    #[test]
    fn accepts_only_fresh_reports_authenticated_for_this_terminal() {
        let token = "terminal-token";
        let body = "pid=42:time=200:clear=1";
        let signed = |body: &str| {
            let mac = Sha256::digest(format!("{body}:{token}"));
            format!("{body}:mac={mac:x}")
        };
        let report = signed(body);
        assert!(verified_fields(&report, token, 260).is_some());
        assert!(verified_fields(&report, token, 261).is_none());
        assert!(verified_fields(&report, "other-terminal", 200).is_none());
        assert!(verified_fields(&signed("pid=42:pid=43:time=200:clear=1"), token, 200).is_none());
        assert!(verified_fields(&report.replace("pid=42", "pid=43"), token, 200).is_none());
    }

    #[test]
    fn restores_only_the_reported_local_codex_and_validated_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        let nested = workspace.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let executable = root.join("codex");
        fs::write(&executable, "original").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let args = |id| {
            [executable.to_str().unwrap(), "resume", id, "--no-daemon"]
                .map(|value| STANDARD.encode(value))
                .join(",")
        };
        let argv = args("12d88171-5094-4f38-bf17-a20e1d5bf06f");
        let cwd = STANDARD.encode(nested.to_str().unwrap());
        let mut fields = BTreeMap::from([("argv", argv.as_str()), ("cwd", cwd.as_str())]);
        let resume = parse_resume(&fields, executable.clone(), &workspace, 42).unwrap();
        let mut foreign = resume.clone();
        foreign.home = Some(tmp.path().join("foreign"));
        assert!(foreign.command(&workspace).is_err());
        let command = resume.command(&workspace).unwrap();
        assert_eq!(
            command.get_argv()[1..],
            [
                "resume",
                "12d88171-5094-4f38-bf17-a20e1d5bf06f",
                "--no-daemon"
            ]
        );
        fields.insert("clear", "1");
        assert!(parse_resume(&fields, executable.clone(), &workspace, 42).is_none());
        fields.remove("clear");
        let injection = args("12d88171-5094-4f38-bf17-a20e1d5bf06f; id");
        fields.insert("argv", &injection);
        assert!(parse_resume(&fields, executable.clone(), &workspace, 42).is_none());
        assert!(resume.command(&nested.join("other")).is_err());
        fs::write(&executable, "replaced executable").unwrap();
        assert!(resume.command(&workspace).is_err());
    }
}
