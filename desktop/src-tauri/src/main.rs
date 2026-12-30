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
mod codex_history;
mod codex_resume;
mod codex_title;
mod usage;
mod terminal_reload;
mod terminal_file;
mod conversation_recovery;
mod editor;
mod tree;
mod editor_font;
mod editor_quick_open;
mod editor_search;
mod external_cli;
mod file_events;
mod git_review;
#[path = "../../../src/i18n.rs"]
mod i18n;
mod language;
mod language_server;
mod notifications;
mod plugin_alerts;
mod project_skills;
mod skill_window;
mod update;
mod recovery;
mod workspace_session;
mod layout_presets;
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
    languages: language_server::Servers,
    recovery: std::sync::Arc<Mutex<recovery::Store>>,
    workspaces: Mutex<Workspaces>,
    agent_launch: Mutex<Option<agent_launch::Runtime>>,
    quitting: AtomicBool,
    external_stop: Mutex<Option<Sender<()>>>,
    plugin_stop: Mutex<Option<Sender<()>>>,
    file_events: Mutex<file_events::FileEvents>,
    editor_search_request: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct Workspaces {
    view_loaded: bool,
    review_generation: u64,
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
    intervals: BTreeMap<u32, std::sync::Arc<git_review::work_review::Snapshot>>,
    skills: project_skills::SkillView,
}

#[derive(Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct SaveObservation {
    revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_revision: Option<u64>,
    manual: bool,
    recovered: bool,
    can_assign: bool,
    manual_only: bool,
    awaiting_record: bool,
    #[serde(skip)]
    assignment_owner: Option<codex_resume::Owner>,
    state: &'static str,
    empty: bool,
    id: Option<String>,
    failed_at: Option<i64>,
    retry: Option<String>,
}

impl Default for SaveObservation {
    fn default() -> Self {
        Self {
            revision: 0,
            previous_revision: None,
            manual: false,
            recovered: false,
            can_assign: false,
            manual_only: false,
            awaiting_record: false,
            assignment_owner: None,
            state: "unknown",
            empty: false,
            id: None,
            failed_at: None,
            retry: None,
        }
    }
}

#[derive(Clone, Serialize, PartialEq)]
struct TerminalAgent {
    save: SaveObservation,
    name: &'static str,
    pid: i32,
    started: String,
    #[serde(skip)]
    conversation: Option<(agent_launch::Agent, PathBuf, String)>,
    #[serde(skip)]
    history_modified: Option<std::time::SystemTime>,
}

struct Shell {
    number: u32,
    output: terminal_reload::Output,
    source_missing: bool,
    submitted: Option<codex_resume::Owner>,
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
    Watching,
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
    Replay(Vec<u8>),
    CodexLinked,
    Ended(Option<String>),
    ShellExited,
}

#[tauri::command]
async fn copy_terminal_selection(window: tauri::Window, text: String) -> Result<(), Text> {
    if window.label() != "main" || text.is_empty() {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || skills::clipboard::copy_text(&text))
        .await
        .map_err(message)?
        .map_err(message)
}

