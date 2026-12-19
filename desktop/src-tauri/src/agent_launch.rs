use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use portable_pty::{CommandBuilder, MasterPty};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};

use crate::{
    Text,
    codex_resume::{Candidate, Owner, Resume, session_id},
    codex_title,
    i18n::Message,
    skills::Repository,
};

const HELPER: &str = "BURIM_AGENT_HELPER";
const ROOT: &str = "BURIM_AGENT_PROJECT";
const RUNTIME: &str = "BURIM_AGENT_RUNTIME";
const TERMINAL: &str = "BURIM_AGENT_TERMINAL";
const CLAUDE_OWNER: &str = "BURIM_CLAUDE_OWNER";
const ZDOTDIR: &str = "BURIM_USER_ZDOTDIR";

pub(super) struct Runtime {
    directory: TempDir,
    executable: PathBuf,
}

impl Runtime {
    pub(super) fn new() -> io::Result<Self> {
        let directory = tempfile::Builder::new().prefix("burim-agent-").tempdir()?;
        for name in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
            let script =
                format!("_burim_startup={name}\nsource -- \"$BURIM_AGENT_RUNTIME/zsh-startup\"\n");
            fs::write(directory.path().join(name), script)?;
        }
        fs::write(
            directory.path().join("zsh-startup"),
            include_str!("agent_startup.zsh"),
        )?;
        Ok(Self {
            directory,
            executable: env::current_exe()?.canonicalize()?,
        })
    }

    fn environment(&self, command: &mut CommandBuilder, project: &Path, terminal: u32) {
        command.env(HELPER, &self.executable);
        command.env(ROOT, project);
        command.env(RUNTIME, self.directory.path());
        command.env(TERMINAL, terminal.to_string());
    }

    pub(super) fn configure_shell(
        &self,
        command: &mut CommandBuilder,
        project: &Path,
        terminal: u32,
    ) {
        if Path::new(&command.get_argv()[0]).file_name() != Some(OsStr::new("zsh")) {
            return;
        }
        self.environment(command, project, terminal);
        if let Some(original) = env::var_os("ZDOTDIR") {
            command.env(ZDOTDIR, original);
        } else {
            command.env_remove(ZDOTDIR);
        }
        command.env("ZDOTDIR", self.directory.path());
    }

    pub(super) fn track(
        &self,
        original: CommandBuilder,
        project: &Path,
        terminal: u32,
        agent: Agent,
    ) -> CommandBuilder {
        let argv = original.get_argv();
        let mut command = CommandBuilder::new(&self.executable);
        command.args(["--burim-agent-track", agent.name()]);
        command.args(argv);
        if let Some(cwd) = original.get_cwd() {
            command.cwd(cwd);
        }
        self.environment(&mut command, project, terminal);
        command
    }

    pub(super) fn live_claude(&self, terminal: u32, pty: &dyn MasterPty) -> Option<ClaudeLive> {
        let group = pty.process_group_leader()?;
        let file = File::open(live_path(self.directory.path(), terminal, group)).ok()?;
        let live: ClaudeLive = serde_json::from_reader(file.take(16 * 1024)).ok()?;
        (Owner::foreground(group, pty).as_ref() == Some(&live.owner)).then_some(live)
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Agent {
    Codex,
    Claude,
}

impl Agent {
    fn parse(name: &OsStr) -> Option<Self> {
        match name.to_str()? {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub(super) fn label(self) -> &'static str {
        self.watched().label()
    }

    pub(super) fn watched(self) -> crate::watch::Agent {
        match self {
            Self::Codex => crate::watch::Agent::Codex,
            Self::Claude => crate::watch::Agent::Claude,
        }
    }

    pub(super) fn command(self, root: &Path, projects: &[PathBuf]) -> Result<CommandBuilder, Text> {
        let executable = match self {
            Self::Codex => Candidate::find(projects).map(|found| found.executable().to_owned()),
            Self::Claude => claude_executable(projects),
        }
        .ok_or_else(|| Message::new("agent_menu.executable_missing").with("agent", self.label()))?;
        let mut command = CommandBuilder::new(executable);
        command.cwd(root);
        Ok(command)
    }
}

fn claude_executable(projects: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = env::var_os("PATH").unwrap_or_default();
    let home_bin = Repository::skills_home()
        .ok()
        .map(|home| home.join(".local/bin"));
    env::split_paths(&path)
        .chain(home_bin)
        .chain([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ])
        .find_map(|directory| {
            if !directory.is_absolute() {
                return None;
            }
            let launcher = directory.canonicalize().ok()?.join("claude");
            let bin = launcher.canonicalize().ok()?;
            if projects
                .iter()
                .any(|root| launcher.starts_with(root) || bin.starts_with(root))
            {
                return None;
            }
            let file = fs::metadata(&bin).ok()?;
            (file.is_file() && file.permissions().mode() & 0o111 != 0).then_some(launcher)
        })
}

pub(super) enum Conversation {
    Codex(Resume),
    Claude(ClaudeSession),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecentConversation {
    pub(super) agent: Agent,
    pub(super) id: String,
    confirmed_at: Option<i64>,
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    legacy_name: Option<String>,
    pinned: bool,
    pub(super) open: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConversationLabel {
    agent: Agent,
    id: String,
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    legacy_name: Option<String>,
}

fn conversation_names(
    agent: Agent,
    id: &str,
    local_name: Option<String>,
    titles: &codex_title::Titles,
) -> (Option<String>, Option<String>) {
    match agent {
        Agent::Codex => {
            let title = titles.get(id).cloned();
            let legacy_name = local_name.filter(|name| Some(name) != title.as_ref());
            (title, legacy_name)
        }
        Agent::Claude => (local_name, None),
    }
}

impl Conversation {
    pub(super) fn latest(root: &Path, agent: Agent) -> Result<Self, Text> {
        let saved = match agent {
            Agent::Codex => read_record(root, agent, false).map(Self::Codex),
            Agent::Claude => read_record(root, agent, false).map(Self::Claude),
        };
        saved
            .filter(|saved| saved.valid_id(root).is_some())
            .ok_or_else(|| Message::new("agent_menu.no_conversation").with("agent", agent.label()))?
            .verify()
    }

    pub(super) fn selected(root: &Path, agent: Agent, id: &str) -> Result<Self, Text> {
        Self::records(root, agent)?
            .into_iter()
            .find(|entry| entry.record.valid_id(root) == Some(id))
            .ok_or_else(|| Message::new("agent_menu.conversation_missing"))?
            .record
            .verify()
    }

    pub(super) fn recent(
        root: &Path,
        titles: &codex_title::Titles,
    ) -> Result<Vec<RecentConversation>, Text> {
        let mut recent = Vec::new();
        for agent in [Agent::Codex, Agent::Claude] {
            for entry in Self::records(root, agent)? {
                if let Some(id) = entry.record.valid_id(root) {
                    let (name, legacy_name) =
                        conversation_names(agent, id, entry.details.name, titles);
                    recent.push(RecentConversation {
                        agent,
                        id: id.to_owned(),
                        confirmed_at: entry.confirmed_at,
                        name,
                        legacy_name,
                        pinned: entry.details.pinned,
                        open: false,
                    });
                }
            }
        }
        recent.sort_by_key(|entry| std::cmp::Reverse(entry.confirmed_at));
        Ok(recent)
    }

    pub(super) fn label(
        root: &Path,
        agent: Agent,
        id: &str,
        titles: &codex_title::Titles,
    ) -> Option<ConversationLabel> {
        Self::records(root, agent)
            .ok()?
            .into_iter()
            .find(|entry| entry.record.valid_id(root) == Some(id))
            .map(|entry| {
                let (name, legacy_name) = conversation_names(agent, id, entry.details.name, titles);
                ConversationLabel {
                    agent,
                    id: id.to_owned(),
                    name,
                    legacy_name,
                }
            })
    }

    pub(super) fn set_name(
        root: &Path,
        agent: Agent,
        id: &str,
        name: Option<&str>,
        projects: &[PathBuf],
    ) -> Result<Option<String>, Text> {
        let name = name.map(str::trim);
        if name == Some("") {
            return Err(Message::new("agent_menu.history_name_required").into());
        }
        if agent == Agent::Codex {
            let name = name.ok_or_else(|| Message::new("agent_menu.codex_name_required"))?;
            Self::selected(root, agent, id)?;
            let codex = Candidate::find(projects).ok_or_else(|| {
                Message::new("agent_menu.executable_missing").with("agent", agent.label())
            })?;
            return codex_title::rename(codex.executable(), root, id, name)
                .map(Some)
                .map_err(|_| Message::new("agent_menu.codex_name_save_failed").into());
        }
        Self::change_details(
            root,
            agent,
            id,
            "agent_menu.history_name_save_failed",
            |details| {
                details.name = name.map(str::to_owned);
            },
        )?;
        Ok(name.map(str::to_owned))
    }

    pub(super) fn set_pinned(
        root: &Path,
        agent: Agent,
        id: &str,
        pinned: bool,
    ) -> Result<(), Text> {
        Self::change_details(
            root,
            agent,
            id,
            "agent_menu.history_pin_save_failed",
            |details| {
                details.pinned = pinned;
            },
        )
    }

    fn change_details(
        root: &Path,
        agent: Agent,
        id: &str,
        failed: &'static str,
        update: impl FnOnce(&mut ConversationDetails),
    ) -> Result<(), Text> {
        if !session_id(id) {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        let path = record_path(root, agent).ok_or_else(|| Message::new(failed))?;
        let result = match agent {
            Agent::Codex => update_details(
                &path,
                |entry: &Resume| entry.cwd() == root && entry.id.as_deref() == Some(id),
                update,
            ),
            Agent::Claude => update_details(
                &path,
                |entry: &ClaudeSession| entry.cwd == root && entry.session_id == id,
                update,
            ),
        };
        result.map_err(|error| {
            let key = if error.kind() == io::ErrorKind::NotFound {
                "agent_menu.conversation_missing"
            } else {
                failed
            };
            Message::new(key).into()
        })
    }

    fn records(root: &Path, agent: Agent) -> Result<Vec<Confirmation<Self>>, Text> {
        let path = record_path(root, agent)
            .ok_or_else(|| Message::new("agent_menu.history_unavailable"))?;
        let records = match agent {
            Agent::Codex => History::read(&path).map(|history| history.into_entries(Self::Codex)),
            Agent::Claude => History::read(&path).map(|history| history.into_entries(Self::Claude)),
        };
        records.or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Ok(Vec::new())
            } else {
                Err(Message::new("agent_menu.history_unavailable").into())
            }
        })
    }

    fn valid_id(&self, root: &Path) -> Option<&str> {
        let (cwd, id) = match self {
            Self::Codex(resume) => (resume.cwd(), resume.id.as_deref()?),
            Self::Claude(session) => (session.cwd.as_path(), session.session_id.as_str()),
        };
        (cwd == root && session_id(id)).then_some(id)
    }

    fn verify(self) -> Result<Self, Text> {
        if let Self::Claude(session) = &self
            && claude_transcript(session).is_none()
        {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        Ok(self)
    }

    pub(super) fn id(&self) -> &str {
        match self {
            Self::Codex(resume) => resume.id.as_deref().expect("validated conversation ID"),
            Self::Claude(session) => &session.session_id,
        }
    }
}

fn key(path: &Path, agent: Agent) -> String {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    format!("{}-{digest:x}", agent.name())
}

fn record_path(path: &Path, agent: Agent) -> Option<PathBuf> {
    Some(
        Repository::skills_home()
            .ok()?
            .join("Library/Application Support/Burim/agent-conversations")
            .join(key(path, agent))
            .with_extension("json"),
    )
}

fn write_record(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut temporary, value)?;
    temporary.write_all(b"\n")?;
    temporary.persist(path)?;
    Ok(())
}

fn read_record<T: DeserializeOwned>(path: &Path, agent: Agent, nested: bool) -> Option<T> {
    let path = record_path(path, agent)?;
    if nested && let Ok(record) = History::<T>::read(&nested_record_path(&path)) {
        return Some(record.latest);
    }
    let history = History::<T>::read(&path).ok()?;
    Some(history.latest)
}

fn nested_record_path(path: &Path) -> PathBuf {
    // A subfolder can also be registered as a workspace in its own right.
    path.with_extension("shell.json")
}

fn update_details<T: Serialize + DeserializeOwned>(
    path: &Path,
    matches: impl Fn(&T) -> bool,
    update: impl FnOnce(&mut ConversationDetails),
) -> io::Result<()> {
    let _guard = lock_history(path)?;
    let mut history = History::<T>::read(path)?;
    let saved = if matches(&history.latest) {
        &mut history.details
    } else {
        &mut history
            .previous
            .iter_mut()
            .find(|entry| matches(&entry.record))
            .ok_or(io::ErrorKind::NotFound)?
            .details
    };
    update(saved);
    write_record(path, &history)
}

#[derive(Default, Deserialize, Serialize)]
struct ConversationDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
}

#[derive(Deserialize, Serialize)]
struct Confirmation<T> {
    record: T,
    confirmed_at: Option<i64>,
    #[serde(flatten)]
    details: ConversationDetails,
}

#[derive(Deserialize, Serialize)]
struct History<T> {
    // Keep the existing last record at the top level. Legacy files contain just these fields.
    #[serde(flatten)]
    latest: T,
    #[serde(default)]
    confirmed_at: Option<i64>,
    #[serde(flatten)]
    details: ConversationDetails,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    previous: Vec<Confirmation<T>>,
}

impl<T: DeserializeOwned> History<T> {
    fn read(path: &Path) -> io::Result<Self> {
        Ok(serde_json::from_reader(std::io::BufReader::new(
            File::open(path)?,
        ))?)
    }

    fn into_entries<U>(self, wrap: impl Fn(T) -> U) -> Vec<Confirmation<U>> {
        std::iter::once(Confirmation {
            record: self.latest,
            confirmed_at: self.confirmed_at,
            details: self.details,
        })
        .chain(self.previous)
        .map(|entry| Confirmation {
            record: wrap(entry.record),
            confirmed_at: entry.confirmed_at,
            details: entry.details,
        })
        .collect()
    }
}

fn lock_history(path: &Path) -> io::Result<File> {
    // Claude hooks and the desktop process can update the same history concurrently.
    let guard = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock(&guard, libc::LOCK_EX)?;
    Ok(guard)
}

fn remember<T: Serialize + DeserializeOwned>(
    path: &Path,
    latest: T,
    id: impl Fn(&T) -> Option<&str>,
) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let _guard = lock_history(path)?;
    let (previous, details) = match History::read(path) {
        Ok(history) => {
            let mut entries = history.into_entries(std::convert::identity);
            let details = entries
                .iter_mut()
                .find(|entry| id(&entry.record) == id(&latest))
                .map(|entry| std::mem::take(&mut entry.details))
                .unwrap_or_default();
            entries.retain(|entry| id(&entry.record) != id(&latest));
            (entries, details)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            (Vec::new(), ConversationDetails::default())
        }
        Err(error) => return Err(error),
    };
    write_record(
        path,
        &History {
            latest,
            confirmed_at: Some(chrono::Utc::now().timestamp_millis()),
            details,
            previous,
        },
    )
}

