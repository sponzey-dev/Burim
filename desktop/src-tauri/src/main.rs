use crate::i18n::{Message, Text};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use skills::Repository;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{Sender, SyncSender, sync_channel},
};
use tauri::{AppHandle, Emitter, Manager, State, ipc::Channel};

mod about;
mod agent_launch;
mod codex;
mod codex_resume;
mod codex_title;
mod editor;
mod editor_font;
mod editor_quick_open;
mod editor_search;
mod external_cli;
mod file_events;
#[path = "../../../src/i18n.rs"]
mod i18n;
mod language;
mod notifications;
mod plugin_alerts;
mod project_skills;
mod skill_window;
mod update;
mod workspace_session;
// Share the on-disk Skills Manager implementation with the terminal dashboard.
#[path = "../../../src/local.rs"]
mod local;
#[allow(dead_code)]
#[path = "../../../src/plugins.rs"]
mod plugins;
#[path = "../../../src/project_path.rs"]
mod project_path;
#[allow(dead_code)]
#[path = "../../../src/session.rs"]
mod session;
#[allow(dead_code, unused_imports)]
#[path = "../../../src/skills/mod.rs"]
mod skills;
#[allow(dead_code)]
#[path = "../../../src/watch.rs"]
mod watch;

#[derive(Default)]
struct Desktop {
    workspaces: Mutex<Workspaces>,
    agent_launch: Mutex<Option<agent_launch::Runtime>>,
    quitting: AtomicBool,
    external_stop: Mutex<Option<Sender<()>>>,
    plugin_stop: Mutex<Option<Sender<()>>>,
    file_events: Mutex<file_events::FileEvents>,
    editor_search_request: std::sync::atomic::AtomicU32,
}

#[derive(Default)]
struct Workspaces {
    next_id: u32,
    next_session: u32,
    next_item: u32,
    skill_windows: BTreeMap<u32, String>,
    next_skill_change: u32,
    skill_repository_revision: u32,
    skills_profile: project_skills::ActiveProfile,
    global_skills: project_skills::SkillView,
    skill_source_editor: editor::Editor,
    skill_source_target: Option<project_skills::SkillSourceTarget>,
    github_skill_lookup: Option<project_skills::GithubLookup>,
    folders: BTreeMap<u32, Workspace>,
    external_cli: external_cli::ExternalCli,
    plugin_alerts: plugin_alerts::PluginAlerts,
}

struct Workspace {
    path: PathBuf,
    shells: BTreeMap<u32, Shell>,
    codex: Option<codex::ManagedCodex>,
    editor: BTreeMap<u32, editor::Editor>,
    skills: project_skills::SkillView,
}

#[derive(Clone, Serialize, PartialEq)]
struct TerminalAgent {
    name: &'static str,
    pid: i32,
    started: String,
    #[serde(skip)]
    conversation: Option<(agent_launch::Agent, String)>,
}

struct Shell {
    agent: Option<TerminalAgent>,
    resume: codex_resume::Reports,
    pending_codex: Option<codex_resume::Resume>,
    pty: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    input: SyncSender<String>,
    exit: ShellExit,
    launched_agent: Option<agent_launch::Agent>,
}

enum ShellExit {
    Agent,
    Watching(Channel<TerminalEvent>),
    Exited,
}

#[derive(Serialize)]
struct Folder {
    id: u32,
    path: String,
    history_error: Option<Text>,
}

#[derive(Serialize)]
struct RecentFolders {
    profile: &'static str,
    revision: u32,
    paths: Vec<PathBuf>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
enum TerminalEvent {
    Output(Vec<u8>),
    Ended(Option<String>),
    ShellExited,
}

fn message(error: impl std::fmt::Display) -> Text {
    error.to_string().into()
}

impl Workspaces {
    fn poll_shell_exits(&mut self) {
        // The PTY stream can close before the shell, or outlive it through a background job.
        for shell in self
            .folders
            .values_mut()
            .flat_map(|folder| folder.shells.values_mut())
        {
            if let ShellExit::Watching(output) = &shell.exit
                && matches!(shell.child.try_wait(), Ok(Some(_)))
            {
                let _ = output.send(TerminalEvent::ShellExited);
                shell.exit = ShellExit::Exited;
            }
        }
    }

    fn internal_terminals(&self) -> BTreeMap<u32, String> {
        self.folders
            .values()
            .flat_map(|folder| folder.shells.iter())
            .filter_map(|(&id, shell)| {
                let tty = shell.pty.tty_name()?;
                Some((id, tty.file_name()?.to_str()?.to_owned()))
            })
            .collect()
    }