#[tauri::command]
async fn terminal_paste_text(window: tauri::Window) -> Result<String, Text> {
    if window.label() != "main" || !window.is_focused().map_err(message)? {
        return Ok(String::new());
    }
    tauri::async_runtime::spawn_blocking(|| {
        let output = std::process::Command::new("/usr/bin/pbpaste")
            .env("LC_ALL", "en_US.UTF-8")
            .output()
            .map_err(message)?;
        if !output.status.success() {
            return Err(Message::new("terminal.paste_failed").into());
        }
        String::from_utf8(output.stdout).map_err(|_| Message::new("terminal.paste_failed").into())
    })
    .await
    .map_err(message)?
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
            if let ShellExit::Watching = &shell.exit
                && matches!(shell.child.try_wait(), Ok(Some(_)))
            {
                shell.output.send(TerminalEvent::ShellExited);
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
                        let (conversation, save) =
                            shell.save_observation(id, key.pid, kind, runtime, &folder.path);
                        // SessionStart can identify Claude before the transcript
                        // exists. Its first successful save must refresh the pencil.
                        let history_modified = conversation.as_ref().and_then(|(agent, cwd, _)| {
                            agent_launch::history_path(&folder.path, cwd, *agent)?
                                .metadata()
                                .ok()?
                                .modified()
                                .ok()
                        });
                        Some(TerminalAgent {
                            save,
                            history_modified,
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
        target: &Path,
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
                .is_some_and(|(cwd, id)| cwd == target && id == conversation)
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
fn external_activity(
    desktop: State<'_, Desktop>,
    refresh: Option<bool>,
) -> Result<external_cli::Activity, Text> {
    if refresh == Some(true) {
        let internal = desktop
            .workspaces
            .lock()
            .map_err(message)?
            .internal_terminals();
        let snapshot = watch::snapshot();
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let runtime = desktop.agent_launch.lock().map_err(message)?;
        workspaces.update_agents(snapshot, internal, runtime.as_ref());
    }
    activity_for_display(&desktop)
}

fn activity_for_display(desktop: &Desktop) -> Result<external_cli::Activity, Text> {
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
                let conversation = agent.conversation.as_ref().and_then(|(kind, cwd, id)| {
                    agent_launch::Conversation::label(&folder.path, cwd, *kind, id, &titles)
                });
                let mut agent = agent.clone();
                if conversation.is_some() && agent.save.failed_at.is_none() {
                    agent.save.state = "saved";
                }
                activity.terminals.insert(
                    id,
                    external_cli::TerminalActivity {
                        agent,
                        conversation,
                    },
                );
            }
        }
    }
    Ok(activity)
}

fn observe_external(app: AppHandle) -> Sender<()> {
    let mut usage = usage::Monitor::default();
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
        let active = usage::Active::scan(&workspaces);
        drop(workspaces);
        usage.receive(runtime.as_deref().and_then(Option::as_ref).and_then(|r| r.usage.as_ref()));
        drop(runtime);
        usage.update(&app, active);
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
                    intervals: Default::default(),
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
    app: AppHandle,
    id: u32,
    terminal: u32,
    mut command: CommandBuilder,
    size: PtySize,
    output: Channel<TerminalEvent>,
    launched_agent: Option<agent_launch::Agent>,
    number: u32,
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
        ShellExit::Watching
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
    let stream = terminal_reload::Output::new(output);
    let output = stream.clone();
    std::thread::spawn(move || {
        let mut reports = codex_resume::ReportStream::default();
        let mut bytes = [0; 8192];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => {
                    reports.feed(&bytes[..n], |report| {
                        record_codex_resume(&app, id, terminal, report, &output)
                    });
                    output.send(TerminalEvent::Output(bytes[..n].to_vec()));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // The master can report EIO after the slave side closes.
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) => {
                    output.send(TerminalEvent::Ended(Some(e.to_string())));
                    return;
                }
            }
        }
        output.send(TerminalEvent::Ended(None));
    });
    Ok(Shell {
        number,
        output: stream,
        source_missing: false,
        submitted: None,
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
    fn save_observation(
        &self,
        terminal: u32,
        pid: i32,
        kind: agent_launch::Agent,
        runtime: Option<&agent_launch::Runtime>,
        root: &Path,
    ) -> (
        Option<(agent_launch::Agent, PathBuf, String)>,
        SaveObservation,
    ) {
        use agent_launch::Agent;
        let mut save = SaveObservation::default();
        let Some(runtime) = runtime else {
            return (None, save);
        };
        let (owner, cwd, id) = match kind {
            Agent::Codex => {
                save.revision = self.resume.generation();
                save.manual = self.resume.manual();
                save.recovered = self.resume.recovered();
                let previous = self.resume.previous_display(pid, self.pty.as_ref(), root);
                save.previous_revision = previous.map(|(revision, _)| revision);
                let Some(resume) = self.resume.reported(self.pty.as_ref()) else {
                    if let Some((_, checking)) = previous {
                        save.state = if checking { "checking" } else { "last" };
                        if checking {
                            return (None, save);
                        }
                    }
                    // An authenticated ID can bind a draft without claiming
                    // that the original or the history write is confirmed.
                    if let Some(candidate) = self.resume.candidate(self.pty.as_ref(), root) {
                        save.id = candidate.id.clone();
                        return (None, save);
                    }
                    if let Some((invocation, manual_only)) =
                        self.resume
                            .linkable_invocation(pid, self.pty.as_ref(), root)
                    {
                        save.manual_only = manual_only;
                        let group_owner = self
                            .pty
                            .process_group_leader()
                            .and_then(|g| codex_resume::Owner::foreground(g, self.pty.as_ref()));
                        save.empty = previous.is_none()
                            && invocation.id.is_none()
                            && group_owner.is_some()
                            && group_owner != self.submitted;
                        if save.empty {
                            save.state = "pending";
                        } else if group_owner.is_some() {
                            save.assignment_owner =
                                codex_resume::Owner::foreground(pid, self.pty.as_ref());
                            save.can_assign = save.assignment_owner.is_some();
                        }
                    }
                    return (None, save);
                };
                let (Some(owner), Some(id)) = (self.resume.owner(), resume.id.as_ref()) else {
                    return (None, save);
                };
                if !resume.same_profile() {
                    return (None, save);
                }
                (owner.clone(), resume.cwd().to_path_buf(), id.clone())
            }
            Agent::Claude => {
                let Some(live) = runtime.live_claude(terminal, self.pty.as_ref()) else {
                    return (None, save);
                };
                if !live.cwd.starts_with(root) {
                    return (None, save);
                }
                let record = live.transcript_path.metadata();
                if !record
                    .as_ref()
                    .is_ok_and(|file| file.is_file() && file.len() > 0)
                {
                    // A file appearing later changes the existing activity snapshot.
                    save.awaiting_record = record.as_ref().is_ok_and(|file| file.is_file())
                        || record
                            .as_ref()
                            .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
                    save.empty = live.fresh
                        && self.submitted.as_ref() != Some(&live.owner)
                        && matches!(live.transcript_path.try_exists(), Ok(false));
                    if save.empty {
                        save.state = "pending";
                    }
                    save.id = Some(live.session_id);
                    return (None, save);
                }
                (live.owner, live.cwd, live.session_id)
            }
        };
        if !cwd.starts_with(root) {
            return (None, save);
        }
        let path = runtime.failure(root, kind, terminal, &owner, &cwd, &id);
        save.failed_at = agent_launch::failure_time(&path);
        save.id = Some(id.clone());
        if save.failed_at.is_some() {
            save.state = "failed";
            save.retry = path.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        }
        (Some((kind, cwd, id)), save)
    }

    fn remember_open(
        &self,
        root: &Path,
        terminal: u32,
        runtime: &agent_launch::Runtime,
        selected: agent_launch::Conversation,
    ) -> Result<(), Text> {
        use agent_launch::{Agent, Conversation, SaveTime};
        let changed = || Message::new("agent_menu.conversation_changed");
        let time = SaveTime::now();
        let (marker, result) = match selected {
            Conversation::Codex(request) => {
                // A shell awaiting confirmation of an updated CLI is not live.
                let Some(live) = self.resume.reported(self.pty.as_ref()) else {
                    return Ok(());
                };
                if live.id != request.id
                    || live.cwd() != request.cwd()
                    || self.resume.candidate(self.pty.as_ref(), root).is_none()
                {
                    return Err(changed().into());
                }
                let owner = self.resume.owner().ok_or_else(changed)?;
                let id = live.id.as_deref().ok_or_else(changed)?;
                let marker = runtime.failure(root, Agent::Codex, terminal, owner, live.cwd(), id);
                (
                    marker,
                    agent_launch::remember_codex(root, live.clone(), time),
                )
            }
            Conversation::Claude(mut session) => {
                let _guard = runtime
                    .lock_live(terminal, self.pty.as_ref())
                    .ok_or_else(changed)?;
                let live = runtime
                    .live_claude(terminal, self.pty.as_ref())
                    .ok_or_else(changed)?;
                if live.session_id != session.session_id
                    || live.cwd != session.cwd
                    || live.transcript_path != session.transcript_path
                {
                    return Err(changed().into());
                }
                let marker = runtime.failure(
                    root,
                    Agent::Claude,
                    terminal,
                    &live.owner,
                    &live.cwd,
                    &live.session_id,
                );
                session.install = live.install;
                let result = agent_launch::remember_claude(root, session, time)
                    .map_err(|_| Text::from(Message::new("agent_menu.history_save_failed")));
                (marker, result)
            }
        };
        agent_launch::mark_save_result(&marker, result.is_err(), time.at);
        result
    }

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
    source_missing: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectAgentRequest {
    confirmed_install: Option<codex_resume::Candidate>,
    kind: agent_launch::Agent,
    resume: Option<String>,
    #[serde(default)]
    from_recent: bool,
    cwd: Option<PathBuf>,
    source: Option<codex_history::Source>,
    file_key: Option<String>,
    #[serde(default)]
    automatic: bool,
}

#[derive(Serialize)]
struct ProjectConversation {
    confirm_install: Option<codex_resume::Candidate>,
    cwd: PathBuf,
    terminal: Option<u32>,
    id: String,
}

// Do not hold the workspace lock across filesystem scans or SQLite queries.
fn local_selection(
    desktop: &Desktop,
    id: u32,
    request: &ProjectAgentRequest,
) -> Result<agent_launch::Conversation, Text> {
    let (root, paths) = {
        let workspaces = desktop.workspaces.lock().map_err(message)?;
        let root = workspaces
            .folders
            .get(&id)
            .ok_or_else(|| Message::new("error.workspace_closed"))?
            .path
            .clone();
        (
            root,
            workspaces
                .folders
                .values()
                .map(|f| f.path.clone())
                .collect::<Vec<_>>(),
        )
    };
    let missing = || Message::new("agent_menu.conversation_missing");
    conversation_recovery::selected(
        &root,
        &paths,
        request.kind,
        request.cwd.as_deref().unwrap_or(&root),
        request.resume.as_deref().ok_or_else(missing)?,
        request.source.as_ref().ok_or_else(missing)?,
        request.file_key.as_deref(),
        request.automatic,
    )
}

fn accept_local(
    root: &Path,
    paths: &[PathBuf],
    request: &ProjectAgentRequest,
    runtime: Option<&agent_launch::Runtime>,
    conversation: agent_launch::Conversation,
) -> Result<agent_launch::Conversation, Text> {
    let changed = || Message::new("agent_menu.conversation_changed");
    if !conversation_recovery::belongs(root, conversation.cwd(), paths)
        || request.source.as_ref().ok_or_else(changed)?.stamp().ok() != request.file_key
        || (request.automatic
            && (!agent_launch::Conversation::no_saved_codex(root)
                || runtime.is_none_or(|r| r.latest_failed(root, request.kind))))
    {
        return Err(changed().into());
    }
    Ok(conversation)
}

#[tauri::command(async)]
fn project_conversation(
    desktop: State<'_, Desktop>,
    id: u32,
    agent: agent_launch::Agent,
    conversation_id: Option<String>,
    cwd: Option<PathBuf>,
    source: Option<codex_history::Source>,
    file_key: Option<String>,
    automatic: Option<bool>,
) -> Result<ProjectConversation, Text> {
    let request = ProjectAgentRequest {
        confirmed_install: None,
        kind: agent,
        resume: conversation_id,
        cwd,
        source,
        file_key,
        automatic: automatic.unwrap_or(false),
        from_recent: false,
    };
    let local = request
        .source
        .as_ref()
        .map(|_| local_selection(&desktop, id, &request))
        .transpose()?;
    let snapshot = watch::snapshot().map_err(|_| {
        Message::new("agent_menu.conversation_unverified").with("agent", agent.label())
    })?;
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let paths: Vec<_> = workspaces
        .folders
        .values()
        .map(|f| f.path.clone())
        .collect();
    let folder = workspaces.folder_mut(id)?;
    let target = request.cwd.as_deref().unwrap_or(&folder.path);
    let from_local = local.is_some();
    let conversation = match (request.resume.as_deref(), local) {
        (Some(_), Some(found)) => {
            accept_local(&folder.path, &paths, &request, runtime.as_ref(), found)?
        }
        (Some(id), None) => agent_launch::Conversation::selected(&folder.path, target, agent, id)?,
        (None, _) => {
            if runtime
                .as_ref()
                .is_some_and(|r| r.latest_failed(&folder.path, agent))
            {
                return Err(Message::new("agent_menu.history_save_failed").into());
            }
            agent_launch::Conversation::latest(&folder.path, agent)?
        }
    };
    let id = conversation.id().to_owned();
    let cwd = conversation.cwd().to_owned();
    let terminal = folder.conversation_tab(agent, &id, &cwd, runtime.as_ref(), &snapshot)?;
    let confirm_install = match &conversation {
        agent_launch::Conversation::Claude(session) if terminal.is_none() => {
            let next = agent_launch::ClaudeSession::candidate(&paths)?;
            (!session.accepts(&next)).then_some(next)
        }
        _ => None,
    };
    // Selecting a missing record can focus an existing tab. In that case
    // there is no new launch event to recreate the history entry.
    if from_local
        && let (Some(terminal), Some(runtime)) = (terminal, runtime.as_ref())
        && agent_launch::Conversation::label(&folder.path, &cwd, agent, &id, &Default::default())
            .is_none()
    {
        folder.shells[&terminal].remember_open(&folder.path, terminal, runtime, conversation)?;
    }
    Ok(ProjectConversation {
        terminal,
        id,
        cwd,
        confirm_install,
    })
}

#[tauri::command]
async fn find_missing_conversations(
    desktop: State<'_, Desktop>,
    id: u32,
    codex_only: Option<bool>,
    for_assignment: Option<bool>,
) -> Result<conversation_recovery::Results, Text> {
    let (root, paths) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        (
            workspaces.folder_mut(id)?.path.clone(),
            workspaces
                .folders
                .values()
                .map(|f| f.path.clone())
                .collect::<Vec<_>>(),
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        if for_assignment == Some(true) {
            conversation_recovery::assignment_candidates(&root, &paths)
        } else {
            conversation_recovery::find(&root, &paths, codex_only.unwrap_or(false))
        }
    })
    .await
    .map_err(message)
}

#[tauri::command]
fn recent_project_conversations(
    desktop: State<'_, Desktop>,
    id: u32,
) -> Result<agent_launch::ConversationList, Text> {
    use agent_launch::{Agent, Conversation};
    let titles = codex_title::titles();
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    let mut recent = Conversation::recent(&folder.path, &titles);
    recent.partial |= runtime.as_ref().is_some_and(|r| {
        r.save_failed(&folder.path, Agent::Claude) || r.save_failed(&folder.path, Agent::Codex)
    });
    for (&id, shell) in &mut folder.shells {
        if !matches!(shell.running(), Ok(true)) {
            continue;
        }
        for agent in [Agent::Codex, Agent::Claude] {
            if let Some((cwd, conversation)) =
                shell.current_conversation(id, agent, runtime.as_ref())
                && let Some(entry) = recent.entries.iter_mut().find(|entry| {
                    entry.cwd == cwd && entry.agent == agent && entry.id == conversation
                })
            {
                entry.open = true;
            }
        }
    }
    Ok(recent)
}

#[tauri::command]
async fn retry_conversation_save(
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
    agent: agent_launch::Agent,
    conversation_id: String,
    retry: String,
    revision: Option<u64>,
    failed_at: i64,
) -> Result<(), Text> {
    use agent_launch::{Agent, SaveTime};
    let changed = || Message::new("agent_menu.conversation_changed");
    let missing = || Message::new("agent_menu.conversation_missing");
    let failed = || Message::new("agent_menu.history_save_failed");
    // Recheck the foreground owner after looking up the original outside
    // the workspace lock. No source path is accepted from the webview.
    let target = |shell: &Shell, runtime: &agent_launch::Runtime, root: &Path| {
        let (cwd, current) = shell.current_conversation(terminal, agent, Some(runtime))?;
        if (agent == Agent::Codex && revision != Some(shell.resume.generation()))
            || current != conversation_id
            || !cwd.starts_with(root)
            || cwd.canonicalize().as_deref().ok() != Some(&cwd)
        {
            return None;
        }
        let owner = match agent {
            Agent::Codex => shell.resume.owner()?.clone(),
            Agent::Claude => runtime.live_claude(terminal, shell.pty.as_ref())?.owner,
        };
        let path = runtime.failure(root, agent, terminal, &owner, &cwd, &current);
        (path.file_name()?.to_str()? == retry
            && agent_launch::failure_time(&path) == Some(failed_at))
        .then_some((cwd, path))
    };
    let source = if agent == Agent::Codex {
        let cwd = {
            let mut workspaces = desktop.workspaces.lock().map_err(message)?;
            let folder = workspaces.folder_mut(id)?;
            let runtime = desktop.agent_launch.lock().map_err(message)?;
            target(
                folder.shells.get(&terminal).ok_or_else(changed)?,
                runtime.as_ref().ok_or_else(changed)?,
                &folder.path,
            )
            .ok_or_else(changed)?
            .0
        };
        let key = conversation_id.clone();
        Some(
            tauri::async_runtime::spawn_blocking(move || {
                let path = conversation_recovery::codex_source(&cwd, &key)?;
                let stamp = path.stamp().ok()?;
                Some((path, stamp))
            })
            .await
            .map_err(message)?
            .ok_or_else(missing)?,
        )
    } else {
        None
    };
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let runtime = runtime.as_ref().ok_or_else(changed)?;
    let shell = folder.shells.get(&terminal).ok_or_else(changed)?;
    let _guard = if agent == Agent::Claude {
        Some(
            runtime
                .lock_live(terminal, shell.pty.as_ref())
                .ok_or_else(changed)?,
        )
    } else {
        None
    };
    let (cwd, marker) = target(shell, runtime, &folder.path).ok_or_else(changed)?;
    let time = SaveTime::retry(failed_at);
    if let Some((source, stamp)) = source {
        let resume = shell
            .resume
            .candidate(shell.pty.as_ref(), &folder.path)
            .ok_or_else(changed)?;
        if source.stamp().ok().as_ref() != Some(&stamp) {
            return Err(missing().into());
        }
        agent_launch::remember_codex(&folder.path, resume.clone(), time)?;
    } else {
        let live = runtime
            .live_claude(terminal, shell.pty.as_ref())
            .ok_or_else(changed)?;
        let session = agent_launch::ClaudeSession {
            cwd,
            session_id: conversation_id,
            transcript_path: live.transcript_path,
            install: live.install,
        };
        let path = agent_launch::claude_transcript(&session).ok_or_else(missing)?;
        if !conversation_recovery::matches_source(&path, agent, &session.cwd, &session.session_id) {
            return Err(missing().into());
        }
        agent_launch::remember_claude(&folder.path, session, time).map_err(|_| failed())?;
    }
    agent_launch::mark_save_result(&marker, false, failed_at);
    Ok(())
}

#[derive(Deserialize)]
struct ObservedChat {
    pid: i32,
    started: String,
    id: String,
}

impl ObservedChat {
    fn matches(&self, shell: &Shell, agent: agent_launch::Agent) -> bool {
        shell.agent.as_ref().is_some_and(|a| {
            a.name == agent.label()
                && a.pid == self.pid
                && a.started == self.started
                && codex_resume::Owner::foreground(self.pid, shell.pty.as_ref()).is_some()
        })
    }
}

// SessionStart can precede creation of the transcript. No later hook is
// guaranteed. Verify the original outside the workspace lock, then serialize
// the final ownership check and write with Claude's session-switch hook.
fn with_live_claude<T>(
    desktop: &Desktop,
    id: u32,
    terminal: u32,
    conversation: &str,
    observed: &ObservedChat,
    write: impl FnOnce(
        &Path,
        &agent_launch::Runtime,
        agent_launch::ClaudeSession,
        &codex_resume::Owner,
    ) -> Result<T, Text>,
) -> Result<T, Text> {
    use agent_launch::{Agent, ClaudeSession};
    let changed = || Message::new("agent_menu.conversation_changed");
    let missing = || Message::new("agent_menu.conversation_missing");
    let matches =
        |shell: &Shell| observed.id == conversation && observed.matches(shell, Agent::Claude);
    let live = {
        let spaces = desktop.workspaces.lock().map_err(message)?;
        let shell = spaces
            .folders
            .get(&id)
            .and_then(|w| w.shells.get(&terminal))
            .filter(|s| matches(s))
            .ok_or_else(changed)?;
        desktop
            .agent_launch
            .lock()
            .map_err(message)?
            .as_ref()
            .and_then(|runtime| runtime.live_claude(terminal, shell.pty.as_ref()))
            .filter(|live| live.session_id == conversation)
            .ok_or_else(changed)?
    };
    let session = ClaudeSession {
        cwd: live.cwd,
        session_id: live.session_id,
        transcript_path: live.transcript_path,
        install: live.install,
    };
    let path = agent_launch::claude_transcript(&session).ok_or_else(missing)?;
    let stamp = conversation_recovery::file_key(&path).map_err(message)?;
    if !conversation_recovery::matches_source(&path, Agent::Claude, &session.cwd, conversation) {
        return Err(missing().into());
    }
    let spaces = desktop.workspaces.lock().map_err(message)?;
    let folder = spaces.folders.get(&id).ok_or_else(changed)?;
    let projects = spaces
        .folders
        .values()
        .map(|w| w.path.clone())
        .collect::<Vec<_>>();
    let shell = folder
        .shells
        .get(&terminal)
        .filter(|s| matches(s))
        .ok_or_else(changed)?;
    let runtime = desktop.agent_launch.lock().map_err(message)?;
    let runtime = runtime.as_ref().ok_or_else(changed)?;
    let _guard = runtime
        .lock_live(terminal, shell.pty.as_ref())
        .ok_or_else(changed)?;
    let now = runtime
        .live_claude(terminal, shell.pty.as_ref())
        .ok_or_else(changed)?;
    if now.owner != live.owner
        || now.session_id != conversation
        || now.cwd != session.cwd
        || now.transcript_path != session.transcript_path
        || agent_launch::claude_transcript(&session).as_ref() != Some(&path)
        || !conversation_recovery::belongs(&folder.path, &session.cwd, &projects)
        || conversation_recovery::file_key(&path).ok().as_ref() != Some(&stamp)
    {
        return Err(changed().into());
    }
    write(&folder.path, runtime, session, &now.owner)
}

#[tauri::command]
async fn recheck_claude(
    app: AppHandle,
    id: u32,
    terminal: u32,
    observer: ObservedChat,
) -> Result<bool, Text> {
    tauri::async_runtime::spawn_blocking(move || {
        recover_claude(&app.state::<Desktop>(), id, terminal, &observer)
    })
    .await
    .map_err(message)?
}

fn recover_claude(
    desktop: &Desktop,
    id: u32,
    terminal: u32,
    observer: &ObservedChat,
) -> Result<bool, Text> {
    use agent_launch::{Agent, Conversation, SaveTime};
    let key = observer.id.as_str();
    with_live_claude(
        desktop,
        id,
        terminal,
        key,
        observer,
        |root, runtime, session, owner| {
            let marker = runtime.failure(root, Agent::Claude, terminal, owner, &session.cwd, key);
            if agent_launch::failure_time(&marker).is_some() {
                return Ok(false);
            }
            if Conversation::label(root, &session.cwd, Agent::Claude, key, &Default::default())
                .is_none()
            {
                let time = SaveTime::now();
                let result = agent_launch::remember_claude(root, session, time);
                agent_launch::mark_save_result(&marker, result.is_err(), time.at);
                result.map_err(|_| Message::new("agent_menu.history_save_failed"))?;
            }
            Ok(true)
        },
    )
}

#[tauri::command]
async fn set_recent_conversation_name(
    app: AppHandle,
    revision: Option<u64>,
    expected_name: Option<String>,
    observer: Option<ObservedChat>,
    desktop: State<'_, Desktop>,
    id: u32,
    agent: agent_launch::Agent,
    conversation_id: String,
    name: Option<String>,
    terminal: Option<u32>,
    cwd: Option<PathBuf>,
    deferred: Option<bool>,
) -> Result<Option<String>, Text> {
    let (project, cwd, projects, started) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let folder = workspaces.folder_mut(id)?;
        let project = folder.path.clone();
        let started = if deferred == Some(true) {
            let shell = terminal
                .and_then(|t| folder.shells.get(&t))
                .ok_or_else(|| Message::new("agent_menu.conversation_changed"))?;
            let current = shell
                .agent
                .as_ref()
                .ok_or_else(|| Message::new("agent_menu.conversation_changed"))?;
            Some(
                codex_resume::Owner::foreground(current.pid, shell.pty.as_ref())
                    .ok_or_else(|| Message::new("agent_menu.conversation_changed"))?
                    .started_at(),
            )
        } else {
            None
        };
        let cwd = if let Some(terminal) = terminal {
            let runtime = desktop.agent_launch.lock().map_err(message)?;
            folder
                .shells
                .get(&terminal)
                .filter(|shell| {
                    observer
                        .as_ref()
                        .is_some_and(|o| o.id == conversation_id && o.matches(shell, agent))
                })
                .and_then(|shell| shell.current_conversation(terminal, agent, runtime.as_ref()))
                .filter(|(cwd, id)| cwd.starts_with(&project) && id == &conversation_id)
                .map(|(cwd, _)| cwd)
                .ok_or_else(|| {
                    Message::new("agent_menu.conversation_unverified").with("agent", agent.label())
                })?
        } else {
            let target = cwd.unwrap_or_else(|| project.clone());
            agent_launch::Conversation::selected(&project, &target, agent, &conversation_id)?;
            target
        };
        let projects = workspaces
            .folders
            .values()
            .map(|folder| folder.path.clone())
            .collect::<Vec<_>>();
        (project, cwd, projects, started)
    };
    tauri::async_runtime::spawn_blocking(move || {
        if agent == agent_launch::Agent::Claude
            && let Some(terminal) = terminal
        {
            let observer = observer
                .as_ref()
                .ok_or_else(|| Message::new("agent_menu.conversation_changed"))?;
            return with_live_claude(
                &app.state::<Desktop>(),
                id,
                terminal,
                &conversation_id,
                observer,
                |root, _, session, _| {
                    if root != project || session.cwd != cwd {
                        return Err(Message::new("agent_menu.conversation_changed").into());
                    }
                    agent_launch::Conversation::set_name(
                        root,
                        &cwd,
                        agent,
                        &conversation_id,
                        name.as_deref(),
                        &projects,
                        started,
                        expected_name.as_deref(),
                        |_, _| false,
                    )
                },
            );
        }
        agent_launch::Conversation::set_name(
            &project,
            &cwd,
            agent,
            &conversation_id,
            name.as_deref(),
            &projects,
            started,
            expected_name.as_deref(),
            |exe, current| {
                let Some(terminal) = terminal else {
                    return true;
                };
                if !conversation_recovery::belongs(&project, &cwd, &projects)
                    || conversation_recovery::codex_source(&cwd, &conversation_id).is_none()
                {
                    return false;
                }
                let desktop = app.state::<Desktop>();
                let Ok(workspaces) = desktop.workspaces.lock() else {
                    return false;
                };
                let Some(folder) = workspaces.folders.get(&id) else {
                    return false;
                };
                let Some(shell) = folder.shells.get(&terminal) else {
                    return false;
                };
                folder.path == project
                    && conversation_recovery::belongs(
                        &project,
                        &cwd,
                        &workspaces
                            .folders
                            .values()
                            .map(|w| w.path.clone())
                            .collect::<Vec<_>>(),
                    )
                    && observer
                        .as_ref()
                        .is_some_and(|o| o.id == conversation_id && o.matches(shell, agent))
                    && Some(shell.resume.generation()) == revision
                    && expected_name
                        .as_ref()
                        .is_none_or(|expected| current.unwrap_or("") == expected)
                    && shell.resume.reported(shell.pty.as_ref()).is_some()
                    && shell
                        .resume
                        .candidate(shell.pty.as_ref(), &project)
                        .is_some_and(|r| {
                            r.cwd() == cwd
                                && r.id.as_ref() == Some(&conversation_id)
                                && r.executable() == exe
                        })
            },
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
    cwd: PathBuf,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = workspaces.folder_mut(id)?;
    agent_launch::Conversation::selected(&folder.path, &cwd, agent, &conversation_id)?;
    agent_launch::Conversation::set_pinned(&folder.path, &cwd, agent, &conversation_id, pinned)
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

#[tauri::command(async)]
fn start_terminal(
    window: tauri::Window,
    location: Option<tree::Target>,
    app: AppHandle,
    desktop: State<'_, Desktop>,
    id: u32,
    cols: u16,
    rows: u16,
    output: Channel<TerminalEvent>,
    number: u32,
    codex: Option<codex_resume::Resume>,
    previous: Option<u32>,
    candidate: Option<codex_resume::Candidate>,
    project_agent: Option<ProjectAgentRequest>,
) -> Result<TerminalStart, Text> {
    use agent_launch::{Agent, Conversation};
    let local = project_agent
        .as_ref()
        .filter(|r| r.source.is_some())
        .map(|request| local_selection(&desktop, id, request))
        .transpose()?;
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
    let mut restored = None;
    let mut source_missing = false;
    let mut pending_codex = previous
        .and_then(|id| folder.shells.get(&id))
        .and_then(|shell| shell.pending_codex.clone());
    let (command, running_agent) = if let Some(request) = project_agent {
        if runtime.is_none() {
            return Err(Message::new("agent_menu.start_unavailable").into());
        }
        if let Some(expected) = request.resume.as_deref() {
            let target = request.cwd.as_deref().unwrap_or(&path);
            let mut conversation = if let Some(found) = local {
                accept_local(&path, &paths, &request, runtime.as_ref(), found)?
            } else if request.from_recent {
                Conversation::selected(&path, target, request.kind, expected)?
            } else {
                if runtime
                    .as_ref()
                    .is_some_and(|r| r.latest_failed(&path, request.kind))
                {
                    return Err(Message::new("agent_menu.history_save_failed").into());
                }
                Conversation::latest(&path, request.kind)?
            };
            if conversation.id() != expected || conversation.cwd() != target {
                return Err(Message::new("agent_menu.conversation_changed").into());
            }
            let snapshot = watch::snapshot().map_err(|_| {
                Message::new("agent_menu.conversation_unverified")
                    .with("agent", request.kind.label())
            })?;
            if folder
                .conversation_tab(request.kind, expected, target, runtime.as_ref(), &snapshot)?
                .is_some()
            {
                return Err(Message::new("agent_menu.conversation_opened").into());
            }
            if let Conversation::Codex(codex) = &mut conversation {
                codex.resolve_update(&path, &paths, None)?;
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
                    let next = agent_launch::ClaudeSession::candidate(&paths)?;
                    let accepted = match request.confirmed_install {
                        Some(confirmed) => confirmed == next,
                        None => session.accepts(&next),
                    };
                    if !accepted {
                        return Err(Message::new("agent_menu.conversation_changed").into());
                    }
                    (session.resume_command(&next)?, Some(Agent::Claude))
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
    } else if let Some(mut codex) = codex {
        // Preserve the pending tab across another quit even if the rollout
        // cannot be read. Installing a different binary cannot fix that.
        source_missing = codex.resolve_update(&path, &paths, None).is_err();
        if codex.needs_confirmation(&path) {
            pending_codex = Some(codex);
            (shell_command(&path), None)
        } else {
            let command = codex.command(&path)?;
            if codex.id.is_some() {
                restored = Some(codex);
            }
            (command, Some(Agent::Codex))
        }
    } else {
        let cwd = match location {
            Some(target) if window.label() == "main" => target.cwd(&path, id)?,
            Some(_) => return Err(Message::new("tree.changed").into()),
            None => path.clone(),
        };
        (shell_command(&cwd), None)
    };
    let mut command = command;
    if let Some(runtime) = runtime.as_ref() {
        if let Some(agent) = running_agent {
            command = runtime.track(command, &path, terminal, agent);
        } else {
            runtime.configure_shell(&mut command, &path, terminal);
        }
    }
    let mut shell = spawn_terminal(
        app,
        id,
        terminal,
        command,
        pty_size(cols, rows)?,
        output,
        running_agent,
        number,
    )?;
    shell.resume.restored = restored;
    shell.source_missing = source_missing;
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
        retry: retry && !source_missing,
        source_missing,
    })
}

fn record_codex_resume(
    app: &AppHandle,
    id: u32,
    terminal: u32,
    report: &str,
    output: &terminal_reload::Output,
) {
    let desktop = app.state::<Desktop>();
    let revision = {
        let Ok(mut workspaces) = desktop.workspaces.lock() else {
            return;
        };
        let Ok(folder) = workspaces.folder_mut(id) else {
            return;
        };
        let Some(shell) = folder.shells.get_mut(&terminal) else {
            return;
        };
        let before = shell.resume.generation();
        let revision = shell
            .resume
            .record(report, &folder.path, shell.pty.as_ref());
        if shell.resume.generation() != before {
            // An accepted clear also supersedes an older deferred launcher.
            shell.pending_codex = None;
        }
        let Some(revision) = revision else {
            return;
        };
        revision
    };
    // A fresh rollout may not have flushed its first entry yet. Check only
    // after a new report, never during the periodic process observation.
    let app = app.clone();
    let output = output.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let desktop = app.state::<Desktop>();
        for delay in [0, 350, 1200, 3500, 10000] {
            if delay != 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            match check_codex(&desktop, id, terminal, revision, None) {
                Ok(Some(_)) => {
                    output.send(TerminalEvent::CodexLinked);
                    break;
                }
                Ok(None) => continue,
                Err(_) => break,
            }
        }
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexSelection {
    pid: i32,
    started: String,
    #[serde(default)]
    assign: bool,
    #[serde(skip)]
    recovery: Option<codex_resume::Recovery>,
    cwd: PathBuf,
    conversation_id: String,
    source: Option<codex_history::Source>,
    file_key: Option<String>,
}

#[tauri::command]
async fn recheck_codex(
    app: AppHandle,
    id: u32,
    terminal: u32,
    revision: u64,
    selection: Option<CodexSelection>,
    observer: Option<ObservedChat>,
) -> Result<u32, Text> {
    tauri::async_runtime::spawn_blocking(move || {
        check_observed_codex(
            &app.state::<Desktop>(),
            id,
            terminal,
            revision,
            selection,
            observer.as_ref(),
        )?
        .ok_or_else(|| Message::new("agent_menu.conversation_missing").into())
    })
    .await
    .map_err(message)?
}

#[tauri::command]
async fn recover_codex(
    app: AppHandle,
    id: u32,
    terminal: u32,
    revision: u64,
    pid: i32,
    started: String,
) -> Result<bool, Text> {
    tauri::async_runtime::spawn_blocking(move || {
        recover_from_process(
            &app.state::<Desktop>(),
            id,
            terminal,
            revision,
            pid,
            started,
        )
    })
    .await
    .map_err(message)?
}

fn recover_from_process(
    desktop: &Desktop,
    id: u32,
    terminal: u32,
    revision: u64,
    pid: i32,
    started: String,
) -> Result<bool, Text> {
    let (owner, restored) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let shell = workspaces.shell_mut(id, terminal)?;
        let Some(owner) = shell
            .agent
            .as_ref()
            .filter(|a| {
                a.pid == pid
                    && a.started == started
                    && !a.save.manual_only
                    && a.save.revision == revision
                    && shell.resume.generation() == revision
            })
            .and_then(|a| a.save.assignment_owner.clone())
        else {
            return Ok(false);
        };
        if codex_resume::Owner::foreground(pid, shell.pty.as_ref()).as_ref() != Some(&owner) {
            return Ok(false);
        }
        let restored = shell
            .resume
            .restored
            .as_ref()
            .filter(|_| revision == 0 && shell.submitted.is_none())
            .and_then(|r| r.id.clone());
        (owner, restored)
    };
    // Never wait for the local metadata stores while holding the workspace lock.
    let Some(cwd) = watch::working_directory(pid).and_then(|p| p.canonicalize().ok()) else {
        return Ok(false);
    };
    let Some((conversation_id, proof)) = owner.resumed_thread(&cwd, restored.as_deref()) else {
        return Ok(false);
    };
    let selection = CodexSelection {
        pid,
        started,
        cwd,
        conversation_id,
        source: None,
        file_key: None,
        assign: true,
        recovery: Some(proof),
    };
    Ok(check_codex(desktop, id, terminal, revision, Some(selection))? == Some(terminal))
}

// Reports, verified process recovery and explicit assignments all pass the
// same local source, project and foreground owner checks before persistence.
fn check_codex(
    desktop: &Desktop,
    id: u32,
    terminal: u32,
    revision: u64,
    selection: Option<CodexSelection>,
) -> Result<Option<u32>, Text> {
    check_observed_codex(desktop, id, terminal, revision, selection, None)
}

fn check_observed_codex(
    desktop: &Desktop,
    id: u32,
    terminal: u32,
    revision: u64,
    selection: Option<CodexSelection>,
    observer: Option<&ObservedChat>,
) -> Result<Option<u32>, Text> {
    use agent_launch::{Agent, SaveTime};
    let changed = || Message::new("agent_menu.conversation_changed");
    let unknown = || Message::new("agent_menu.codex_not_current");
    let matches_tab = |shell: &Shell| {
        shell.resume.generation() == revision
            && observer.is_none_or(|o| o.matches(shell, Agent::Codex))
            && selection.as_ref().is_none_or(|s| {
                shell.agent.as_ref().is_some_and(|a| {
                    a.name == "Codex"
                        && a.pid == s.pid
                        && a.started == s.started
                        && codex_resume::Owner::foreground(s.pid, shell.pty.as_ref()).is_some()
                })
            })
    };
    let (root, projects, cwd, key) = {
        let workspaces = desktop.workspaces.lock().map_err(message)?;
        let folder = workspaces.folders.get(&id).ok_or_else(changed)?;
        let shell = folder
            .shells
            .get(&terminal)
            .filter(|s| matches_tab(s))
            .ok_or_else(changed)?;
        let (cwd, key) = if let Some(s) = &selection {
            if !codex_resume::session_id(&s.conversation_id) {
                return Err(unknown().into());
            }
            (s.cwd.clone(), s.conversation_id.clone())
        } else {
            let r = shell
                .resume
                .candidate(shell.pty.as_ref(), &folder.path)
                .ok_or_else(unknown)?;
            (r.cwd().to_owned(), r.id.clone().ok_or_else(unknown)?)
        };
        (
            folder.path.clone(),
            workspaces
                .folders
                .values()
                .map(|f| f.path.clone())
                .collect::<Vec<_>>(),
            cwd,
            key,
        )
    };
    if observer.is_some_and(|o| o.id != key) {
        return Err(changed().into());
    }
    if !conversation_recovery::belongs(&root, &cwd, &projects) {
        return Err(unknown().into());
    }
    let Some(source) = conversation_recovery::codex_source(&cwd, &key) else {
        return Ok(None);
    };
    if selection.as_ref().is_some_and(|s| s.assign && s.recovery.is_none() && s.source.is_none()) {
        return Err(changed().into());
    }
    let source_key = source.stamp().map_err(message)?;
    if let Some(s) = &selection
        && let Some(path) = &s.source
        && (path != &source || s.file_key.as_ref() != Some(&source_key))
    {
        return Err(changed().into());
    }
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let paths = workspaces
        .folders
        .values()
        .map(|f| f.path.clone())
        .collect::<Vec<_>>();
    let folder = workspaces.folder_mut(id)?;
    if folder.path != root
        || projects != paths
        || !folder.shells.get(&terminal).is_some_and(matches_tab)
        || source.stamp().ok().as_ref() != Some(&source_key)
    {
        return Err(changed().into());
    }
    let persist = |shell: &Shell, resume: codex_resume::Resume| -> Result<(), Text> {
        let owner = shell.resume.owner().ok_or_else(changed)?;
        let runtime = desktop.agent_launch.lock().map_err(message)?;
        let marker = runtime
            .as_ref()
            .map(|r| r.failure(&root, Agent::Codex, terminal, owner, &cwd, &key));
        if observer.is_some()
            && marker
                .as_ref()
                .and_then(|p| agent_launch::failure_time(p))
                .is_some()
        {
            return Err(Message::new("agent_menu.history_save_failed").into());
        }
        let time = SaveTime::now();
        let result = agent_launch::remember_codex(&root, resume, time);
        if let Some(marker) = marker {
            agent_launch::mark_save_result(&marker, result.is_err(), time.at);
        }
        result
    };
    // A bare launch relies on the absence of competing tabs. An explicit
    // resume must match the foreground process and the exact thread ID.
    let inferred = selection.as_ref().is_some_and(|s| {
        s.recovery.is_some() && !watch::codex_resume_args(s.pid).is_some_and(|(arg, _)| arg == key)
    });
    for (&other, shell) in &folder.shells {
        if other != terminal && inferred && shell.agent.as_ref().is_some_and(|a| a.name == "Codex")
        {
            return Ok(None);
        }
        if let Some(live) = shell.resume.reported(shell.pty.as_ref())
            && live.cwd() == cwd
            && live.id.as_ref() == Some(&key)
            && live.same_profile()
        {
            if other == terminal {
                // The history file may have disappeared since the tab was linked.
                if agent_launch::Conversation::label(
                    &root,
                    &cwd,
                    Agent::Codex,
                    &key,
                    &Default::default(),
                )
                .is_none()
                {
                    persist(shell, live.clone())?;
                }
                return Ok(Some(other));
            }
            if selection.is_some() {
                return Ok(Some(other));
            }
            return Err(unknown().into());
        }
    }
    let shell = folder.shells.get_mut(&terminal).ok_or_else(changed)?;
    if let Some(s) = selection.as_ref().filter(|s| s.assign) {
        // Only the backend can attest to this foreground process reading
        // a DB-only thread. A picker selection by itself cannot do that.
        if s.recovery != Some(codex_resume::Recovery::History)
            && matches!(source, codex_history::Source::Database { .. })
        {
            return Err(unknown().into());
        }
        let (owner, resume) = shell
            .resume
            .manual_candidate(s.pid, shell.pty.as_ref(), &root, &cwd, &key)
            .ok_or_else(unknown)?;
        if shell
            .agent
            .as_ref()
            .filter(|a| {
                a.save.revision == revision
                    && a.save.can_assign
                    && !(s.recovery.is_some() && a.save.manual_only)
            })
            .and_then(|a| a.save.assignment_owner.as_ref())
            != Some(&owner)
            || matches!(&source, codex_history::Source::File(path)
                if !conversation_recovery::matches_source(path, Agent::Codex, &cwd, &key))
        {
            return Err(changed().into());
        }
        let restored = s.recovery == Some(codex_resume::Recovery::Restored);
        if restored {
            if shell.submitted.is_some()
                || !shell
                    .resume
                    .restored
                    .as_ref()
                    .is_some_and(|r| r.matches_restore(&resume))
                || watch::codex_resume_args(s.pid).is_none_or(|(arg, _)| arg != key)
            {
                return Ok(None);
            }
            agent_launch::Conversation::selected(&root, &cwd, Agent::Codex, &key)?;
        }
        // Keep the validated live identity on write failure so the same
        // foreground owner can retry without another manual selection.
        if !shell
            .resume
            .assign(owner, resume.clone(), revision, s.recovery.is_some())
        {
            return Err(changed().into());
        }
        shell.pending_codex = None;
        // Reattaching an existing saved tab must not reorder project history.
        if !restored {
            persist(shell, resume)?;
        }
        return Ok(Some(terminal));
    }
    let resume = shell
        .resume
        .candidate(shell.pty.as_ref(), &root)
        .filter(|r| r.cwd() == cwd && r.id.as_ref() == Some(&key))
        .ok_or_else(unknown)?
        .clone();
    if !shell.resume.confirm(revision) {
        return Err(changed().into());
    }
    shell.pending_codex = None;
    persist(shell, resume)?;
    Ok(Some(terminal))
}

#[cfg(test)]
#[test]
fn manual_codex_link_requires_the_same_tab_profile_and_local_source() {
    use agent_launch::{Agent, Conversation};
    // Isolate CLI profile and history paths without changing the environment of other tests.
    if std::env::var_os("BURIM_TEST_LINK_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "manual_codex_link_requires_the_same_tab_profile_and_local_source",
            ])
            .env("BURIM_TEST_LINK_CHILD", home.path())
            .env("BURIM_SKILLS_HOME", home.path())
            .env("CODEX_HOME", home.path().join(".codex"))
            .env("HOME", home.path())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    let isolated = PathBuf::from(std::env::var_os("BURIM_TEST_LINK_CHILD").unwrap());
    assert_eq!(
        Some(isolated.as_os_str()),
        std::env::var_os("HOME").as_deref()
    );
    assert_eq!(Repository::skills_home().unwrap(), isolated);
    assert_eq!(
        Some(isolated.join(".codex").as_os_str()),
        std::env::var_os("CODEX_HOME").as_deref()
    );
    let home = isolated.canonicalize().unwrap();
    let root = home.join("Example Project");
    let dir = home.join(".codex/sessions/2026/04/21");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir(&root).unwrap();
    let key = "019b1c60-8fb6-7520-8f49-5a970cebce51";
    let source = dir.join(format!("rollout-sample-{key}.jsonl"));
    let header = serde_json::json!({"type":"session_meta","payload":{"cwd":root,"id":key}});
    std::fs::write(&source, format!("{header}\n")).unwrap();
    let exe = home.join("codex");
    let fixture = home.join("fixture.c");
    std::fs::write(&fixture, "#include <unistd.h>\nint main(void){if(tcsetpgrp(0,getpgrp()))return 1;pause();return 0;}\n").unwrap();
    assert!(
        std::process::Command::new("/usr/bin/cc")
            .arg(fixture)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut command = CommandBuilder::new(&exe);
    command.cwd(&root);
    let mut child = pair.slave.spawn_command(command).unwrap();
    let pid = child.process_id().unwrap() as i32;
    drop(pair.slave);
    let submitted = (0..100).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        codex_resume::Owner::foreground(pid, pair.master.as_ref())
    });
    assert_eq!(
        pair.master.process_group_leader(),
        Some(pid),
        "child {:?}",
        child.try_wait()
    );
    let desktop = Desktop::default();
    let runtime = agent_launch::Runtime::new().unwrap();
    let mut shell = Shell {
        number: 1,
        output: Default::default(),
        source_missing: false,
        submitted,
        agent: None,
        resume: Default::default(),
        pending_codex: None,
        pty: pair.master,
        child,
        input: sync_channel(1).0,
        exit: ShellExit::Agent,
        launched_agent: Some(Agent::Codex),
    };
    let submitted = shell
        .submitted
        .take()
        .expect("no foreground owner for test PTY");
    let (_, blank) = shell.save_observation(1, pid, Agent::Codex, Some(&runtime), &root);
    assert!(blank.empty && !blank.can_assign);
    shell.submitted = Some(submitted);
    let (_, save) = shell.save_observation(1, pid, Agent::Codex, Some(&runtime), &root);
    assert_eq!(watch::working_directory(pid), Some(root.clone()));
    assert_eq!(watch::process_argv(pid).map(|argv| argv.len()), Some(1));
    assert_eq!(watch::codex_profile(pid), Some(home.join(".codex")));
    assert!(save.can_assign, "state={} empty={}", save.state, save.empty);
    shell.agent = Some(TerminalAgent {
        pid,
        started: "test".into(),
        name: "Codex",
        save,
        conversation: None,
        history_modified: None,
    });
    let id = {
        let mut w = desktop.workspaces.lock().unwrap();
        let id = w.register_path(root.clone()).unwrap().id;
        w.folder_mut(id).unwrap().shells.insert(1, shell);
        id
    };
    let choose = |assign, stamp| {
        Some(CodexSelection {
            pid,
            started: "test".into(),
            cwd: root.clone(),
            conversation_id: key.into(),
            source: Some(codex_history::Source::File(source.clone())),
            file_key: Some(stamp),
            assign,
            recovery: None,
        })
    };
    let stamp = conversation_recovery::file_key(&source).unwrap();
    assert!(
        check_codex(&desktop, id, 1, 0, choose(true, stamp.clone()))
            .unwrap()
            .is_none()
    );
    // An unreported bare process is not proof that a DB-only thread is active.
    let profile = home.join(".codex");
    for (file, sql) in [
        ("state_5.sqlite", format!("CREATE TABLE threads(id,cwd,source,archived,history_mode,updated_at_ms,name);
            INSERT INTO threads VALUES('{key}','{}','cli',0,'paginated',1,NULL)",root.display())),
        ("thread_history_1.sqlite",format!("CREATE TABLE thread_turns(thread_id,first_user_item_id);
            INSERT INTO thread_turns VALUES('{key}','a')")),
    ] {
        assert!(std::process::Command::new("/usr/bin/sqlite3")
            .arg(profile.join(file)).arg(sql).status().unwrap().success());
    }
    let db = conversation_recovery::codex_source(&root, key).unwrap();
    let mut selection = choose(true, db.stamp().unwrap()).unwrap();
    selection.source = Some(db);
    assert!(check_codex(&desktop, id, 1, 0, Some(selection)).is_err());
    assert!(Conversation::latest(&root, Agent::Codex).is_err());
    for file in ["state_5.sqlite", "thread_history_1.sqlite"] {
        std::fs::remove_file(profile.join(file)).unwrap();
    }
    std::fs::write(&source, format!("{header}\n{{}}\n")).unwrap();
    assert!(check_codex(&desktop, id, 1, 0, choose(false, stamp.clone())).is_err());
    assert!(check_codex(&desktop, id, 1, 0, choose(true, "stale".into())).is_err());
    assert!(Conversation::latest(&root, Agent::Codex).is_err());
    assert_eq!(
        check_codex(&desktop, id, 1, 0, choose(true, stamp.clone())).unwrap(),
        Some(1)
    );
    assert_eq!(Conversation::latest(&root, Agent::Codex).unwrap().id(), key);
    assert!(check_codex(&desktop, id, 1, 0, choose(true, stamp)).is_err());
    let history = agent_launch::history_path(&root, &root, Agent::Codex).unwrap();
    assert!(history.canonicalize().unwrap().starts_with(&home));
    std::fs::rename(&history, home.join("old.json")).unwrap();
    assert!(Conversation::latest(&root, Agent::Codex).is_err());
    let mut observer = ObservedChat {
        pid,
        started: "stale".into(),
        id: key.into(),
    };
    assert!(check_observed_codex(&desktop, id, 1, 1, None, Some(&observer)).is_err());
    observer.started = "test".into();
    observer.id = "another".into();
    assert!(check_observed_codex(&desktop, id, 1, 1, None, Some(&observer)).is_err());
    assert!(Conversation::latest(&root, Agent::Codex).is_err());
    observer.id = key.into();
    assert_eq!(
        check_observed_codex(&desktop, id, 1, 1, None, Some(&observer)).unwrap(),
        Some(1)
    );
    assert_eq!(Conversation::latest(&root, Agent::Codex).unwrap().id(), key);
    let mut w = desktop.workspaces.lock().unwrap();
    let live = w.shell_mut(id, 1).unwrap();
    let (conversation, save) = live.save_observation(1, pid, Agent::Codex, Some(&runtime), &root);
    assert!(save.manual);
    assert_eq!(conversation.unwrap().2, key);
    assert_eq!(
        live.resume
            .current(live.pty.as_ref(), &root)
            .unwrap()
            .id
            .as_deref(),
        Some(key)
    );
    // Reproduce a restored bare terminal with an existing Burim history file,
    // a matching Codex name, and no OSC report. Replaying the tab must work
    // without choosing a row from the picker.
    live.resume = Default::default();
    drop(w);
    let profile = home.join(".codex");
    let db = |file: &str, sql: String| {
        assert!(
            std::process::Command::new("/usr/bin/sqlite3")
                .args(["-batch", "-init", "/dev/null"])
                .arg(profile.join(file))
                .arg(sql)
                .status()
                .unwrap()
                .success()
        );
    };
    let retry = || recover_from_process(&desktop, id, 1, 0, pid, "test".into()).unwrap();
    assert!(!retry());
    let now = chrono::Utc::now().timestamp_millis();
    db(
        "state_5.sqlite",
        format!(
            "CREATE TABLE threads(id TEXT,cwd TEXT,archived INT,updated_at_ms INT);
         INSERT INTO threads VALUES('{key}','{}',0,{now});",
            root.display()
        ),
    );
    let event = |process: i32, sec: i64, thread: &str| {
        format!(
            "INSERT INTO logs VALUES({sec},999999999,'pid:{process}:{key}','codex_tui::app::history_pagination','{thread}');"
        )
    };
    db(
        "logs_2.sqlite",
        format!(
            "CREATE TABLE logs(ts INT,ts_nanos INT,process_uuid TEXT,target TEXT,thread_id TEXT); {} {}",
            event(pid + 1, now / 1000, key),
            event(pid, now / 1000 - 60, key)
        ),
    );
    assert!(!retry(), "another PID or prior process lifetime");
    db("logs_2.sqlite", event(pid, now / 1000, key));
    db(
        "state_5.sqlite",
        format!(
            "INSERT INTO threads VALUES('other','{}',0,{now});",
            root.display()
        ),
    );
    assert!(!retry(), "ambiguous active conversations");
    db(
        "state_5.sqlite",
        "UPDATE threads SET archived=1 WHERE id='other';".into(),
    );
    std::fs::write(
        profile.join("session_index.jsonl"),
        format!("{{\"id\":\"{key}\",\"thread_name\":\"Recovered chat\"}}\n"),
    )
    .unwrap();
    assert!(!recover_from_process(&desktop, id, 1, 0, pid, "stale".into()).unwrap());
    assert!(retry());
    let mut w = desktop.workspaces.lock().unwrap();
    let live = w.shell_mut(id, 1).unwrap();
    let (conversation, save) = live.save_observation(1, pid, Agent::Codex, Some(&runtime), &root);
    assert!(save.recovered && !save.manual);
    let agent = live.agent.as_mut().unwrap();
    agent.conversation = conversation;
    agent.save = save;
    assert_eq!(layout_presets::confirmed_id(live, &runtime, &root).as_deref(), Some(key));
    // Reload preserves the foreground owner and confirmed conversation, even
    // when the terminal was not part of a previous on-disk session.
    let attach = |w: &mut Workspaces, folder, tab| {
        w.attach_output(folder, tab, PtySize::default(), Channel::new(|_| Ok(())))
    };
    assert!(attach(&mut w, id + 1, 1).is_err());
    assert!(attach(&mut w, id, 99).is_err());
    for _ in 0..2 {
        let tabs = serde_json::to_value(w.reload_tabs().unwrap()).unwrap();
        assert_eq!(tabs, serde_json::json!([{"path":root,"tabs":[{"terminal":1,"number":1}]}]));
        assert_eq!(attach(&mut w, id, 1).unwrap().terminal, 1);
        let live = w.shell_mut(id, 1).unwrap();
        assert_eq!(live.child.process_id(), Some(pid as u32));
        assert_eq!(
            live.current_conversation(1, Agent::Codex, Some(&runtime)),
            Some((root.clone(), key.into()))
        );
    }
    let mut session: workspace_session::Session = serde_json::from_value(serde_json::json!({
        "version":1, "selected":root, "workspaces":[{"path":root,"active":0,
            "tabs":[{"kind":"terminal","number":1,"terminal":1}]}]
    }))
    .unwrap();
    session.capture_codex(&w);
    let saved = serde_json::to_value(session).unwrap();
    assert_eq!(saved["workspaces"][0]["tabs"][0]["codex"]["id"], key);
    let restore = |name: &str, extra: bool| {
        let mut data = saved.clone();
        let tabs = data["workspaces"][0]["tabs"].as_array_mut().unwrap();
        tabs[0]["codex"]["id"] = serde_json::Value::Null;
        tabs[0]["codexDraft"] = serde_json::json!(name);
        if extra {
            tabs.push(serde_json::json!({"kind":"terminal","number":2}));
        }
        let mut session: workspace_session::Session = serde_json::from_value(data).unwrap();
        session.reconcile_named_tabs();
        serde_json::to_value(session).unwrap()["workspaces"][0]["tabs"][0]["codex"]["id"].clone()
    };
    assert!(restore("Different", false).is_null());
    assert!(restore("Recovered chat", true).is_null());
    assert_eq!(restore("Recovered chat", false), key);
    drop(w);
    let activity = serde_json::to_value(activity_for_display(&desktop).unwrap()).unwrap();
    let terminal = &activity["terminals"]["1"];
    assert_eq!(terminal["save"]["state"], "saved");
    assert_eq!(terminal["conversation"]["name"], "Recovered chat");
    assert_eq!(terminal["conversation"]["id"], key);

    // On restart the same tab now runs 'codex resume ID'. It may read its
    // history without writing any new messages or changing updated_at_ms.
    let resumed: codex_resume::Resume =
        serde_json::from_value(saved["workspaces"][0]["tabs"][0]["codex"].clone()).unwrap();
    let launch = |terminal, thread: &str| {
        let mut request = resumed.clone();
        request.id = Some(thread.into());
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let child = pair
            .slave
            .spawn_command(request.command(&root).unwrap())
            .unwrap();
        drop(pair.slave);
        let pid = child.process_id().unwrap() as i32;
        let mut next = Shell {
            number: 2,
            output: Default::default(),
            source_missing: false,
            submitted: None,
            agent: None,
            resume: Default::default(),
            pending_codex: None,
            pty: pair.master,
            child,
            input: sync_channel(1).0,
            exit: ShellExit::Agent,
            launched_agent: Some(Agent::Codex),
        };
        let save = (0..100)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                let (_, save) =
                    next.save_observation(terminal, pid, Agent::Codex, Some(&runtime), &root);
                save.can_assign.then_some(save)
            })
            .expect("resume invocation recognized");
        assert!(next.resume.current(next.pty.as_ref(), &root).is_none());
        next.agent = Some(TerminalAgent {
            pid,
            started: "restart".into(),
            name: "Codex",
            save,
            conversation: None,
            history_modified: None,
        });
        desktop
            .workspaces
            .lock()
            .unwrap()
            .folder_mut(id)
            .unwrap()
            .shells
            .insert(terminal, next);
        pid
    };
    let pid = launch(1, key);
    assert!(!recover_from_process(&desktop, id, 1, 0, pid, "restart".into()).unwrap());
    db(
        "logs_2.sqlite",
        event(pid, chrono::Utc::now().timestamp(), key),
    );
    let other = "019b1c60-8fb6-7520-8f49-5a970cebce52";
    let retry = || recover_from_process(&desktop, id, 1, 0, pid, "restart".into()).unwrap();
    db(
        "state_5.sqlite",
        format!(
            "UPDATE threads SET archived=1 WHERE id='{key}';
         INSERT INTO threads VALUES('{other}','{}',0,{now});",
            root.display()
        ),
    );
    assert!(!retry(), "archived target");
    db(
        "state_5.sqlite",
        format!("UPDATE threads SET archived=0 WHERE id='{key}';"),
    );
    db(
        "logs_2.sqlite",
        event(pid, chrono::Utc::now().timestamp(), other),
    );
    assert!(!retry(), "mixed history reads from the same process");
    db(
        "logs_2.sqlite",
        format!("DELETE FROM logs WHERE thread_id='{other}';"),
    );
    let second = launch(2, other);
    let other_source = dir.join(format!("rollout-sample-{other}.jsonl"));
    std::fs::write(
        &other_source,
        format!("{header}\n{{}}\n").replace(key, other),
    )
    .unwrap();
    db(
        "logs_2.sqlite",
        event(second, chrono::Utc::now().timestamp(), other),
    );
    assert!(retry(), "a simultaneous resume of Y should not block X");
    assert!(!retry(), "a stale recovery must not be applied twice");
    // A shared daemon may leave no per-TUI history log on a workspace restore.
    let restarted = launch(1, key);
    let restore_tab =
        || recover_from_process(&desktop, id, 1, 0, restarted, "restart".into()).unwrap();
    {
        let mut w = desktop.workspaces.lock().unwrap();
        let shell = w.shell_mut(id, 1).unwrap();
        shell.resume.restored = Some(resumed);
        shell.submitted = codex_resume::Owner::foreground(restarted, shell.pty.as_ref());
    }
    assert!(
        !restore_tab(),
        "a submitted command invalidates launch evidence"
    );
    desktop
        .workspaces
        .lock()
        .unwrap()
        .shell_mut(id, 1)
        .unwrap()
        .submitted = None;
    db(
        "logs_2.sqlite",
        event(restarted, chrono::Utc::now().timestamp(), other),
    );
    assert!(
        !restore_tab(),
        "a conflicting read overrides launch evidence"
    );
    db(
        "logs_2.sqlite",
        format!("DELETE FROM logs WHERE process_uuid GLOB 'pid:{restarted}:*'"),
    );
    let before = std::fs::read(&history).unwrap();
    assert!(restore_tab(), "exact saved restore without pagination logs");
    assert_eq!(std::fs::read(&history).unwrap(), before);
    assert!(!restore_tab(), "only one attachment per restored terminal");
    *desktop.agent_launch.lock().unwrap() = Some(runtime);
    let lock = history.with_extension("lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    assert!(recover_from_process(&desktop, id, 2, 0, second, "restart".into()).is_err());
    assert_eq!(Conversation::latest(&root, Agent::Codex).unwrap().id(), key);
    let status = || {
        let mut w = desktop.workspaces.lock().unwrap();
        let shell = w.shell_mut(id, 2).unwrap();
        let runtime = desktop.agent_launch.lock().unwrap();
        let (target, save) =
            shell.save_observation(2, second, Agent::Codex, runtime.as_ref(), &root);
        assert_eq!(target.unwrap().2, other);
        save
    };
    let failed = status();
    assert_eq!(failed.state, "failed");
    assert!(failed.retry.is_some());
    std::fs::remove_dir(&lock).unwrap();
    assert_eq!(
        check_codex(&desktop, id, 2, failed.revision, None).unwrap(),
        Some(2)
    );
    assert!(status().failed_at.is_none());
    assert_eq!(
        Conversation::latest(&root, Agent::Codex).unwrap().id(),
        other
    );
    let mut session: workspace_session::Session = serde_json::from_value(serde_json::json!({
        "version":1,"selected":root,"workspaces":[{"path":root,"active":0,
        "tabs":[{"kind":"terminal","number":1,"terminal":1},
                {"kind":"terminal","number":2,"terminal":2}]}]
    }))
    .unwrap();
    session.capture_codex(&desktop.workspaces.lock().unwrap());
    let tabs = &serde_json::to_value(session).unwrap()["workspaces"][0]["tabs"];
    assert_eq!(tabs[0]["codex"]["id"], key);
    assert_eq!(tabs[1]["codex"]["id"], other);
    // Clear and re-register one of two live PTYs. A historical label is
    // never evidence for a name write, selection, or workspace restore.
    let capture = || {
        let mut session: workspace_session::Session = serde_json::from_value(serde_json::json!({
            "version":1,"selected":root,"workspaces":[{"path":root,"active":0,
            "tabs":[{"kind":"terminal","number":1,"terminal":1},
                    {"kind":"terminal","number":2,"terminal":2}]}]
        }))
        .unwrap();
        session.capture_codex(&desktop.workspaces.lock().unwrap());
        serde_json::to_value(session).unwrap()["workspaces"][0]["tabs"].clone()
    };
    let signal = |args| {
        let mut w = desktop.workspaces.lock().unwrap();
        let shell = w.shell_mut(id, 2).unwrap();
        let report = shell.resume.fixture_report(second, args);
        shell.resume.record(&report, &root, shell.pty.as_ref())
    };
    let before = status().revision;
    assert_eq!(signal(None), None);
    {
        let mut w = desktop.workspaces.lock().unwrap();
        let shell = w.shell_mut(id, 2).unwrap();
        let runtime = desktop.agent_launch.lock().unwrap();
        let (target, save) =
            shell.save_observation(2, second, Agent::Codex, runtime.as_ref(), &root);
        assert!(target.is_none() && save.id.is_none() && !save.can_assign);
        assert_eq!(save.previous_revision, Some(before));
        assert_eq!(save.state, "checking");
        assert!(
            shell
                .current_conversation(2, Agent::Codex, runtime.as_ref())
                .is_none()
        );
    }
    assert!(check_codex(&desktop, id, 2, before, None).is_err());
    let cleared = capture();
    assert_eq!(cleared[0]["codex"]["id"], key);
    assert!(cleared[1]["codex"].is_null());
    assert_eq!(
        Conversation::latest(&root, Agent::Codex).unwrap().id(),
        other
    );
    let next = signal(Some((&exe, other))).unwrap();
    assert!(capture()[1]["codex"].is_null());
    assert_eq!(check_codex(&desktop, id, 2, next, None).unwrap(), Some(2));
    assert_eq!(capture()[1]["codex"]["id"], other);
    // Clear without a subsequent registration. A stale picker and even a
    // matching history read may not silently restore the revoked link.
    let choose_other = || {
        Some(CodexSelection {
            pid: second,
            started: "restart".into(),
            cwd: root.clone(),
            conversation_id: other.into(),
            source: Some(codex_history::Source::File(other_source.clone())),
            file_key: Some(conversation_recovery::file_key(&other_source).unwrap()),
            assign: true,
            recovery: None,
        })
    };
    signal(None);
    assert!(check_codex(&desktop, id, 2, next, choose_other()).is_err());
    std::thread::sleep(std::time::Duration::from_millis(2010));
    let refresh_choice = || {
        let mut w = desktop.workspaces.lock().unwrap();
        let shell = w.shell_mut(id, 2).unwrap();
        let runtime = desktop.agent_launch.lock().unwrap();
        let (target, save) =
            shell.save_observation(2, second, Agent::Codex, runtime.as_ref(), &root);
        assert!(target.is_none() && save.id.is_none());
        shell.agent.as_mut().unwrap().save = save.clone();
        save
    };
    let choice = refresh_choice();
    assert_eq!(choice.state, "last");
    assert!(
        choice.can_assign,
        "cannot choose a fresh source after clear"
    );
    let revision = choice.revision;
    assert!(choice.manual_only);
    // A saved row without the original file identity cannot authorize a
    // fresh assignment. Replacing a rollout must invalidate the open row.
    let mut unstamped = choose_other().unwrap();
    unstamped.source = None;
    unstamped.file_key = None;
    assert!(check_codex(&desktop, id, 2, revision, Some(unstamped)).is_err());
    let stale = choose_other();
    let moved = home.join("original.jsonl");
    std::fs::rename(&other_source, &moved).unwrap();
    std::fs::copy(&moved, &other_source).unwrap();
    assert!(check_codex(&desktop, id, 2, revision, stale).is_err());
    assert!(!recover_from_process(&desktop, id, 2, revision, second, "restart".into()).unwrap());
    assert!(capture()[1]["codex"].is_null());
    // Lose the previous display as well: a different registration never
    // reached confirmation before the next clear.
    signal(Some((&exe, key)));
    signal(None);
    assert!(check_codex(&desktop, id, 2, revision, choose_other()).is_err());
    let choice = refresh_choice();
    assert!(choice.can_assign && choice.manual_only && choice.previous_revision.is_none());
    let revision = choice.revision;
    assert!(!recover_from_process(&desktop, id, 2, revision, second, "restart".into()).unwrap());
    assert_eq!(
        check_codex(&desktop, id, 2, revision, choose_other()).unwrap(),
        Some(2)
    );
    assert!(status().manual);
    assert_eq!(capture()[1]["codex"]["id"], other);
    assert!(check_codex(&desktop, id, 2, revision, choose_other()).is_err());
    assert_eq!(
        Conversation::recent(&root, &Default::default())
            .entries
            .len(),
        2
    );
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
    let shell = workspaces.shell_mut(id, terminal)?;
    // Only remember the foreground execution that received a submit key.
    let submitted = data
        .contains(['\r', '\n'])
        .then(|| {
            let group = shell.pty.process_group_leader()?;
            codex_resume::Owner::foreground(group, shell.pty.as_ref())
        })
        .flatten();
    shell.input.try_send(data).map_err(message)?;
    if submitted.is_some() {
        shell.submitted = submitted;
    }
    Ok(())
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
        if let Some(space) = state.folders.get(&id) {
            desktop.recovery.lock().map_err(message)?.finish(space.editor.keys().copied())?;
        }
        (state.folders.remove(&id), state.skill_windows.remove(&id))
    };
    if let Some(window) = label.and_then(|name| app.get_webview_window(&name)) {
        let _ = window.destroy();
    }
    desktop.languages.close(Some(id));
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
            let editors = workspaces.folders.values().flat_map(|space| space.editor.keys().copied());
            desktop.recovery.lock().map_err(message)?.finish(editors)?;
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
                id @ (language::SELECT_ALL_ID | language::UNDO_ID | language::REDO_ID) => {
                    if let Some(window) = app
                        .webview_windows()
                        .into_values()
                        .find(|window| window.is_focused().unwrap_or(false))
                    {
                        let _ = app.emit_to(window.label(), id, ());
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
            about::about_info,
            about::about_open_link,
            update::update_check,
            update::update_open_release,
            notifications::publish_agent_notifications,
            usage::refresh_agent_usage,
            notifications::agent_notification_permission,
            notifications::notification_clicks,
            notifications::restore_notification_window,
            external_activity,
            recent_folders,
            forget_recent_folder,
            register_folder,
            restore_folder,
            workspace_session::load_workspace_session,
            layout_presets::layout_presets,
            terminal_reload::live_workspace_tabs,
            terminal_reload::attach_terminal,
            workspace_session::retire_kept_draft,
            recovery::checkpoint_editor,
            recovery::load_recovery,
            recovery::attach_recovery,
            recovery::discard_recovery,
            start_terminal,
            project_conversation,
            recent_project_conversations,
            find_missing_conversations,
            retry_conversation_save,
            set_recent_conversation_name,
            set_recent_conversation_pinned,
            codex_retry_candidate,
            recheck_codex,
            recheck_claude,
            recover_codex,
            close_terminal,
            write_terminal,
            copy_terminal_selection,
            terminal_paste_text,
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
            tree::tree_target,
            tree::tree_location,
            tree::terminal_hostname,
            terminal_file::open_terminal_file,
            tree::reveal_terminal_file,
            tree::tree_create,
            tree::tree_move,
            tree::tree_copy,
            tree::tree_trash,
            editor_quick_open::editor_quick_open_paths,
            editor_quick_open::inspect_workspace_file,
            git_review::git_review,
            git_review::work_review::work_interval,
            editor_search::editor_search,
            editor_search::replace::editor_replace_preview,
            editor_search::replace::editor_replace_detail,
            editor_search::replace::editor_replace_file,
            editor_search::editor_cancel_search,
            editor_search::editor_check_search_result,
            file_events::watch_workspace_files,
            editor::editor_preview_image,
            editor::editor_preview_css,
            editor::editor_open_html,
            editor::editor_pdf_page,
            editor::editor_preview_open_web,
            language_server::language_start,
            language_server::language_send,
            language_server::language_stop,
            language_server::language_target,
            editor::editor_open,
            editor::editor_disk,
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
                app.state::<Desktop>().languages.close(None);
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
