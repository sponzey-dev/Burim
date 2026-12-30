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
const CLAUDE_INSTALL: &str = "BURIM_CLAUDE_INSTALL";
const CLAUDE_OWNER: &str = "BURIM_CLAUDE_OWNER";
const ZDOTDIR: &str = "BURIM_USER_ZDOTDIR";

pub(super) struct Runtime {
    pub(super) usage: Option<std::os::unix::net::UnixDatagram>,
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
            usage: crate::usage::socket(directory.path()),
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
        if let Some(install) = original.get_env(CLAUDE_INSTALL) {
            command.env(CLAUDE_INSTALL, install);
        }
        if let Some(cwd) = original.get_cwd() {
            command.cwd(cwd);
        }
        self.environment(&mut command, project, terminal);
        command
    }

    pub(super) fn failure(
        &self,
        root: &Path,
        agent: Agent,
        terminal: u32,
        owner: &Owner,
        cwd: &Path,
        id: &str,
    ) -> PathBuf {
        failure_path(self.directory.path(), root, agent, terminal, owner, cwd, id)
    }

    fn failures(&self, root: &Path, agent: Agent) -> impl Iterator<Item = i64> {
        let prefix = format!("{}-", key(root, agent));
        fs::read_dir(self.directory.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(move |entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                (name.starts_with(&prefix) && name.ends_with(".failed"))
                    .then(|| failure_time(&entry.path()))
                    .flatten()
            })
    }

    pub(super) fn save_failed(&self, root: &Path, agent: Agent) -> bool {
        self.failures(root, agent).next().is_some()
    }

    pub(super) fn latest_failed(&self, root: &Path, agent: Agent) -> bool {
        let Some(last) = self.failures(root, agent).max() else {
            return false;
        };
        let (saved, _) = Conversation::project_records(root, agent);
        saved
            .first()
            .and_then(|entry| entry.confirmed_at)
            .is_none_or(|time| time < last)
    }

    pub(super) fn lock_live(&self, terminal: u32, pty: &dyn MasterPty) -> Option<File> {
        lock_history(&live_path(
            self.directory.path(),
            terminal,
            pty.process_group_leader()?,
        ))
        .ok()
    }

    pub(super) fn live_claude(&self, terminal: u32, pty: &dyn MasterPty) -> Option<ClaudeLive> {
        let group = pty.process_group_leader()?;
        let file = File::open(live_path(self.directory.path(), terminal, group)).ok()?;
        let live: ClaudeLive = serde_json::from_reader(file.take(16 * 1024)).ok()?;
        (Owner::foreground(group, pty).as_ref() == Some(&live.owner)).then_some(live)
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Hash, Serialize)]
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

#[derive(Default, Serialize)]
pub(super) struct ConversationList {
    pub(super) entries: Vec<RecentConversation>,
    pub(super) partial: bool,
}