    fn update_agents(
        &mut self,
        snapshot: Result<watch::Snapshot, String>,
        before: BTreeMap<u32, String>,
        runtime: Option<&agent_launch::Runtime>,
    ) -> bool {
        let after = self.internal_terminals();
        let mut changed = false;
        for folder in self.folders.values_mut() {
            for (&id, shell) in &mut folder.shells {
                // Require the same PTY throughout the scan. Background jobs don't own the prompt.
                let agent = after
                    .get(&id)
                    .filter(|tty| before.get(&id) == Some(*tty))
                    .and_then(|tty| {
                        let group = shell.pty.process_group_leader()?;
                        let (key, _) = snapshot.as_ref().ok()?.iter().find(|(key, process)| {
                            process.terminal == *tty && unsafe { libc::getpgid(key.pid) } == group
                        })?;
                        let kind = match key.agent {
                            watch::Agent::Codex => agent_launch::Agent::Codex,
                            watch::Agent::Claude => agent_launch::Agent::Claude,
                        };
                        let conversation = shell
                            .current_conversation(id, kind, runtime)
                            .and_then(|(cwd, id)| (cwd == folder.path).then_some((kind, id)));
                        Some(TerminalAgent {
                            name: key.agent.label(),
                            pid: key.pid,
                            started: key.started.clone(),
                            conversation,
                        })
                    });
                changed |= shell.agent != agent;
                shell.agent = agent;
            }
        }
        let internal = before
            .into_values()
            .chain(after.into_values())
            .collect::<Vec<_>>();
        self.external_cli.update(snapshot, &internal) || changed
    }

    fn folder_mut(&mut self, id: u32) -> Result<&mut Workspace, Text> {
        self.folders
            .get_mut(&id)
            .ok_or_else(|| Message::new("error.workspace_closed").into())
    }

    fn allocate_item(&mut self) -> u32 {
        self.next_item += 1;
        self.next_item
    }

    fn shell_mut(&mut self, id: u32, terminal: u32) -> Result<&mut Shell, Text> {
        self.folder_mut(id)?
            .shells
            .get_mut(&terminal)
            .ok_or_else(|| Message::new("error.terminal_inactive").into())
    }
}

impl Workspace {
    fn conversation_tab(
        &mut self,
        agent: agent_launch::Agent,
        conversation: &str,
        runtime: Option<&agent_launch::Runtime>,
        snapshot: &watch::Snapshot,
    ) -> Result<Option<u32>, Text> {
        let mut unidentified = false;
        for (&id, shell) in &mut self.shells {
            if !shell.running()? {
                continue;
            }
            let mut live = shell.current_conversation(id, agent, runtime);
            if live.is_none()
                && agent == agent_launch::Agent::Codex
                && shell.prompt_has_foreground()
            {
                live = shell
                    .pending_codex
                    .as_ref()
                    .and_then(|resume| Some((resume.cwd().to_owned(), resume.id.clone()?)));
            }
            if live
                .as_ref()
                .is_some_and(|(cwd, id)| cwd == &self.path && id == conversation)
            {
                return Ok(Some(id));
            }
            if live.is_none() {
                let tty = shell.pty.tty_name();
                let tty = tty
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .and_then(|name| name.to_str());
                unidentified |= shell.launched_agent == Some(agent)
                    || snapshot.iter().any(|(key, process)| {
                        key.agent == agent.watched()
                            && tty == Some(process.terminal.as_str())
                            && codex_resume::Owner::foreground(key.pid, shell.pty.as_ref())
                                .is_some()
                    });
            }
        }
        if unidentified {
            Err(Message::new("agent_menu.conversation_unverified")
                .with("agent", agent.label())
                .into())
        } else {
            Ok(None)
        }
    }
}

#[tauri::command]
fn external_activity(desktop: State<'_, Desktop>) -> Result<external_cli::Activity, Text> {
    let titles = codex_title::titles();
    let workspaces = desktop.workspaces.lock().map_err(message)?;
    let mut activity = workspaces.external_cli.folders(
        workspaces
            .folders
            .iter()
            .map(|(&id, folder)| (id, folder.path.as_path())),
    );
    for folder in workspaces.folders.values() {
        for (&id, shell) in &folder.shells {
            if let Some(agent) = &shell.agent {
                let conversation = agent.conversation.as_ref().and_then(|(kind, id)| {
                    agent_launch::Conversation::label(&folder.path, *kind, id, &titles)
                });
                activity.terminals.insert(
                    id,
                    external_cli::TerminalActivity {
                        agent: agent.clone(),
                        conversation,
                    },
                );
            }
        }
    }
    Ok(activity)
}

fn observe_external(app: AppHandle) -> Sender<()> {
    let mut titles = codex_title::titles();
    watch::observe(move || {
        let current_titles = codex_title::titles();
        let names_changed = !std::sync::Arc::ptr_eq(&titles, &current_titles);
        titles = current_titles;
        let desktop = app.state::<Desktop>();
        let Ok(mut workspaces) = desktop.workspaces.lock() else {
            return false;
        };
        workspaces.poll_shell_exits();
        let internal = workspaces.internal_terminals();
        drop(workspaces);

        let snapshot = watch::snapshot();

        let Ok(mut workspaces) = desktop.workspaces.lock() else {
            return false;
        };
        // The set of open PTYs can change while ps is reading process information.
        let runtime = desktop.agent_launch.lock().ok();
        let changed = workspaces.update_agents(
            snapshot,
            internal,
            runtime.as_deref().and_then(Option::as_ref),
        );
        drop(runtime);
        drop(workspaces);
        if changed || names_changed {
            let _ = app.emit("external-activity-changed", ());
        }
        true
    })
}

#[tauri::command]
fn recent_folders(desktop: State<'_, Desktop>) -> Result<RecentFolders, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .recent_folders(&Repository::skills_home()?)
}

#[tauri::command]
fn forget_recent_folder(
    desktop: State<'_, Desktop>,
    path: PathBuf,
    revision: u32,
) -> Result<RecentFolders, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .forget_recent_folder(&Repository::skills_home()?, &path, revision)
}