pub(super) fn remember_codex(root: &Path, resume: Resume) {
    if let Some(path) = record_path(resume.cwd(), Agent::Codex) {
        if resume.cwd() == root {
            let _ = remember(&path, resume, |entry| entry.id.as_deref());
        } else {
            let _ = write_record(&nested_record_path(&path), &resume);
        }
    }
}

struct Lease {
    file: File,
    solo: bool,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = lock(&self.file, libc::LOCK_UN);
    }
}

fn lock(file: &File, flags: libc::c_int) -> io::Result<()> {
    // flock acts on this open descriptor. The descriptor stays open for the lease lifetime.
    if unsafe { libc::flock(file.as_raw_fd(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

impl Lease {
    fn acquire(runtime: &Path, project: &Path, agent: Agent) -> io::Result<Self> {
        let identity = runtime.join(key(project, agent));
        let open = |path: PathBuf| {
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
        };
        let decision = open(identity.with_extension("decision"))?;
        lock(&decision, libc::LOCK_EX)?;
        let file = open(identity.with_extension("active"))?;
        let solo = match lock(&file, libc::LOCK_EX | libc::LOCK_NB) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
            Err(error) => return Err(error),
        };
        // All launched copies count as active. The decision lock serializes the check.
        lock(&file, libc::LOCK_SH)?;
        Ok(Self { file, solo })
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct ClaudeSession {
    pub(super) session_id: String,
    transcript_path: PathBuf,
    cwd: PathBuf,
}

#[derive(Deserialize)]
struct ClaudeHook {
    hook_event_name: String,
    #[serde(flatten)]
    session: ClaudeSession,
}

#[derive(Deserialize, Serialize)]
pub(super) struct ClaudeLive {
    owner: Owner,
    pub(super) session_id: String,
    pub(super) cwd: PathBuf,
}

fn live_path(runtime: &Path, terminal: u32, group: i32) -> PathBuf {
    runtime.join(format!("claude-{terminal}-{group}.json"))
}

fn claude_transcript(session: &ClaudeSession) -> Option<PathBuf> {
    if !crate::codex_resume::session_id(&session.session_id) {
        return None;
    }
    let home = Repository::skills_home().ok()?;
    let config = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or(home.join(".claude"));
    let projects = config.join("projects").canonicalize().ok()?;
    let transcript = session.transcript_path.canonicalize().ok()?;
    let filename = format!("{}.jsonl", session.session_id);
    (transcript.starts_with(projects)
        && transcript.file_name() == Some(OsStr::new(&filename))
        && fs::metadata(&transcript).is_ok_and(|file| file.is_file() && file.len() > 0))
    .then_some(transcript)
}

fn claude_hook() {
    let event = serde_json::from_reader::<_, ClaudeHook>(io::stdin().lock().take(256 * 1024));
    let (
        Ok(ClaudeHook {
            hook_event_name,
            mut session,
        }),
        Some(root),
    ) = (event, env::var_os(ROOT))
    else {
        return;
    };
    let Ok(cwd) = session.cwd.canonicalize() else {
        return;
    };
    let root = PathBuf::from(root);
    if !cwd.starts_with(&root) || !session_id(&session.session_id) {
        return;
    }
    if hook_event_name == "SessionStart" {
        let _ = record_live_claude(&session.session_id, cwd);
        return;
    }
    if hook_event_name == "SessionEnd" {
        let _ = clear_live_claude(&session.session_id);
    }
    if !matches!(hook_event_name.as_str(), "Stop" | "SessionEnd") {
        return;
    }
    let Some(transcript) = claude_transcript(&session) else {
        return;
    };
    session.cwd = cwd;
    session.transcript_path = transcript;
    if let Some(path) = record_path(&session.cwd, Agent::Claude) {
        if session.cwd == root {
            let _ = remember(&path, session, |entry| Some(entry.session_id.as_str()));
        } else {
            let _ = write_record(&nested_record_path(&path), &session);
        }
    }
}

fn live_hook_target() -> Option<(PathBuf, Owner)> {
    let runtime = PathBuf::from(env::var_os(RUNTIME)?);
    let terminal = env::var(TERMINAL).ok()?.parse().ok()?;
    let group = env::var(CLAUDE_OWNER).ok()?.parse().ok()?;
    let owner = Owner::in_group(group, group)?;
    Some((live_path(&runtime, terminal, group), owner))
}

fn record_live_claude(session_id: &str, cwd: PathBuf) -> Option<()> {
    let (path, owner) = live_hook_target()?;
    let mut file = NamedTempFile::new_in(path.parent()?).ok()?;
    let live = ClaudeLive {
        owner,
        session_id: session_id.to_owned(),
        cwd,
    };
    serde_json::to_writer(&mut file, &live).ok()?;
    file.persist(path).ok()?;
    Some(())
}

fn clear_live_claude(session_id: &str) -> Option<()> {
    let (path, owner) = live_hook_target()?;
    let live: ClaudeLive = serde_json::from_reader(File::open(&path).ok()?.take(16 * 1024)).ok()?;
    if live.session_id == session_id && live.owner == owner {
        let _ = fs::remove_file(path);
    }
    Some(())
}

fn claude_settings() -> String {
    let update = serde_json::json!([{
        "hooks":[{"type":"command","command":"\"$BURIM_AGENT_HELPER\" --burim-claude-session","timeout":3}]
    }]);
    serde_json::json!({"hooks":{"SessionStart":update,"Stop":update,"SessionEnd":update}})
        .to_string()
}

fn configure_resume(command: &mut Command, agent: Agent, cwd: &Path, root: &Path, solo: bool) {
    let program = Path::new(command.get_program());
    let Ok(executable) = program.canonicalize() else {
        return;
    };
    if !program.is_absolute() || program.starts_with(root) || executable.starts_with(root) {
        return;
    }
    match agent {
        Agent::Codex if solo => {
            let Some(resume) = read_record::<Resume>(cwd, agent, cwd != root) else {
                return;
            };
            let Ok(saved) = resume.command(root) else {
                return;
            };
            if resume.cwd() == cwd && Path::new(&saved.get_argv()[0]) == executable {
                command.args(&saved.get_argv()[1..]);
            }
        }
        Agent::Claude => {
            if solo
                && let Some(session) = read_record::<ClaudeSession>(cwd, agent, cwd != root)
                && session.cwd == cwd
                && claude_transcript(&session).is_some()
            {
                command.args(["--resume", &session.session_id]);
            }
        }
        Agent::Codex => {}
    }
}

fn run_agent(
    agent: Agent,
    executable: OsString,
    args: Vec<OsString>,
    resume: bool,
) -> io::Result<ExitStatus> {
    let mut command = Command::new(executable);
    let registration = env::current_dir().ok().and_then(|cwd| {
        let cwd = cwd.canonicalize().ok()?;
        let root = PathBuf::from(env::var_os(ROOT)?).canonicalize().ok()?;
        let runtime = PathBuf::from(env::var_os(RUNTIME)?);
        cwd.starts_with(&root).then_some((cwd, root, runtime))
    });
    let mut live = None;
    command.env_remove(CLAUDE_OWNER);
    let _lease = if let Some((cwd, root, runtime)) = registration {
        let lease = Lease::acquire(&runtime, &root, agent).ok();
        if resume
            && args.is_empty()
            && let Some(lease) = &lease
        {
            configure_resume(&mut command, agent, &cwd, &root, lease.solo);
        }
        if agent == Agent::Claude
            && (!resume || args.is_empty())
            && Path::new(command.get_program()).is_absolute()
            && Path::new(command.get_program())
                .canonicalize()
                .is_ok_and(|path| !path.starts_with(&root))
        {
            command.args(["--settings", &claude_settings()]);
            if let Ok(terminal) = env::var(TERMINAL).unwrap_or_default().parse()
                && let Ok(pid) = i32::try_from(std::process::id())
                && unsafe { libc::getpgrp() } == pid
            {
                command.env(CLAUDE_OWNER, pid.to_string());
                live = Some(live_path(&runtime, terminal, pid));
            }
        }
        lease
    } else {
        None
    };
    // The agent and wrapper share the foreground group. Ctrl+C should reach the
    // agent without causing the wrapper to release its lease during a turn.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
        command.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
    }
    let status = command.args(args).status();
    if let Some(live) = live {
        let _ = fs::remove_file(live);
    }
    status
}

pub(super) fn handle_args() -> Option<i32> {
    let mut args = env::args_os().skip(1);
    match args.next()?.to_str()? {
        argument @ ("--burim-agent-launch" | "--burim-agent-track") => {
            let agent = Agent::parse(&args.next()?)?;
            let executable = args.next()?;
            match run_agent(
                agent,
                executable,
                args.collect(),
                argument == "--burim-agent-launch",
            ) {
                Ok(status) => Some(
                    status
                        .code()
                        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)),
                ),
                Err(error) => {
                    eprintln!("{}: {error}", agent.name());
                    Some(127)
                }
            }
        }
        "--burim-claude-session" => {
            claude_hook();
            Some(0)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_titles_supersede_legacy_names_for_display() {
        let titles = codex_title::Titles::from([("thread".into(), "Codex title".into())]);
        let names = |agent, id| conversation_names(agent, id, Some("Burim name".into()), &titles);
        assert_eq!(
            names(Agent::Codex, "thread"),
            (Some("Codex title".into()), Some("Burim name".into()))
        );
        assert_eq!(
            names(Agent::Codex, "other"),
            (None, Some("Burim name".into()))
        );
        assert_eq!(
            names(Agent::Claude, "thread"),
            (Some("Burim name".into()), None)
        );
    }

    #[derive(Debug, Deserialize, Serialize)]
    struct TestRecord {
        id: String,
    }

    fn record(id: &str) -> TestRecord {
        TestRecord { id: id.to_owned() }
    }

    fn confirm(path: &Path, id: &str) -> io::Result<()> {
        remember(path, record(id), |entry| Some(entry.id.as_str()))
    }

    fn name(path: &Path, id: &str, value: Option<&str>) -> io::Result<()> {
        update_details(
            path,
            |entry: &TestRecord| entry.id == id,
            |details| {
                details.name = value.map(str::to_owned);
            },
        )
    }

    fn pin(path: &Path, id: &str, pinned: bool) -> io::Result<()> {
        update_details(
            path,
            |entry: &TestRecord| entry.id == id,
            |details| {
                details.pinned = pinned;
            },
        )
    }

    #[test]
    fn carries_pinned_status_when_a_different_record_becomes_latest_then_returns() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        write_record(
            &path,
            &serde_json::json!({ "id": "first", "name": "결제", "pinned": true }),
        )
        .unwrap();

        confirm(&path, "second").unwrap();
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(saved["id"], "second");
        assert_ne!(saved["pinned"], true);
        assert_eq!(saved["previous"][0]["record"]["id"], "first");
        assert_eq!(saved["previous"][0]["pinned"], true);

        confirm(&path, "first").unwrap();
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(saved["pinned"], true);
        assert_eq!(saved["name"], "결제");
        assert_eq!(saved["previous"][0]["record"]["id"], "second");
    }

    #[test]
    fn names_update_only_the_matching_record_without_reordering_or_reconfirming_it() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        write_record(&path, &record("legacy")).unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(
            name(&path, "missing", Some("Other")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        name(&path, "legacy", Some("결제 오류 확인")).unwrap();
        confirm(&path, "second").unwrap();
        let latest = History::<TestRecord>::read(&path).unwrap().confirmed_at;
        name(&path, "legacy", Some("Payment fix")).unwrap();
        name(&path, "second", Some("Tests")).unwrap();
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(saved["id"], "second");
        assert_eq!(saved["confirmed_at"], latest.unwrap());
        assert_eq!(saved["name"], "Tests");
        assert_eq!(saved["previous"][0]["record"]["id"], "legacy");
        assert!(saved["previous"][0]["confirmed_at"].is_null());
        assert_eq!(saved["previous"][0]["name"], "Payment fix");

        confirm(&path, "legacy").unwrap();
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(saved["name"], "Payment fix");
        assert_eq!(saved["previous"][0]["name"], "Tests");
        name(&path, "legacy", None).unwrap();
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert!(saved.get("name").is_none());
        assert_eq!(saved["previous"][0]["name"], "Tests");
    }

    #[test]
    fn concurrent_pin_name_and_confirmations_preserve_each_update() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        confirm(&path, "one").unwrap();
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                barrier.wait();
                name(&path, "one", Some("First task")).unwrap();
            });
            threads.spawn(|| {
                barrier.wait();
                pin(&path, "one", true).unwrap();
            });
            for id in ["one", "two"] {
                let barrier = &barrier;
                let path = &path;
                threads.spawn(move || {
                    barrier.wait();
                    confirm(path, id).unwrap();
                });
            }
        });
        let saved: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(saved["previous"].as_array().unwrap().len(), 1);
        let (changed, other) = if saved["id"] == "one" {
            assert_eq!(saved["previous"][0]["record"]["id"], "two");
            (&saved, &saved["previous"][0])
        } else {
            assert_eq!(saved["id"], "two");
            assert_eq!(saved["previous"][0]["record"]["id"], "one");
            (&saved["previous"][0], &saved)
        };
        assert_eq!(changed["name"], "First task");
        assert_eq!(changed["pinned"], true);
        assert_ne!(other["pinned"], true);
    }

    #[test]
    fn retains_legacy_record_and_refreshes_an_existing_id_without_duplicates() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        write_record(&path, &record("legacy")).unwrap();
        let legacy = History::<TestRecord>::read(&path).unwrap();
        assert_eq!(legacy.latest.id, "legacy");
        assert!(legacy.confirmed_at.is_none());
        assert!(!legacy.details.pinned);

        confirm(&path, "first").unwrap();
        confirm(&path, "second").unwrap();
        confirm(&path, "first").unwrap();

        let history = History::<TestRecord>::read(&path).unwrap();
        assert_eq!(history.latest.id, "first");
        assert!(history.confirmed_at.is_some());
        assert_eq!(history.previous.len(), 2);
        assert_eq!(history.previous[0].record.id, "second");
        assert_eq!(history.previous[1].record.id, "legacy");
        assert!(history.previous[1].confirmed_at.is_none());
        let old_reader: TestRecord = serde_json::from_reader(File::open(path).unwrap()).unwrap();
        assert_eq!(old_reader.id, "first");
    }

    #[test]
    fn concurrent_writers_keep_both_confirmed_ids() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            for id in ["one", "two"] {
                let path = &path;
                let barrier = &barrier;
                threads.spawn(move || {
                    barrier.wait();
                    confirm(path, id).unwrap();
                });
            }
        });
        let mut ids = History::<TestRecord>::read(&path)
            .unwrap()
            .into_entries(|entry| entry.id)
            .into_iter()
            .map(|entry| entry.record)
            .collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, ["one", "two"]);
    }

    #[test]
    fn failed_replacement_leaves_the_last_good_history_readable() {
        use std::os::unix::fs::PermissionsExt;

        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("history.json");
        confirm(&path, "one").unwrap();
        confirm(&path, "two").unwrap();
        name(&path, "one", Some("First task")).unwrap();
        let before = fs::read(&path).unwrap();
        let permissions = storage.path().metadata().unwrap().permissions();
        fs::set_permissions(storage.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let result = confirm(&path, "three");
        let rename = name(&path, "one", Some("Unsaved"));
        let pinned = pin(&path, "one", true);
        fs::set_permissions(storage.path(), permissions).unwrap();
        assert!(result.is_err());
        assert!(rename.is_err());
        assert!(pinned.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let saved = History::<TestRecord>::read(&path).unwrap();
        assert_eq!(saved.latest.id, "two");
        assert_eq!(saved.previous[0].record.id, "one");
        assert!(!saved.previous[0].details.pinned);

        pin(&path, "one", true).unwrap();
        let saved = History::<TestRecord>::read(&path).unwrap();
        assert!(saved.previous[0].details.pinned);
        assert_eq!(
            saved.previous[0].details.name.as_deref(),
            Some("First task")
        );
        pin(&path, "one", false).unwrap();
        let saved = History::<TestRecord>::read(&path).unwrap();
        assert!(!saved.previous[0].details.pinned);
        assert_eq!(saved.latest.id, "two");
    }

    #[test]
    fn only_the_first_launch_for_the_project_and_agent_can_resume() {
        let runtime = tempfile::tempdir().unwrap();
        let project = Path::new("/first/api");
        let first = Lease::acquire(runtime.path(), project, Agent::Codex).unwrap();
        assert!(first.solo);
        let second = Lease::acquire(runtime.path(), project, Agent::Codex).unwrap();
        assert!(!second.solo);
        assert!(
            Lease::acquire(runtime.path(), project, Agent::Claude)
                .unwrap()
                .solo
        );
        assert!(
            Lease::acquire(runtime.path(), Path::new("/second/api"), Agent::Codex)
                .unwrap()
                .solo
        );
        drop(first);
        assert!(
            !Lease::acquire(runtime.path(), project, Agent::Codex)
                .unwrap()
                .solo
        );
        drop(second);
        assert!(
            Lease::acquire(runtime.path(), project, Agent::Codex)
                .unwrap()
                .solo
        );
    }
}