pub(super) enum Conversation {
    Codex(Resume),
    Claude(ClaudeSession),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecentConversation {
    pub(super) cwd: PathBuf,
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
    pub(super) name: Option<String>,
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
    pub(super) fn cwd(&self) -> &Path {
        match self {
            Self::Codex(resume) => resume.cwd(),
            Self::Claude(session) => &session.cwd,
        }
    }

    pub(super) fn no_saved_codex(root: &Path) -> bool {
        let (records, partial) = Self::project_records(root, Agent::Codex);
        !partial && records.is_empty()
    }

    pub(super) fn latest(root: &Path, agent: Agent) -> Result<Self, Text> {
        let (records, partial) = Self::project_records(root, agent);
        if partial {
            return Err(Message::new("agent_menu.history_unavailable").into());
        }
        Self::first(records, agent)
    }

    fn first(records: Vec<Confirmation<Self>>, agent: Agent) -> Result<Self, Text> {
        let saved = records
            .into_iter()
            .next()
            .ok_or_else(|| Message::new("agent_menu.no_conversation").with("agent", agent.label()))?
            .record;
        if saved.valid_id(saved.cwd()).is_none() || !saved.cwd().is_dir() {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        saved.verify()
    }

    // Only files keyed by this workspace are eligible. A legacy *.shell.json
    // knows the working directory but not which parent opened the terminal.
    fn project_records(root: &Path, agent: Agent) -> (Vec<Confirmation<Self>>, bool) {
        let Some(path) = record_path(root, agent) else {
            return (vec![], true);
        };
        let mut paths = vec![path.clone()];
        let mut partial = false;
        let prefix = format!("{}.{}-", key(root, agent), agent.name());
        match fs::read_dir(path.parent().unwrap()) {
            Ok(dir) => {
                for file in dir {
                    let Ok(file) = file else {
                        partial = true;
                        continue;
                    };
                    let name = file.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with(&prefix) && name.ends_with(".shell.json") {
                        paths.push(file.path());
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => partial = true,
        }
        paths.sort();
        let mut records = Vec::new();
        for file in paths {
            let Ok(entries) = Self::records_at(&file, agent) else {
                partial = true;
                continue;
            };
            for entry in entries {
                let cwd = entry.record.cwd();
                if history_path(root, cwd, agent).as_ref() != Some(&file)
                    || (cwd != root
                        && cwd.exists()
                        && cwd.canonicalize().as_deref().ok() != Some(cwd))
                {
                    partial = true;
                    continue;
                }
                records.push(entry);
            }
        }
        records.sort_by_key(|entry| std::cmp::Reverse(entry.confirmed_at));
        (records, partial)
    }

    pub(super) fn selected(root: &Path, cwd: &Path, agent: Agent, id: &str) -> Result<Self, Text> {
        if !cwd.starts_with(root) || cwd.canonicalize().as_deref().ok() != Some(cwd) {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        Self::records(root, cwd, agent)?
            .into_iter()
            .find(|entry| entry.record.valid_id(cwd) == Some(id))
            .ok_or_else(|| Message::new("agent_menu.conversation_missing"))?
            .record
            .verify()
    }

    pub(super) fn recent(root: &Path, titles: &codex_title::Titles) -> ConversationList {
        let mut result = ConversationList::default();
        for agent in [Agent::Codex, Agent::Claude] {
            let (entries, partial) = Self::project_records(root, agent);
            result.partial |= partial;
            let mut seen = std::collections::HashSet::new();
            for entry in entries {
                let cwd = entry.record.cwd();
                let Some(id) = entry.record.valid_id(cwd) else {
                    result.partial = true;
                    continue;
                };
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                let (name, legacy_name) = conversation_names(agent, id, entry.details.name, titles);
                result.entries.push(RecentConversation {
                    agent,
                    id: id.to_owned(),
                    cwd: cwd.to_owned(),
                    confirmed_at: entry.confirmed_at,
                    name,
                    legacy_name,
                    pinned: entry.details.pinned,
                    open: false,
                });
            }
        }
        result
            .entries
            .sort_by_key(|entry| std::cmp::Reverse(entry.confirmed_at));
        result
    }

    pub(super) fn label(
        workspace: &Path,
        cwd: &Path,
        agent: Agent,
        id: &str,
        titles: &codex_title::Titles,
    ) -> Option<ConversationLabel> {
        Self::records(workspace, cwd, agent)
            .ok()?
            .into_iter()
            .find(|entry| entry.record.valid_id(cwd) == Some(id))
            .filter(|entry| match &entry.record {
                Self::Claude(session) => claude_transcript(session).is_some(),
                Self::Codex(_) => true,
            })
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
        workspace: &Path,
        cwd: &Path,
        agent: Agent,
        id: &str,
        name: Option<&str>,
        projects: &[PathBuf],
        started: Option<u64>,
        expected_name: Option<&str>,
        before_write: impl FnOnce(&Path, Option<&str>) -> bool,
    ) -> Result<Option<String>, Text> {
        let name = name.map(str::trim);
        if name == Some("") {
            return Err(Message::new("agent_menu.history_name_required").into());
        }
        if agent == Agent::Codex {
            let name = name.ok_or_else(|| Message::new("agent_menu.codex_name_required"))?;
            if !Self::records(workspace, cwd, agent)?
                .iter()
                .any(|entry| entry.record.valid_id(cwd) == Some(id))
            {
                return Err(Message::new("agent_menu.conversation_missing").into());
            }
            let codex = Candidate::find(projects).ok_or_else(|| {
                Message::new("agent_menu.executable_missing").with("agent", agent.label())
            })?;
            return codex_title::rename(codex.executable(), cwd, id, name, started, before_write)
                .map(Some)
                .map_err(|error| {
                    Message::new(match error.kind() {
                        io::ErrorKind::AlreadyExists => "agent_menu.name_confirm",
                        io::ErrorKind::Interrupted => "agent_menu.conversation_changed",
                        _ => "agent_menu.codex_name_save_failed",
                    })
                    .into()
                });
        }
        if let Some(started) = started {
            let Self::Claude(session) = Self::selected(workspace, cwd, agent, id)? else {
                return Err(Message::new("agent_menu.conversation_changed").into());
            };
            if !session
                .transcript_path
                .metadata()
                .and_then(|f| f.created())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .is_some_and(|age| age.as_secs() >= started)
            {
                return Err(Message::new("agent_menu.name_confirm").into());
            }
        }
        Self::change_details(
            workspace,
            cwd,
            agent,
            id,
            "agent_menu.history_name_save_failed",
            |details| {
                if expected_name.is_some_and(|old| details.name.as_deref().unwrap_or("") != old) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                details.name = name.map(str::to_owned);
                Ok(())
            },
        )?;
        Ok(name.map(str::to_owned))
    }

    pub(super) fn set_pinned(
        root: &Path,
        cwd: &Path,
        agent: Agent,
        id: &str,
        pinned: bool,
    ) -> Result<(), Text> {
        Self::change_details(
            root,
            cwd,
            agent,
            id,
            "agent_menu.history_pin_save_failed",
            |details| {
                details.pinned = pinned;
                Ok(())
            },
        )
    }

    fn change_details(
        workspace: &Path,
        cwd: &Path,
        agent: Agent,
        id: &str,
        failed: &'static str,
        update: impl FnOnce(&mut ConversationDetails) -> io::Result<()>,
    ) -> Result<(), Text> {
        if !session_id(id) {
            return Err(Message::new("agent_menu.conversation_missing").into());
        }
        let path = history_path(workspace, cwd, agent).ok_or_else(|| Message::new(failed))?;
        let result = match agent {
            Agent::Codex => update_details(
                &path,
                |entry: &Resume| entry.cwd() == cwd && entry.id.as_deref() == Some(id),
                update,
            ),
            Agent::Claude => update_details(
                &path,
                |entry: &ClaudeSession| entry.cwd == cwd && entry.session_id == id,
                update,
            ),
        };
        result.map_err(|error| {
            let key = if error.kind() == io::ErrorKind::Interrupted {
                "agent_menu.conversation_changed"
            } else if error.kind() == io::ErrorKind::NotFound {
                "agent_menu.conversation_missing"
            } else {
                failed
            };
            Message::new(key).into()
        })
    }

    fn records(
        workspace: &Path,
        cwd: &Path,
        agent: Agent,
    ) -> Result<Vec<Confirmation<Self>>, Text> {
        let path = history_path(workspace, cwd, agent)
            .ok_or_else(|| Message::new("agent_menu.history_unavailable"))?;
        Self::records_at(&path, agent)
    }

    fn records_at(path: &Path, agent: Agent) -> Result<Vec<Confirmation<Self>>, Text> {
        let records = match agent {
            Agent::Codex => History::read(path).map(|history| history.into_entries(Self::Codex)),
            Agent::Claude => History::read(path).map(|history| history.into_entries(Self::Claude)),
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
            Self::Codex(resume) if !resume.same_profile() => return None,
            Self::Codex(resume) => (resume.cwd(), resume.id.as_deref()?),
            Self::Claude(session) => (session.cwd.as_path(), session.session_id.as_str()),
        };
        (cwd == root && session_id(id)).then_some(id)
    }

    fn verify(self) -> Result<Self, Text> {
        if let Self::Claude(session) = &self
            && !session.verified_transcript()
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

pub(super) fn record_path(path: &Path, agent: Agent) -> Option<PathBuf> {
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

fn read_record<T: DeserializeOwned>(root: &Path, path: &Path, agent: Agent) -> Option<T> {
    let nested = root != path;
    if nested && let Ok(record) = History::<T>::read(&history_path(root, path, agent)?) {
        return Some(record.latest);
    }
    let path = record_path(path, agent)?;
    if nested && let Ok(record) = History::<T>::read(&nested_record_path(&path)) {
        return Some(record.latest);
    }
    let history = History::<T>::read(&path).ok()?;
    Some(history.latest)
}

fn legacy_path(root: &Path, cwd: &Path, agent: Agent) -> Option<PathBuf> {
    (cwd != root)
        .then(|| record_path(cwd, agent).map(|p| nested_record_path(&p)))
        .flatten()
}

fn nested_record_path(path: &Path) -> PathBuf {
    // A subfolder can also be registered as a workspace in its own right.
    path.with_extension("shell.json")
}

pub(super) fn history_path(workspace: &Path, cwd: &Path, agent: Agent) -> Option<PathBuf> {
    if !cwd.starts_with(workspace) {
        return None;
    }
    let path = record_path(cwd, agent)?;
    Some(if cwd == workspace {
        path
    } else {
        path.with_file_name(format!(
            "{}.{}.shell.json",
            key(workspace, agent),
            key(cwd, agent)
        ))
    })
}

fn update_details<T: Serialize + DeserializeOwned>(
    path: &Path,
    matches: impl Fn(&T) -> bool,
    update: impl FnOnce(&mut ConversationDetails) -> io::Result<()>,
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
    update(saved)?;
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

#[cfg(test)]
fn remember<T: Serialize + DeserializeOwned>(
    path: &Path,
    latest: T,
    id: impl Fn(&T) -> Option<&str>,
) -> io::Result<()> {
    remember_with_legacy(path, latest, id, None)
}

#[cfg(test)]
fn remember_with_legacy<T: Serialize + DeserializeOwned>(
    path: &Path,
    latest: T,
    id: impl Fn(&T) -> Option<&str>,
    legacy: Option<PathBuf>,
) -> io::Result<()> {
    remember_at(path, latest, id, legacy, SaveTime::now())
}

#[derive(Copy, Clone)]
pub(super) struct SaveTime {
    pub(super) at: i64,
    retry: bool,
}
impl SaveTime {
    pub(super) fn now() -> Self {
        Self {
            at: chrono::Utc::now().timestamp_millis(),
            retry: false,
        }
    }
    pub(super) fn retry(at: i64) -> Self {
        Self { at, retry: true }
    }
}

fn remember_at<T: Serialize + DeserializeOwned>(
    path: &Path,
    latest: T,
    id: impl Fn(&T) -> Option<&str>,
    legacy: Option<PathBuf>,
    time: SaveTime,
) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let _guard = lock_history(path)?;
    let (previous, details) = match History::read(path) {
        Ok(history) => {
            let mut entries = history.into_entries(std::convert::identity);
            if entries.iter().any(|e| {
                id(&e.record) == id(&latest)
                    && e.confirmed_at
                        .is_some_and(|t| t > time.at || (time.retry && t == time.at))
            }) {
                return Ok(());
            }
            let details = entries
                .iter_mut()
                .find(|entry| id(&entry.record) == id(&latest))
                .map(|entry| std::mem::take(&mut entry.details));
            entries.retain(|entry| id(&entry.record) != id(&latest));
            (entries, details)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), None),
        Err(error) => return Err(error),
    };
    // Only recover legacy details for an ID now confirmed in this workspace.
    let details = details
        .or_else(|| {
            History::<T>::read(&legacy?)
                .ok()?
                .into_entries(std::convert::identity)
                .into_iter()
                .find(|entry| id(&entry.record) == id(&latest))
                .map(|entry| entry.details)
        })
        .unwrap_or_default();
    let mut entries = previous;
    let entry = Confirmation {
        record: latest,
        confirmed_at: Some(time.at),
        details,
    };
    if time.retry {
        entries.push(entry);
    } else {
        entries.insert(0, entry);
    }
    // A retry keeps its original position. Equal timestamps favor a record
    // already saved rather than promoting an older retry.
    entries.sort_by_key(|e| std::cmp::Reverse(e.confirmed_at));
    let mut entries = entries.into_iter();
    let first = entries.next().unwrap();
    write_record(
        path,
        &History {
            latest: first.record,
            confirmed_at: first.confirmed_at,
            details: first.details,
            previous: entries.collect(),
        },
    )
}

pub(super) fn remember_codex(root: &Path, resume: Resume, time: SaveTime) -> Result<(), Text> {
    let path = history_path(root, resume.cwd(), Agent::Codex)
        .ok_or_else(|| Message::new("agent_menu.history_save_failed"))?;
    let legacy = legacy_path(root, resume.cwd(), Agent::Codex);
    remember_at(&path, resume, |entry| entry.id.as_deref(), legacy, time)
        .map_err(|_| Message::new("agent_menu.history_save_failed").into())
}

pub(super) fn remember_claude(
    root: &Path,
    session: ClaudeSession,
    time: SaveTime,
) -> io::Result<()> {
    let path =
        history_path(root, &session.cwd, Agent::Claude).ok_or(io::ErrorKind::InvalidInput)?;
    let legacy = legacy_path(root, &session.cwd, Agent::Claude);
    remember_at(
        &path,
        session,
        |entry| Some(entry.session_id.as_str()),
        legacy,
        time,
    )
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) install: Option<Candidate>,
    pub(super) session_id: String,
    pub(super) transcript_path: PathBuf,
    pub(super) cwd: PathBuf,
}

impl ClaudeSession {
    fn verified_transcript(&self) -> bool {
        claude_transcript(self).is_some_and(|path| {
            crate::conversation_recovery::matches_source(
                &path,
                Agent::Claude,
                &self.cwd,
                &self.session_id,
            )
        })
    }

    pub(super) fn accepts(&self, next: &Candidate) -> bool {
        self.install
            .as_ref()
            .is_some_and(|old| old.accepts(next, |bin| bin.signed_by(Agent::Claude)))
    }

    pub(super) fn candidate(projects: &[PathBuf]) -> Result<Candidate, Text> {
        claude_executable(projects)
            .and_then(|p| Candidate::at(&p, projects))
            .ok_or_else(|| {
                Message::new("agent_menu.executable_missing")
                    .with("agent", Agent::Claude.label())
                    .into()
            })
    }

    pub(super) fn resume_command(&self, candidate: &Candidate) -> Result<CommandBuilder, Text> {
        if !self.verified_transcript() || !candidate.is_current() {
            return Err(Message::new("agent_menu.conversation_changed").into());
        }
        let mut command = CommandBuilder::new(candidate.launcher());
        command.cwd(&self.cwd);
        command.args(["--resume", &self.session_id]);
        command.env(
            CLAUDE_INSTALL,
            serde_json::to_string(candidate)
                .map_err(|_| Message::new("agent_menu.conversation_changed"))?,
        );
        Ok(command)
    }
}

#[derive(Deserialize)]
struct ClaudeHook {
    hook_event_name: String,
    source: Option<String>,
    #[serde(flatten)]
    session: ClaudeSession,
}

#[derive(Deserialize, Serialize)]
pub(super) struct ClaudeLive {
    pub(super) install: Option<Candidate>,
    pub(super) owner: Owner,
    pub(super) fresh: bool,
    pub(super) transcript_path: PathBuf,
    pub(super) session_id: String,
    pub(super) cwd: PathBuf,
}

fn live_path(runtime: &Path, terminal: u32, group: i32) -> PathBuf {
    runtime.join(format!("claude-{terminal}-{group}.json"))
}

pub(super) fn claude_transcript(session: &ClaudeSession) -> Option<PathBuf> {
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

// The hook runs in a separate process. Share only the time of a failed
// confirmation, scoped to this runtime, foreground owner and exact target.
fn failure_path(
    runtime: &Path,
    root: &Path,
    agent: Agent,
    terminal: u32,
    owner: &Owner,
    cwd: &Path,
    id: &str,
) -> PathBuf {
    let digest = Sha256::new_with_prefix(serde_json::to_vec(owner).unwrap())
        .chain_update(cwd.as_os_str().as_encoded_bytes())
        .chain_update(id)
        .finalize();
    runtime.join(format!("{}-{terminal}-{digest:x}.failed", key(root, agent)))
}

pub(super) fn failure_time(path: &Path) -> Option<i64> {
    serde_json::from_reader(File::open(path).ok()?.take(64)).ok()
}

pub(super) fn mark_save_result(path: &Path, failed: bool, time: i64) {
    if failed {
        let _ = write_record(path, &time);
    } else {
        let _ = fs::remove_file(path);
    }
}

fn claude_hook() {
    let event = serde_json::from_reader::<_, ClaudeHook>(io::stdin().lock().take(256 * 1024));
    let (
        Ok(ClaudeHook {
            hook_event_name,
            source,
            mut session,
        }),
        Some(root),
    ) = (event, env::var_os(ROOT))
    else {
        return;
    };
    session.install = env::var(CLAUDE_INSTALL)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let Ok(cwd) = session.cwd.canonicalize() else {
        return;
    };
    let root = PathBuf::from(root);
    if !cwd.starts_with(&root) || !session_id(&session.session_id) {
        return;
    }
    if !matches!(
        hook_event_name.as_str(),
        "SessionStart" | "UserPromptSubmit" | "Stop" | "SessionEnd"
    ) {
        return;
    }
    // Serialize switches in one terminal. A late Stop/SessionEnd must not
    // promote the conversation that was active before a /resume.
    let target = live_hook_target();
    // A delayed hook can outlive its tracked foreground process. Do not
    // treat it as an untracked launch and overwrite a newer conversation.
    if target.is_none() && env::var_os(CLAUDE_OWNER).is_some() {
        return;
    }
    let _guard = target
        .as_ref()
        .and_then(|(path, _)| lock_history(path).ok());
    if hook_event_name != "SessionStart"
        && let Some((path, owner)) = target.as_ref()
        && let Some(active) = File::open(path)
            .ok()
            .and_then(|f| serde_json::from_reader::<_, ClaudeLive>(f).ok())
        && (active.owner != *owner || active.session_id != session.session_id)
    {
        return;
    }
    if let Some((path, owner)) = &target
        && hook_event_name != "SessionEnd"
    {
        let _ = write_record(
            path,
            &ClaudeLive {
                install: session.install.clone(),
                owner: owner.clone(),
                cwd: cwd.clone(),
                session_id: session.session_id.clone(),
                transcript_path: session.transcript_path.clone(),
                fresh: hook_event_name == "SessionStart" && source.as_deref() == Some("startup"),
            },
        );
    }
    if hook_event_name == "SessionEnd" {
        let _ = clear_live_claude(&session.session_id);
    }
    session.cwd = cwd;
    let Some(transcript) = claude_transcript(&session) else {
        return;
    };
    session.transcript_path = transcript;
    if !session.verified_transcript() {
        return;
    }
    let marker = target.and_then(|(path, owner)| {
        Some(failure_path(
            path.parent()?,
            &root,
            Agent::Claude,
            env::var(TERMINAL).ok()?.parse().ok()?,
            &owner,
            &session.cwd,
            &session.session_id,
        ))
    });
    let time = SaveTime::now();
    let result = remember_claude(&root, session, time);
    if let Some(path) = marker {
        mark_save_result(&path, result.is_err(), time.at);
    }
}

fn live_hook_target() -> Option<(PathBuf, Owner)> {
    let runtime = PathBuf::from(env::var_os(RUNTIME)?);
    let terminal = env::var(TERMINAL).ok()?.parse().ok()?;
    let group = env::var(CLAUDE_OWNER).ok()?.parse().ok()?;
    let owner = Owner::in_group(group, group)?;
    Some((live_path(&runtime, terminal, group), owner))
}

fn clear_live_claude(session_id: &str) -> Option<()> {
    let (path, owner) = live_hook_target()?;
    let live: ClaudeLive = serde_json::from_reader(File::open(&path).ok()?.take(16 * 1024)).ok()?;
    if live.session_id == session_id && live.owner == owner {
        let _ = fs::remove_file(path);
    }
    Some(())
}

fn claude_settings(usage: bool) -> String {
    let update = serde_json::json!([{
        "hooks":[{"type":"command","command":"\"$BURIM_AGENT_HELPER\" --burim-claude-session","timeout":3}]
    }]);
    let mut settings = serde_json::json!({"hooks":{"SessionStart":update,"UserPromptSubmit":update,"Stop":update,"SessionEnd":update}});
    if usage {
        settings["statusLine"] = serde_json::json!({
            "type":"command","command":"\"$BURIM_AGENT_HELPER\" --burim-claude-usage"
        });
    }
    settings.to_string()
}

fn confirm_install(candidate: &Candidate) -> io::Result<()> {
    use std::io::{IsTerminal, Write};
    let cancelled = || io::Error::new(io::ErrorKind::Interrupted, "Resume cancelled");
    if !io::stdin().is_terminal() {
        return Err(cancelled());
    }
    let locale = crate::language::Language::load().locale();
    let prompt = Message::new("agent_menu.confirm_install").render(locale);
    eprint!(
        "{}\n{prompt} [y/N] ",
        candidate
            .executable()
            .to_string_lossy()
            .replace(char::is_control, "�")
    );
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if !line.trim().eq_ignore_ascii_case("y") || !candidate.is_current() {
        return Err(cancelled());
    }
    Ok(())
}

fn configure_resume(
    command: &mut Command,
    agent: Agent,
    cwd: &Path,
    root: &Path,
) -> io::Result<()> {
    let program = Path::new(command.get_program());
    let projects = &[root.to_owned()];
    let missing = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Cannot verify saved conversation",
        )
    };
    match agent {
        Agent::Codex => {
            let Some(mut resume) = read_record::<Resume>(root, cwd, agent) else {
                return Ok(());
            };
            let localized = |err: Text| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    err.render(crate::language::Language::load().locale()),
                )
            };
            if resume.cwd() != cwd || !resume.same_profile() {
                return Err(localized(
                    Message::new("workspace_restore.codex_scope_changed").into(),
                ));
            }
            let candidate = Candidate::at(program, projects).ok_or_else(|| {
                localized(Message::new("workspace_restore.codex_not_found").into())
            })?;
            resume
                .resolve_update(root, projects, Some(program))
                .map_err(localized)?;
            let saved = match resume.command(root) {
                Ok(saved) if Path::new(&saved.get_argv()[0]) == candidate.executable() => saved,
                _ if resume.id.is_some() => {
                    confirm_install(&candidate)?;
                    resume
                        .retry_command(root, projects, &candidate)
                        .map_err(localized)?
                }
                _ => return Err(missing()),
            };
            if !candidate.is_current() {
                return Err(localized(
                    Message::new("workspace_restore.codex_candidate_changed").into(),
                ));
            }
            command.args(&saved.get_argv()[1..]);
        }
        Agent::Claude => {
            if let Some(session) = read_record::<ClaudeSession>(root, cwd, agent) {
                if session.cwd != cwd || !session.verified_transcript() {
                    return Err(missing());
                }
                let candidate = Candidate::at(program, projects).ok_or_else(missing)?;
                if !session.accepts(&candidate) {
                    confirm_install(&candidate)?;
                }
                command.args(["--resume", &session.session_id]);
                command.env(CLAUDE_INSTALL, serde_json::to_string(&candidate)?);
            }
        }
    }
    Ok(())
}

fn track_claude_args(args: &[OsString]) -> bool {
    // Never override user-provided settings or change non-session subcommands.
    let mut resume = args.is_empty();
    for value in args {
        match value.to_str().unwrap_or("") {
            "--" => break,
            "--settings" | "--help" | "-h" | "--version" | "--no-session-persistence" => {
                return false;
            }
            s if s.starts_with("--settings=") => return false,
            "--resume" | "-r" | "-c" | "--continue" => resume = true,
            s if s.starts_with("--resume=") => resume = true,
            _ => (),
        }
    }
    resume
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
        if resume && args.is_empty() && lease.as_ref().is_some_and(|lease| lease.solo) {
            configure_resume(&mut command, agent, &cwd, &root)?;
        }
        if agent == Agent::Claude
            && (!resume || track_claude_args(&args))
            && Path::new(command.get_program()).is_absolute()
            && Path::new(command.get_program())
                .canonicalize()
                .is_ok_and(|path| !path.starts_with(&root))
        {
            let install = Candidate::at(Path::new(command.get_program()), &[root.clone()])
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            let expected = if resume {
                command
                    .get_envs()
                    .find(|(key, _)| *key == CLAUDE_INSTALL)
                    .and_then(|(_, v)| v.map(OsStr::to_owned))
            } else if args.first().is_some_and(|v| v == "--resume") {
                env::var_os(CLAUDE_INSTALL)
            } else {
                None
            };
            let encoded = serde_json::to_string(&install)?;
            if expected.is_some_and(|s| s != OsStr::new(&encoded)) {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            command.env(CLAUDE_INSTALL, encoded);
            let mut usage = false;
            if let Ok(terminal) = env::var(TERMINAL).unwrap_or_default().parse()
                && let Ok(pid) = i32::try_from(std::process::id())
                && unsafe { libc::getpgrp() } == pid
            {
                command.env(CLAUDE_OWNER, pid.to_string());
                live = Some(live_path(&runtime, terminal, pid));
                usage = crate::usage::enable(&runtime, terminal, pid, &cwd);
            }
            command.args(["--settings", &claude_settings(usage)]);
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
        "--burim-claude-usage" => {
            if let (Some(runtime), Some(terminal), Some(group)) = (
                env::var_os(RUNTIME),
                env::var(TERMINAL).ok().and_then(|s| s.parse().ok()),
                env::var(CLAUDE_OWNER).ok().and_then(|s| s.parse().ok()),
            ) {
                crate::usage::status(Path::new(&runtime), terminal, group);
            }
            Some(0)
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
    fn delayed_claude_record_requires_the_same_live_session() {
        use crate::{Desktop, Shell, ShellExit, TerminalAgent, recover_claude};
        use portable_pty::{PtySize, native_pty_system};
        let Some(home) = env::var_os("BURIM_TEST_DELAYED_HOME") else {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            assert!(
                Command::new(env::current_exe().unwrap())
                    .arg("delayed_claude_record_requires_the_same_live_session")
                    .env("BURIM_TEST_DELAYED_HOME", &home)
                    .env("HOME", &home)
                    .env("BURIM_SKILLS_HOME", &home)
                    .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        };
        let home = PathBuf::from(home);
        assert_eq!(Repository::skills_home().unwrap(), home);
        let project = home.join("a/api");
        let other = home.join("b/api");
        let store = home.join(".claude/projects/api");
        for dir in [&project, &other, &store] {
            fs::create_dir_all(dir).unwrap();
        }
        let key = "019b1c60-8fb6-7520-8f49-5a970cebce51";
        let transcript = store.join(format!("{key}.jsonl"));
        let runtime = Runtime::new().unwrap();
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let mut cmd = CommandBuilder::new("/bin/sleep");
        cmd.cwd(&project);
        cmd.arg("30");
        let child = pair.slave.spawn_command(cmd).unwrap();
        let pid = child.process_id().unwrap() as i32;
        drop(pair.slave);
        let owner = (0..100)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                Owner::foreground(pid, pair.master.as_ref())
            })
            .unwrap();
        let live = live_path(runtime.directory.path(), 1, pid);
        let report = |session_id: &str| {
            write_record(
                &live,
                &ClaudeLive {
                    owner: owner.clone(),
                    fresh: false,
                    cwd: project.clone(),
                    session_id: session_id.into(),
                    transcript_path: transcript.clone(),
                    install: None,
                },
            )
            .unwrap()
        };
        report(key);
        let desktop = Desktop::default();
        let shell = Shell {
            number: 1,
            output: Default::default(),
            source_missing: false,
            submitted: None,
            agent: Some(TerminalAgent {
                pid,
                started: "initial".into(),
                name: Agent::Claude.label(),
                conversation: None,
                history_modified: None,
                save: Default::default(),
            }),
            resume: Default::default(),
            pending_codex: None,
            pty: pair.master,
            child,
            input: std::sync::mpsc::sync_channel(1).0,
            exit: ShellExit::Agent,
            launched_agent: Some(Agent::Claude),
        };
        let (_, pending) = shell.save_observation(1, pid, Agent::Claude, Some(&runtime), &project);
        assert_eq!(pending.state, "unknown");
        assert!(pending.awaiting_record);
        assert_eq!(pending.id.as_deref(), Some(key));
        *desktop.agent_launch.lock().unwrap() = Some(runtime);
        let mut spaces = desktop.workspaces.lock().unwrap();
        let id = spaces.register_path(project.clone()).unwrap().id;
        let second = spaces.register_path(other.clone()).unwrap().id;
        spaces.folder_mut(id).unwrap().shells.insert(1, shell);
        drop(spaces);
        let observed = |started: &str| crate::ObservedChat {
            pid,
            started: started.into(),
            id: key.into(),
        };
        let check = || recover_claude(&desktop, id, 1, &observed("initial"));
        assert!(check().is_err());
        for cwd in [&other, &project] {
            fs::write(
                &transcript,
                serde_json::json!({"sessionId":key,"cwd":cwd}).to_string(),
            )
            .unwrap();
            assert!(recover_claude(&desktop, second, 1, &observed("initial")).is_err());
            assert!(recover_claude(&desktop, id, 1, &observed("stale")).is_err());
            assert!(recover_claude(&desktop, id, 2, &observed("initial")).is_err());
            let spaces = desktop.workspaces.lock().unwrap();
            let shell = &spaces.folders[&id].shells[&1];
            let runtime = desktop.agent_launch.lock().unwrap();
            let (_, ready) =
                shell.save_observation(1, pid, Agent::Claude, runtime.as_ref(), &project);
            assert!(!ready.awaiting_record);
            drop(runtime);
            drop(spaces);
            assert_eq!(check().is_ok(), cwd == &project);
        }
        let rename = |title, expected| {
            Conversation::set_name(
                &project,
                &project,
                Agent::Claude,
                key,
                Some(title),
                &[],
                None,
                expected,
                |_, _| false,
            )
        };
        rename("original", None).unwrap();
        assert!(rename("wrong", Some("obsolete")).is_err());
        let history = history_path(&project, &project, Agent::Claude).unwrap();
        let before = fs::read(&history).unwrap();
        assert!(check().unwrap());
        {
            let mut spaces = desktop.workspaces.lock().unwrap();
            let shell = spaces.shell_mut(id, 1).unwrap();
            let runtime = desktop.agent_launch.lock().unwrap();
            let runtime = runtime.as_ref().unwrap();
            shell.agent.as_mut().unwrap().conversation =
                shell.save_observation(1, pid, Agent::Claude, Some(runtime), &project).0;
            assert_eq!(crate::layout_presets::confirmed_id(shell, runtime, &project).as_deref(), Some(key));
            report("019b1c60-8fb6-7520-8f49-5a970cebce52");
            assert!(crate::layout_presets::confirmed_id(shell, runtime, &project).is_none());
        }
        assert!(check().is_err());
        assert_eq!(before, fs::read(history).unwrap());
        assert_eq!(
            desktop
                .workspaces
                .lock()
                .unwrap()
                .shell_mut(id, 1)
                .unwrap()
                .child
                .process_id(),
            Some(pid as u32)
        );
    }

    #[test]
    fn install_confirmation_does_not_override_conversation_identity() {
        use std::os::unix::fs::PermissionsExt;

        let Some(home) = env::var_os("BURIM_TEST_INSTALL_HOME") else {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let status = Command::new(env::current_exe().unwrap())
                .arg("install_confirmation_does_not_override_conversation_identity")
                .env("BURIM_TEST_INSTALL_HOME", &home)
                .env("BURIM_SKILLS_HOME", &home)
                .env("CODEX_HOME", home.join(".codex"))
                .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
                .env("PATH", home.join("bin"))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };
        let home = PathBuf::from(home);
        let project = home.join("a/api");
        let other = home.join("b/api");
        let codex = home.join(".codex/sessions/2026/12/26");
        let claude = home.join(".claude/projects/api");
        for dir in [&project, &other, &codex, &claude, &home.join("bin")] {
            fs::create_dir_all(dir).unwrap();
        }
        let id = "019b1c60-8fb6-7520-8f49-5a970cebce51";
        let candidate = |name: &str| {
            let path = home.join("bin").join(name);
            fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Candidate::at(&path, &[]).unwrap()
        };
        let bin = candidate("codex");
        let resume = bin.clone().conversation(project.clone(), id.into());
        let next = candidate("claude");
        let transcript = claude.join(format!("{id}.jsonl"));
        let legacy: ClaudeSession = serde_json::from_value(serde_json::json!({
            "session_id":id, "cwd":project, "transcript_path":transcript
        }))
        .unwrap();
        assert!(!legacy.accepts(&next));
        for cwd in [&project, &other] {
            let header = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}});
            fs::write(
                codex.join(format!("rollout-test-{id}.jsonl")),
                format!("{header}\n{{}}\n"),
            )
            .unwrap();
            let line = serde_json::json!({"sessionId":id,"cwd":cwd});
            fs::write(&transcript, line.to_string()).unwrap();
            assert_eq!(
                resume.retry_command(&project, &[], &bin).is_ok(),
                cwd == &project
            );
            assert_eq!(legacy.resume_command(&next).is_ok(), cwd == &project);
        }
    }

    #[test]
    fn explicit_resume_keeps_tracking_without_overriding_settings() {
        for args in [
            vec!["--resume", "id"],
            vec!["-r"],
            vec!["--continue"],
            vec!["-c"],
            vec!["--resume=id"],
        ] {
            assert!(track_claude_args(
                &args.into_iter().map(OsString::from).collect::<Vec<_>>()
            ));
        }
        for args in [
            vec!["--resume", "id", "--settings", "local.json"],
            vec!["--settings={}", "-c"],
            vec!["--help"],
        ] {
            assert!(!track_claude_args(
                &args.into_iter().map(OsString::from).collect::<Vec<_>>()
            ));
        }
    }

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

    #[test]
    fn latest_distinguishes_missing_history_corrupt_history_and_an_invalid_session() {
        let storage = tempfile::tempdir().unwrap();
        let root = storage.path();
        let path = root.join("history.json");
        let latest = || {
            Conversation::records_at(&path, Agent::Codex)
                .and_then(|records| Conversation::first(records, Agent::Codex))
        };
        let error = || {
            latest()
                .err()
                .expect("latest conversation should be unavailable")
        };
        assert_eq!(
            error(),
            Message::new("agent_menu.no_conversation")
                .with("agent", "Codex")
                .into()
        );
        fs::write(&path, b"{").unwrap();
        assert_eq!(
            error(),
            Message::new("agent_menu.history_unavailable").into()
        );

        let id = "019b1c60-8fb6-7520-8f49-5a970cebce51";
        let mut saved = serde_json::json!({
            "id": id, "cwd": root, "executable": "/fixture/codex", "no_daemon": false,
            "installation": { "device": 0, "inode": 0, "size": 0, "modified": [0, 0], "changed": [0, 0] },
        });
        write_record(&path, &saved).unwrap();
        assert_eq!(latest().ok().unwrap().id(), id);
        saved["id"] = serde_json::Value::Null;
        write_record(&path, &saved).unwrap();
        assert_eq!(
            error(),
            Message::new("agent_menu.conversation_missing").into()
        );
    }

    #[test]
    fn concurrent_save_keeps_failure_and_retry_order() {
        let runtime = Runtime::new().unwrap();
        let root = runtime.directory.path();
        for agent in [Agent::Codex, Agent::Claude] {
            let history = root.join(agent.name());
            fs::write(&history, b"unreadable").unwrap();
            assert!(confirm(&history, "x").is_err());
            let owner: Owner = serde_json::from_str(r#"{"pid":77,"started":[5,1]}"#).unwrap();
            let x = runtime.failure(root, agent, 1, &owner, root, "x");
            let y = runtime.failure(root, agent, 2, &owner, root, "y");
            mark_save_result(&x, true, 12);
            fs::remove_file(&history).unwrap();
            confirm(&history, "y").unwrap();
            mark_save_result(&y, false, 23);
            assert_eq!(failure_time(&x), Some(12));
            assert_eq!(failure_time(&y), None);
            assert_ne!(x, runtime.failure(root, agent, 1, &owner, root, "z"));
            assert_ne!(
                x,
                runtime.failure(root, agent, 1, &owner, &root.join("sub"), "x")
            );
            assert!(runtime.save_failed(root, agent), "Y cleared X");
            let retry = || {
                remember_at(
                    &history,
                    record("x"),
                    |entry| Some(entry.id.as_str()),
                    None,
                    SaveTime::retry(12),
                )
            };
            retry().unwrap();
            mark_save_result(&x, false, 12);
            assert!(!runtime.save_failed(root, agent));
            pin(&history, "x", true).unwrap();
            retry().unwrap();
            let saved = History::<TestRecord>::read(&history).unwrap();
            assert_eq!(saved.previous.len(), 1);
            assert!(saved.previous[0].details.pinned);
            assert_eq!(saved.previous[0].confirmed_at, Some(12));
            assert_eq!(
                History::<TestRecord>::read(&history).unwrap().latest.id,
                "y"
            );
        }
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
                Ok(())
            },
        )
    }

    fn pin(path: &Path, id: &str, pinned: bool) -> io::Result<()> {
        update_details(
            path,
            |entry: &TestRecord| entry.id == id,
            |details| {
                details.pinned = pinned;
                Ok(())
            },
        )
    }

    #[test]
    fn legacy_details_are_adopted_only_after_exact_reconfirmation() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("old.shell.json");
        let scoped = dir.path().join("workspace.shell.json");
        confirm(&legacy, "first").unwrap();
        name(&legacy, "first", Some("이전 이름")).unwrap();
        pin(&legacy, "first", true).unwrap();
        let before = fs::read(&legacy).unwrap();
        let adopt = |id| {
            remember_with_legacy(
                &scoped,
                record(id),
                |row| Some(&row.id),
                Some(legacy.clone()),
            )
            .unwrap()
        };
        adopt("other");
        assert!(!History::<TestRecord>::read(&scoped).unwrap().details.pinned);
        adopt("first");
        let saved = History::<TestRecord>::read(&scoped).unwrap();
        assert_eq!(saved.details.name.as_deref(), Some("이전 이름"));
        assert!(saved.details.pinned);
        name(&scoped, "first", None).unwrap();
        adopt("first");
        assert!(
            History::<TestRecord>::read(&scoped)
                .unwrap()
                .details
                .name
                .is_none()
        );
        assert_eq!(fs::read(legacy).unwrap(), before);
    }

    #[test]
    fn nested_conversation_names_use_distinct_history_and_survive_reconfirmation() {
        let workspace = Path::new("/projects/workspace");
        let cwd = workspace.join("tools");
        let nested = history_path(workspace, &cwd, Agent::Claude).unwrap();
        let standalone = history_path(&cwd, &cwd, Agent::Claude).unwrap();
        assert_ne!(nested, nested_record_path(&standalone));
        assert_ne!(
            nested,
            history_path(Path::new("/projects"), &cwd, Agent::Claude).unwrap()
        );
        assert!(
            history_path(
                workspace,
                Path::new("/projects/workspace-other"),
                Agent::Claude
            )
            .is_none()
        );

        let storage = tempfile::tempdir().unwrap();
        let history = storage.path().join(nested.file_name().unwrap());
        write_record(&history, &record("old")).unwrap();
        name(&history, "old", Some("하위 작업")).unwrap();
        confirm(&history, "new").unwrap();
        confirm(&history, "old").unwrap();
        let saved = History::<TestRecord>::read(&history).unwrap();
        assert_eq!(saved.latest.id, "old");
        assert_eq!(saved.details.name.as_deref(), Some("하위 작업"));
        assert_eq!(saved.previous[0].record.id, "new");
        assert!(
            !storage
                .path()
                .join(standalone.file_name().unwrap())
                .exists()
        );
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