#[tauri::command]
fn register_folder(
    desktop: State<'_, Desktop>,
    path: PathBuf,
    revision: Option<u32>,
) -> Result<Folder, Text> {
    desktop.workspaces.lock().map_err(message)?.open_folder(
        &path,
        Repository::skills_home().map_err(Text::from),
        revision,
    )
}

#[tauri::command]
fn restore_folder(desktop: State<'_, Desktop>, path: PathBuf) -> Result<Folder, Text> {
    let canonical = project_path::project_directory(&path)?;
    if canonical != path {
        return Err(Message::new("workspace_restore.path_changed").into());
    }
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .register_path(canonical)
}

impl Workspaces {
    fn check_recent_revision(&self, revision: u32) -> Result<(), Text> {
        if revision != self.skill_repository_revision {
            return Err(Message::new("error.recent_context").into());
        }
        Ok(())
    }

    fn forget_recent_folder(
        &self,
        home: &Path,
        path: &Path,
        revision: u32,
    ) -> Result<RecentFolders, Text> {
        self.check_recent_revision(revision)?;
        let profile = self.profile()?;
        let paths = profile.forget_folder(home, path).map_err(message)?;
        Ok(RecentFolders {
            profile: profile.label(),
            revision,
            paths,
        })
    }

    fn recent_folders(&self, home: &Path) -> Result<RecentFolders, Text> {
        let profile = self.profile()?;
        Ok(RecentFolders {
            profile: profile.label(),
            revision: self.skill_repository_revision,
            paths: profile.recent_folders(home)?,
        })
    }

    fn open_folder(
        &mut self,
        requested: &Path,
        home: Result<PathBuf, Text>,
        revision: Option<u32>,
    ) -> Result<Folder, Text> {
        if let Some(revision) = revision {
            self.check_recent_revision(revision)?;
        }
        let canonical = project_path::project_directory(requested)
            .map_err(|detail| Message::new("error.workspace_open").with_text("detail", detail))?;
        let mut folder = self.register_path(canonical.clone())?;
        folder.history_error = home
            .and_then(|home| {
                self.profile()?
                    .remember_folder(&home, &canonical)
                    .map_err(message)
            })
            .err();
        Ok(folder)
    }

    fn register_path(&mut self, canonical: PathBuf) -> Result<Folder, Text> {
        let path = canonical
            .to_str()
            .ok_or(Message::new("error.invalid_path_encoding"))?
            .to_owned();
        let id = if let Some((&id, _)) = self.folders.iter().find(|(_, f)| f.path == canonical) {
            id
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.folders.insert(
                id,
                Workspace {
                    path: canonical.clone(),
                    shells: Default::default(),
                    codex: None,
                    editor: Default::default(),
                    skills: Default::default(),
                },
            );
            id
        };
        Ok(Folder {
            id,
            path,
            history_error: None,
        })
    }
}

#[cfg(test)]
mod recent_folder_tests {
    use super::*;
    use crate::skills::profiles::Profile;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn forgetting_a_moved_path_preserves_other_profiles_and_latest_order() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let a = base.join("client-a/api");
        let b = base.join("client-b/api");
        let c = base.join("third");
        let d = base.join("new");
        for path in [&a, &b, &c, &d] {
            fs::create_dir_all(path).unwrap();
        }
        let mut desktop = Workspaces::default();
        desktop.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        for path in [&c, &b, &a] {
            Profile::Work.remember_folder(&base, path).unwrap();
        }
        Profile::Personal.remember_folder(&base, &b).unwrap();
        let snapshot = desktop.recent_folders(&base).unwrap();
        fs::rename(&b, base.join("moved")).unwrap();
        let result = desktop
            .forget_recent_folder(&base, &b, snapshot.revision)
            .unwrap();
        assert_eq!(result.paths, vec![a.clone(), c.clone()]);
        assert_eq!(
            Profile::Personal.recent_folders(&base).unwrap(),
            vec![b.clone()]
        );
        assert_eq!(Profile::Work.recent_folders(&base).unwrap(), result.paths);

        Profile::Work.remember_folder(&base, &b).unwrap();
        let mut other = Workspaces::default();
        other.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        other.open_folder(&d, Ok(base.clone()), None).unwrap();
        let expected = vec![d, a, c];
        assert_eq!(
            desktop
                .forget_recent_folder(&base, &b, snapshot.revision)
                .unwrap()
                .paths,
            expected
        );
        Profile::Work.remember_folder(&base, &b).unwrap();
        let other_snapshot = other.recent_folders(&base).unwrap();
        other
            .forget_recent_folder(&base, &b, other_snapshot.revision)
            .unwrap();
        assert_eq!(
            desktop
                .forget_recent_folder(&base, &b, snapshot.revision)
                .unwrap()
                .paths,
            expected
        );

        desktop
            .switch_profile(Profile::Personal, |_| Ok(()))
            .unwrap();
        assert!(
            desktop
                .forget_recent_folder(&base, &b, snapshot.revision)
                .is_err()
        );
        assert_eq!(Profile::Personal.recent_folders(&base).unwrap(), vec![b]);
        assert_eq!(Profile::Work.recent_folders(&base).unwrap(), expected);
    }

    #[test]
    fn failed_recent_removal_can_retry_without_closing_the_workspace() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let b = base.join("open-project");
        fs::create_dir(&b).unwrap();
        let source = b.join("README.md");
        fs::write(&source, "original").unwrap();
        let mut desktop = Workspaces::default();
        let opened = desktop.open_folder(&b, Ok(base.clone()), None).unwrap();
        let snapshot = desktop.recent_folders(&base).unwrap();
        let settings = base.join("Library/Application Support/Burim");
        let permissions = fs::metadata(&settings).unwrap().permissions();
        fs::set_permissions(&settings, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = desktop.forget_recent_folder(&base, &b, snapshot.revision);
        fs::set_permissions(settings, permissions).unwrap();
        assert!(failed.is_err());
        assert_eq!(
            desktop.recent_folders(&base).unwrap().paths,
            vec![b.clone()]
        );
        assert!(
            desktop
                .forget_recent_folder(&base, &b, snapshot.revision)
                .unwrap()
                .paths
                .is_empty()
        );
        assert_eq!(desktop.folder_mut(opened.id).unwrap().path, b);
        assert_eq!(fs::read_to_string(source).unwrap(), "original");
    }

    #[test]
    fn registered_folders_update_the_shared_recent_order() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let a = base.join("client-a/api");
        let b = base.join("client-b/api");
        let c = base.join("personal");
        let alias = base.join("alias");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::create_dir(&c).unwrap();
        symlink(&a, &alias).unwrap();
        Profile::Work.remember_folder(&base, &b).unwrap();
        let mut desktop = Workspaces::default();
        desktop.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert_eq!(
            desktop.recent_folders(&base).unwrap().paths,
            vec![b.clone()]
        );
        let first = desktop.open_folder(&a, Ok(base.clone()), None).unwrap();
        desktop.open_folder(&b, Ok(base.clone()), None).unwrap();
        let recent = desktop.recent_folders(&base).unwrap();
        assert_eq!(
            desktop
                .open_folder(&alias, Ok(base.clone()), Some(recent.revision))
                .unwrap()
                .id,
            first.id
        );
        assert_eq!(desktop.folders.len(), 2);
        assert_eq!(
            Profile::Work.recent_folders(&base).unwrap(),
            vec![a.clone(), b.clone()]
        );
        desktop
            .switch_profile(Profile::Personal, |_| Ok(()))
            .unwrap();
        assert!(
            desktop
                .open_folder(&a, Ok(base.clone()), Some(recent.revision))
                .is_err()
        );
        assert!(desktop.recent_folders(&base).unwrap().paths.is_empty());
        desktop.open_folder(&c, Ok(base.clone()), None).unwrap();
        assert_eq!(desktop.recent_folders(&base).unwrap().paths, vec![c]);
        assert_eq!(Profile::Work.recent_folders(&base).unwrap(), vec![a, b]);
    }

    #[test]
    fn invalid_folders_and_history_write_failures_preserve_the_last_record() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let a = base.join("first");
        let b = base.join("second");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let mut desktop = Workspaces::default();
        desktop.open_folder(&a, Ok(base.clone()), None).unwrap();
        let missing = base.join("missing");
        let error = desktop
            .open_folder(&missing, Ok(base.clone()), None)
            .err()
            .unwrap();
        assert!(error.to_string().contains(missing.to_str().unwrap()));
        assert_eq!(desktop.folders.len(), 1);

        let settings = base.join("Library/Application Support/Burim");
        let permissions = fs::metadata(&settings).unwrap().permissions();
        fs::set_permissions(&settings, fs::Permissions::from_mode(0o500)).unwrap();
        let opened = desktop.open_folder(&b, Ok(base.clone()), None);
        fs::set_permissions(&settings, permissions).unwrap();
        let opened = opened.unwrap();
        assert!(opened.history_error.is_some());
        assert_eq!(desktop.folder_mut(opened.id).unwrap().path, b);
        assert_eq!(
            desktop.recent_folders(&base).unwrap().paths,
            vec![a.clone()]
        );
        let retried = desktop.open_folder(&b, Ok(base.clone()), None).unwrap();
        assert_eq!(retried.id, opened.id);
        assert!(retried.history_error.is_none());
        assert_eq!(desktop.recent_folders(&base).unwrap().paths, vec![b, a]);
    }
}

fn pty_size(cols: u16, rows: u16) -> Result<PtySize, Text> {
    if cols == 0 || rows == 0 {
        return Err(Message::new("error.terminal_dimensions").into());
    }
    Ok(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
}

fn spawn_terminal(
    mut command: CommandBuilder,
    size: PtySize,
    output: Channel<TerminalEvent>,
    launched_agent: Option<agent_launch::Agent>,
) -> Result<Shell, Text> {
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    let resume = codex_resume::Reports::install(&mut command);
    let native = native_pty_system();
    let pair = native.openpty(size).map_err(message)?;
    let mut reader = pair.master.try_clone_reader().map_err(message)?;
    let mut writer = pair.master.take_writer().map_err(message)?;
    let child = pair.slave.spawn_command(command).map_err(message)?;
    let exit = if launched_agent.is_some() {
        ShellExit::Agent
    } else {
        ShellExit::Watching(output.clone())
    };
    drop(pair.slave);
    let (input, writes) = sync_channel::<String>(64);
    std::thread::spawn(move || {
        for text in writes {
            if writer.write_all(text.as_bytes()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        let mut bytes = [0; 8192];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => {
                    if output
                        .send(TerminalEvent::Output(bytes[..n].to_vec()))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // The master can report EIO after the slave side closes.
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) => {
                    let _ = output.send(TerminalEvent::Ended(Some(e.to_string())));
                    return;
                }
            }
        }
        let _ = output.send(TerminalEvent::Ended(None));
    });
    Ok(Shell {
        agent: None,
        resume,
        pending_codex: None,
        pty: pair.master,
        child,
        input,
        exit,
        launched_agent,
    })
}

impl Shell {
    fn current_conversation(
        &self,
        terminal: u32,
        agent: agent_launch::Agent,
        runtime: Option<&agent_launch::Runtime>,
    ) -> Option<(PathBuf, String)> {
        match agent {
            agent_launch::Agent::Codex => {
                let resume = self.resume.reported(self.pty.as_ref())?;
                Some((resume.cwd().to_owned(), resume.id.clone()?))
            }
            agent_launch::Agent::Claude => {
                let live = runtime?.live_claude(terminal, self.pty.as_ref())?;
                Some((live.cwd, live.session_id))
            }
        }
    }

    fn running(&mut self) -> Result<bool, Text> {
        Ok(self.child.try_wait().map_err(message)?.is_none())
    }

    fn prompt_has_foreground(&self) -> bool {
        let group = self
            .pty
            .process_group_leader()
            .and_then(|group| u32::try_from(group).ok());
        self.launched_agent.is_none()
            && self
                .child
                .process_id()
                .is_some_and(|pid| group == Some(pid))
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        if let Some(group) = self.pty.process_group_leader().filter(|group| *group > 1) {
            // This is the foreground group from this session's own PTY.
            unsafe { libc::killpg(group, libc::SIGHUP) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Serialize)]
struct TerminalStart {
    terminal: u32,
    codex: bool,
    agent: bool,
    retry: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectAgentRequest {
    kind: agent_launch::Agent,
    resume: Option<String>,
    #[serde(default)]
    from_recent: bool,
}

#[derive(Serialize)]
struct ProjectConversation {
    terminal: Option<u32>,
    id: String,
}

#[tauri::command]
fn project_conversation(
    desktop: State<'_, Desktop>,
    id: u32,
    agent: agent_launch::Agent,
    conversation_id: Option<String>,
) -> Result<ProjectConversation, Text> {
    let snapshot = watch::snapshot().map_err(|_| {
        Message::new("agent_menu.conversation_unverified").with("agent", agent.label())
    })?;
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    let conversation = match conversation_id {
        Some(id) => agent_launch::Conversation::selected(&folder.path, agent, &id)?,
        None => agent_launch::Conversation::latest(&folder.path, agent)?,
    };
    let id = conversation.id().to_owned();
    let terminal = folder.conversation_tab(agent, &id, runtime.as_ref(), &snapshot)?;
    Ok(ProjectConversation { terminal, id })
}

#[tauri::command]
fn recent_project_conversations(
    desktop: State<'_, Desktop>,
    id: u32,
) -> Result<Vec<agent_launch::RecentConversation>, Text> {
    use agent_launch::{Agent, Conversation};
    let titles = codex_title::titles();
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    let mut recent = Conversation::recent(&folder.path, &titles)?;
    for (&id, shell) in &mut folder.shells {
        if !matches!(shell.running(), Ok(true)) {
            continue;
        }
        for agent in [Agent::Codex, Agent::Claude] {
            if let Some((cwd, conversation)) =
                shell.current_conversation(id, agent, runtime.as_ref())
                && cwd == folder.path
                && let Some(entry) = recent
                    .iter_mut()
                    .find(|entry| entry.agent == agent && entry.id == conversation)
            {
                entry.open = true;
            }
        }
    }
    Ok(recent)
}

#[tauri::command]
async fn set_recent_conversation_name(
    desktop: State<'_, Desktop>,
    id: u32,
    agent: agent_launch::Agent,
    conversation_id: String,
    name: Option<String>,
) -> Result<Option<String>, Text> {
    let (project, projects) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let project = workspaces.folder_mut(id)?.path.clone();
        let projects = workspaces
            .folders
            .values()
            .map(|folder| folder.path.clone())
            .collect::<Vec<_>>();
        (project, projects)
    };
    tauri::async_runtime::spawn_blocking(move || {
        agent_launch::Conversation::set_name(
            &project, agent, &conversation_id, name.as_deref(), &projects,
        )
    })
    .await
    .map_err(message)?
}

#[tauri::command]
fn set_recent_conversation_pinned(
    desktop: State<'_, Desktop>,
    id: u32,
    agent: agent_launch::Agent,
    conversation_id: String,
    pinned: bool,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    agent_launch::Conversation::set_pinned(&folder.path, agent, &conversation_id, pinned)
}

fn shell_command(path: &Path) -> CommandBuilder {
    let executable = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let mut command = CommandBuilder::new(executable);
    command.args(["-l", "-i"]);
    command.cwd(path);
    command
}

#[tauri::command]
fn codex_retry_candidate(
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
) -> Result<codex_resume::Candidate, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    if workspaces.shell_mut(id, terminal)?.pending_codex.is_none() {
        return Err(Message::new("workspace_restore.codex_no_pending").into());
    }
    let paths = workspaces
        .folders
        .values()
        .map(|folder| folder.path.clone())
        .collect::<Vec<_>>();
    codex_resume::Candidate::find(&paths)
        .ok_or_else(|| Message::new("workspace_restore.codex_not_found").into())
}

#[tauri::command]
fn start_terminal(
    desktop: State<'_, Desktop>,
    id: u32,
    cols: u16,
    rows: u16,
    output: Channel<TerminalEvent>,
    codex: Option<codex_resume::Resume>,
    previous: Option<u32>,
    candidate: Option<codex_resume::Candidate>,
    project_agent: Option<ProjectAgentRequest>,
) -> Result<TerminalStart, Text> {
    use agent_launch::{Agent, Conversation};
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let paths = workspaces
        .folders
        .values()
        .map(|folder| folder.path.clone())
        .collect::<Vec<_>>();
    let terminal = workspaces.allocate_item();
    let folder = workspaces.folder_mut(id)?;
    let path = project_path::project_directory(&folder.path)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let mut pending_codex = previous
        .and_then(|id| folder.shells.get(&id))
        .and_then(|shell| shell.pending_codex.clone());
    let (command, running_agent) = if let Some(request) = project_agent {
        if runtime.is_none() {
            return Err(Message::new("agent_menu.start_unavailable").into());
        }
        if let Some(expected) = request.resume {
            let conversation = if request.from_recent {
                Conversation::selected(&path, request.kind, &expected)?
            } else {
                Conversation::latest(&path, request.kind)?
            };
            if conversation.id() != expected {
                return Err(Message::new("agent_menu.conversation_changed").into());
            }
            let snapshot = watch::snapshot().map_err(|_| {
                Message::new("agent_menu.conversation_unverified")
                    .with("agent", request.kind.label())
            })?;
            if folder
                .conversation_tab(request.kind, &expected, runtime.as_ref(), &snapshot)?
                .is_some()
            {
                return Err(Message::new("agent_menu.conversation_opened").into());
            }
            match conversation {
                Conversation::Codex(codex) if codex.needs_confirmation(&path) => {
                    codex_resume::Candidate::find(&paths)
                        .ok_or_else(|| Message::new("workspace_restore.codex_not_found"))?;
                    pending_codex = Some(codex);
                    (shell_command(&path), None)
                }
                Conversation::Codex(codex) => (codex.command(&path)?, Some(Agent::Codex)),
                Conversation::Claude(session) => {
                    let mut command = request.kind.command(&path, &paths)?;
                    command.args(["--resume", &session.session_id]);
                    (command, Some(Agent::Claude))
                }
            }
        } else {
            (request.kind.command(&path, &paths)?, Some(request.kind))
        }
    } else if let Some(candidate) = candidate {
        let shell = previous
            .and_then(|id| folder.shells.get_mut(&id))
            .ok_or_else(|| Message::new("workspace_restore.codex_no_pending"))?;
        let resume = pending_codex
            .as_ref()
            .ok_or_else(|| Message::new("workspace_restore.codex_no_pending"))?;
        if shell.running()? && !shell.prompt_has_foreground() {
            return Err(Message::new("workspace_restore.codex_shell_busy").into());
        }
        (
            resume.retry_command(&path, &paths, &candidate)?,
            Some(Agent::Codex),
        )
    } else if let Some(codex) = codex {
        if codex.needs_confirmation(&path) {
            pending_codex = Some(codex);
            (shell_command(&path), None)
        } else {
            (codex.command(&path)?, Some(Agent::Codex))
        }
    } else {
        (shell_command(&path), None)
    };
    let mut command = command;
    if let Some(runtime) = runtime.as_ref() {
        if let Some(agent) = running_agent {
            command = runtime.track(command, &path, terminal, agent);
        } else {
            runtime.configure_shell(&mut command, &path, terminal);
        }
    }
    let mut shell = spawn_terminal(command, pty_size(cols, rows)?, output, running_agent)?;
    let retry = pending_codex.is_some();
    shell.pending_codex = pending_codex;
    folder.shells.insert(terminal, shell);
    if let Some(previous) = previous {
        folder.shells.remove(&previous);
    }
    Ok(TerminalStart {
        terminal,
        codex: running_agent == Some(Agent::Codex),
        agent: running_agent.is_some(),
        retry,
    })
}

#[tauri::command]
fn record_codex_resume(
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
    report: &str,
) -> Result<bool, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    let Some(shell) = folder.shells.get_mut(&terminal) else {
        return Ok(false);
    };
    if let Some((updated, recent)) = shell
        .resume
        .record(report, &folder.path, shell.pty.as_ref())
    {
        if updated {
            shell.pending_codex = None;
        }
        if let Some(resume) = recent {
            agent_launch::remember_codex(&folder.path, resume);
        }
    }
    Ok(shell.pending_codex.is_some())
}

#[tauri::command]
fn close_terminal(desktop: State<'_, Desktop>, id: u32, terminal: u32) -> Result<(), Text> {
    let shell = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folders
        .get_mut(&id)
        .and_then(|folder| folder.shells.remove(&terminal));
    drop(shell);
    Ok(())
}

#[tauri::command]
fn write_terminal(
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
    data: String,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    workspaces
        .shell_mut(id, terminal)?
        .input
        .try_send(data)
        .map_err(message)
}

#[tauri::command]
fn resize_terminal(
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
    cols: u16,
    rows: u16,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    workspaces
        .shell_mut(id, terminal)?
        .pty
        .resize(pty_size(cols, rows)?)
        .map_err(message)
}

#[tauri::command]
fn terminal_running(desktop: State<'_, Desktop>, id: u32) -> Result<bool, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    if folder
        .codex
        .as_ref()
        .is_some_and(codex::ManagedCodex::running)
    {
        return Ok(true);
    }
    for shell in folder.shells.values_mut() {
        if shell.running()? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
fn close_workspace(app: AppHandle, desktop: State<'_, Desktop>, id: u32) -> Result<(), Text> {
    let (folder, label) = {
        let mut state = desktop.workspaces.lock().map_err(message)?;
        (state.folders.remove(&id), state.skill_windows.remove(&id))
    };
    if let Some(window) = label.and_then(|name| app.get_webview_window(&name)) {
        let _ = window.destroy();
    }
    drop(folder);
    Ok(())
}

#[tauri::command]
fn quit(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    session: Option<workspace_session::Session>,
) -> Result<(), Text> {
    let folders = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        if let Some(mut session) = session {
            workspaces.poll_shell_exits();
            session.capture_codex(&workspaces);
            workspace_session::save(&session)?;
        }
        std::mem::take(&mut workspaces.folders)
    };
    drop(folders);
    desktop.quitting.store(true, Ordering::Relaxed);
    app.exit(0);
    Ok(())
}

#[cfg(target_os = "macos")]
fn set_main_window_appearance(app: &AppHandle) {
    unsafe extern "C" {
        fn burim_main_window_appearance(window: *mut std::ffi::c_void);
    }
    if let Some(window) = app.get_webview_window("main")
        && let Ok(window) = window.ns_window()
    {
        // Tauri calls setup on the main thread with the main window already created.
        unsafe { burim_main_window_appearance(window) };
    }
}

#[cfg(target_os = "macos")]
fn install_native_quit(app: &AppHandle) {
    static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();
    unsafe extern "C" {
        fn burim_install_app_quit_handler(callback: extern "C" fn() -> bool);
    }
    extern "C" fn request_quit() -> bool {
        let Some(app) = APP.get() else { return false };
        if app.state::<Desktop>().quitting.load(Ordering::Relaxed) {
            return false;
        }
        let Some(window) = app.get_webview_window("main") else {
            return false;
        };
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        window.emit("quit-requested", ()).is_ok()
    }
    if APP.set(app.clone()).is_ok() {
        // Setup runs on the AppKit thread after Tao installs its delegate.
        unsafe { burim_install_app_quit_handler(request_quit) };
    }
}

fn main() {
    if let Some(code) = agent_launch::handle_args() {
        std::process::exit(code);
    }
    let builder = tauri::Builder::default().manage(language::Language::load());
    #[cfg(target_os = "macos")]
    let builder =
        builder
            .menu(language::menu)
            .on_menu_event(|app, event| match event.id().as_ref() {
                "quit-burim" => {
                    let _ = app.emit("quit-requested", ());
                }
                about::MENU_ID => {
                    if let Err(error) = about::show(app) {
                        eprintln!("Burim About: {error}");
                    }
                }
                update::MENU_ID => {
                    if let Some(main) = app.get_webview_window("main") {
                        let _ = main.unminimize();
                        let _ = main.set_focus();
                        let _ = app.emit_to("main", "open-update-check", ());
                    }
                }
                "agent-notifications" => {
                    let _ = app.emit_to("main", "open-agent-notification-settings", ());
                }
                editor_quick_open::MENU_ID | language::CONVERSATION_QUICK_OPEN_ID => {
                    if app
                        .get_webview_window("main")
                        .is_some_and(|window| window.is_focused().unwrap_or(false))
                    {
                        let _ = app.emit_to("main", event.id().as_ref(), ());
                    }
                }
                editor_font::MENU_ID => {
                    if let Some(main) = app.get_webview_window("main") {
                        if main.is_minimized().unwrap_or(false) {
                            let _ = main.unminimize();
                        }
                        if !main.is_focused().unwrap_or(false) {
                            let _ = main.set_focus();
                        }
                        let _ = app.emit_to("main", "open-editor-settings", ());
                    }
                }
                language::SELECT_ALL_ID => {
                    if let Some(window) = app
                        .webview_windows()
                        .into_values()
                        .find(|window| window.is_focused().unwrap_or(false))
                    {
                        let _ = app.emit_to(window.label(), "select-all-input", ());
                    }
                }
                id => language::select(app, id),
            });

    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(Desktop {
            workspaces: Mutex::new(Workspaces {
                skills_profile: project_skills::ActiveProfile::load(),
                ..Workspaces::default()
            }),
            ..Desktop::default()
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                install_native_quit(app.handle());
                set_main_window_appearance(app.handle());
                notifications::initialize(app.handle());
            }
            let desktop = app.state::<Desktop>();
            *desktop.agent_launch.lock().map_err(message)? = agent_launch::Runtime::new().ok();
            let mut stop = desktop.external_stop.lock().map_err(message)?;
            *stop = Some(observe_external(app.handle().clone()));
            *desktop.plugin_stop.lock().map_err(message)? =
                Some(plugin_alerts::observe(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(skill_window::guard(tauri::generate_handler![
            skill_window::open_project_skills,
            skill_window::skill_window_context,
            language::current_language,
            editor_font::load_editor_font,
            editor_font::save_editor_font,
            editor::editor_undo_boundary,
            about::about_info,
            about::about_open_link,
            update::update_check,
            update::update_open_release,
            notifications::publish_agent_notifications,
            notifications::agent_notification_permission,
            notifications::notification_clicks,
            notifications::restore_notification_window,
            external_activity,
            recent_folders,
            forget_recent_folder,
            register_folder,
            restore_folder,
            workspace_session::load_workspace_session,
            start_terminal,
            project_conversation,
            recent_project_conversations,
            set_recent_conversation_name,
            set_recent_conversation_pinned,
            codex_retry_candidate,
            record_codex_resume,
            close_terminal,
            write_terminal,
            resize_terminal,
            terminal_running,
            close_workspace,
            quit,
            codex::start_codex,
            codex::send_codex_message,
            codex::answer_codex_request,
            codex::stop_codex,
            plugin_alerts::plugin_activity,
            plugin_alerts::refresh_plugins,
            plugin_alerts::register_plugin,
            plugin_alerts::unregister_plugin,
            plugin_alerts::set_plugin_enabled,
            editor::editor_list,
            editor_quick_open::editor_quick_open_paths,
            editor_quick_open::editor_quick_open_exists,
            editor_search::editor_search,
            editor_search::editor_cancel_search,
            editor_search::editor_check_search_result,
            file_events::watch_workspace_files,
            editor::editor_preview_image,
            editor::editor_preview_open_web,
            editor::editor_open,
            editor::editor_save,
            editor::editor_close,
            project_skills::skills_list,
            project_skills::skills_preview_target_registration,
            project_skills::skills_preview_target_unregistration,
            project_skills::skills_repository,
            project_skills::skills_switch_profile,
            project_skills::skills_choose_repository,
            project_skills::skills_create,
            project_skills::skills_import_folder,
            project_skills::skills_archive_name,
            project_skills::skills_import_archive,
            project_skills::skills_export_archive,
            project_skills::skills_lookup_github,
            project_skills::skills_cancel_github,
            project_skills::skills_import_github,
            project_skills::skills_source_files,
            project_skills::skills_source_diagnostics,
            project_skills::skills_installation_diagnostics,
            project_skills::skills_copy_codex_invocation,
            project_skills::skills_source_open,
            project_skills::skills_source_save,
            project_skills::skills_prepare,
            project_skills::skills_prepare_installation_copy,
            project_skills::skills_copy_installation_to_source,
            project_skills::skills_preview_installation_move,
            project_skills::skills_preview_backup,
            project_skills::skills_list_backups,
            project_skills::skills_recovery_backups,
            project_skills::skills_preview_recovery,
            project_skills::skills_preview_backup_deletion,
            project_skills::skills_compare_backup,
            project_skills::skills_promote_backup,
            project_skills::skills_preview_restore,
            project_skills::skills_preview_rename,
            project_skills::skills_preview_source_deletion,
            project_skills::skills_commit,
            project_skills::skills_cancel,
            project_skills::skills_leave,
        ]))
        .on_window_event(|window, event| {
            if window.label() != "main" {
                if matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                ) {
                    skill_window::release(&window.state::<Desktop>(), window.label());
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if !window.state::<Desktop>().quitting.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.emit("quit-requested", ());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("could not launch Burim")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Ok(mut watch) = app.state::<Desktop>().file_events.lock() {
                    watch.stop();
                }
                if let Ok(mut stop) = app.state::<Desktop>().plugin_stop.lock() {
                    stop.take();
                }
                if let Ok(mut stop) = app.state::<Desktop>().external_stop.lock() {
                    stop.take();
                }
                if let Ok(mut workspaces) = app.state::<Desktop>().workspaces.lock() {
                    workspaces.plugin_alerts.profile_changed();
                    let folders = std::mem::take(&mut workspaces.folders);
                    drop(workspaces);
                    drop(folders);
                }
                if let Ok(mut runtime) = app.state::<Desktop>().agent_launch.lock() {
                    runtime.take();
                }
            }
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !app.state::<Desktop>().quitting.load(Ordering::Relaxed) {
                    api.prevent_exit();
                    let _ = app.emit("quit-requested", ());
                }
            }
        });
}
