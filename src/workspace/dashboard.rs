use super::{Update, Workspace, editor};
use crate::skills::{Repository, profiles::Profile};
mod plugins_ui;
mod skills_ui;
mod view;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use skills_ui::SkillAction;
use std::ffi::OsString;
use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;
pub(super) use view::Sidebar;

pub(super) fn run(
    w: &mut Workspace,
    inbox: &Receiver<Update>,
    paths: &[OsString],
) -> Result<(), String> {
    let mut screen = editor::Screen::enter().map_err(|e| e.to_string())?;
    let mut ui = Dashboard::default();
    match crate::plugins::Plugins::open() {
        Ok(p) => ui.plugins = Some(p),
        Err(e) => ui.notice = format!("Plugin settings: {e}"),
    }
    match Repository::skills_home().and_then(|home| Profile::last_used(&home)) {
        Ok(profile) => ui.profile = profile,
        Err(e) => ui.notice = format!("Profile settings: {e}"),
    }
    for path in paths {
        if let Err(error) = ui.open(w, Path::new(path)) {
            ui.notice = error;
        }
    }
    w.folder = ui.opened.first().copied();
    ui.run(w, inbox, &mut screen.0).map_err(|e| e.to_string())
}

#[derive(Default)]
struct Dashboard {
    profile: Profile,
    plugins: Option<crate::plugins::Plugins>,
    opened: Vec<usize>,
    library: Option<crate::skills::Repository>,
    import_source: Option<crate::skills::ImportSource>,
    return_to_skills: Option<SkillScreen>,
    notice: String,
    prompt: Option<Prompt>,
    picker: Option<Picker>,
    history_offset: usize,
    detail_row: usize,
    confirm: Option<(CloseTarget, usize)>,
}

#[derive(Clone, Copy)]
enum CloseTarget {
    Folder(usize),
    App,
}

impl CloseTarget {
    fn includes(self, folder: usize) -> bool {
        match self {
            Self::Folder(id) => id == folder,
            Self::App => true,
        }
    }

    fn sessions(self, w: &Workspace) -> impl Iterator<Item = (usize, &super::Session)> {
        w.sessions
            .iter()
            .enumerate()
            .filter(move |(_, s)| self.includes(s.folder) && s.worker.is_some())
    }
}

struct SkillScreen {
    picker: Option<Picker>,
    prompt: Option<Prompt>,
    folder: Option<usize>,
    session: Option<usize>,
}

struct Prompt {
    purpose: Purpose,
    value: String,
}

enum Purpose {
    PluginFolder,
    Open,
    Repository,
    Skill(skills_ui::Ask),
    Message(usize),
    Answer(usize),
}

struct Picker {
    title: String,
    items: Vec<(String, Choice)>,
    selected: usize,
}

impl Picker {
    fn recent_path(&self) -> Option<&Path> {
        match self.items.get(self.selected) {
            Some((_, Choice::Recent(path))) => Some(path),
            _ => None,
        }
    }
}

const PENDING_REQUESTS: &str = "Pending requests";
enum Choice {
    OpenByPath,
    Recent(PathBuf),
    Profile(Profile),
    Plugin(plugins_ui::Action),
    Alert(usize),
    File(PathBuf),
    Skill(SkillAction),
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Node {
    Folder(usize),
    Session(usize),
}

fn tree(ui: &Dashboard, w: &Workspace) -> Vec<(Node, String)> {
    let mut rows = Vec::new();
    for &folder in &ui.opened {
        let waiting = w
            .alerts
            .iter()
            .filter(|a| a.pending && w.sessions[a.session].folder == folder)
            .count();
        let path = &w.folders[folder];
        let name = path
            .ancestors()
            .skip(1)
            .filter_map(|parent| path.strip_prefix(parent).ok())
            .find(|suffix| {
                !ui.opened
                    .iter()
                    .any(|&other| other != folder && w.folders[other].ends_with(suffix))
            })
            .unwrap_or(path)
            .display();
        rows.push((
            Node::Folder(folder),
            format!("{name}{}", super::waiting_label(waiting)),
        ));
        for (id, session) in w
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.retired && s.folder == folder)
        {
            let waiting = w
                .alerts
                .iter()
                .filter(|a| a.pending && a.session == id)
                .count();
            rows.push((
                Node::Session(id),
                format!(
                    "  #{} {}{}",
                    id + 1,
                    session.status,
                    super::waiting_label(waiting)
                ),
            ));
        }
    }
    rows
}

fn selection(w: &Workspace) -> Option<Node> {
    w.selected.map(Node::Session).or(w.folder.map(Node::Folder))
}

impl Purpose {
    fn label(&self, w: &Workspace) -> String {
        match self {
            Self::Skill(input) => input.label().into(),
            Self::Repository => "Main repository path".into(),
            Self::PluginFolder => "Local plugin folder".into(),
            Self::Open => "Folder path".into(),
            Self::Message(id) => format!("Message to #{}", id + 1),
            Self::Answer(id) => format!("Answer to #{}", w.alerts[*id].session + 1),
        }
    }
}

impl Dashboard {
    fn open_prompt(&mut self) {
        self.prompt = Some(Prompt {
            purpose: Purpose::Open,
            value: String::new(),
        });
    }

    fn recent_folders(&mut self) -> Result<(), String> {
        let paths = self.profile.recent_folders(&Repository::skills_home()?)?;
        self.show_recent_folders(paths, 0);
        Ok(())
    }

    fn show_recent_folders(&mut self, paths: Vec<PathBuf>, selected: usize) {
        let mut title = format!("Recent folders · {}", self.profile.label());
        let mut items: Vec<_> = paths
            .into_iter()
            .map(|path| (path.display().to_string(), Choice::Recent(path)))
            .collect();
        if items.is_empty() {
            title.push_str(" · No recent folders");
            items.push(("Open workspace by path".into(), Choice::OpenByPath));
        }
        self.picker = Some(Picker {
            title,
            selected: selected.min(items.len() - 1),
            items,
        });
    }

    fn open(&mut self, w: &mut Workspace, path: &Path) -> Result<(), String> {
        let path = crate::project_directory(path)?;
        let id = w.register_folder(path);
        if !self.opened.contains(&id) {
            self.opened.push(id);
        }
        w.select_folder(id);
        let saved = Repository::skills_home().and_then(|home| {
            self.profile
                .remember_folder(&home, &w.folders[id])
                .map_err(|e| e.to_string())
        });
        if let Err(error) = saved {
            self.notice = format!("Opened workspace. Cannot save recent folders: {error}");
        }
        Ok(())
    }

    fn close_folder(&mut self, w: &mut Workspace, id: usize) {
        self.opened.retain(|folder| *folder != id);
        if let Some(id) = self.opened.first() {
            w.select_folder(*id);
        } else {
            w.folder = None;
            w.selected = None;
            w.selected_alert = None;
        }
    }

    fn request_close(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
        target: CloseTarget,
    ) -> Result<bool, String> {
        if target.sessions(w).next().is_some() {
            self.confirm = Some((target, 0));
            return Ok(false);
        }
        self.commit_close(w, inbox, out, target)
    }

    fn commit_close(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
        target: CloseTarget,
    ) -> Result<bool, String> {
        if let Some(editor) = &w.editor
            && (matches!(target, CloseTarget::App)
                || editor.folder.is_some_and(|folder| target.includes(folder)))
        {
            if editor.dirty() {
                let exit = match target {
                    CloseTarget::App => editor::Exit::QuitApp,
                    CloseTarget::Folder(_) => editor::Exit::CloseWorkspace,
                };
                if !self.edit(w, inbox, out, Some(exit))? {
                    return Ok(false);
                }
            } else {
                w.editor = None;
            }
        }
        match target {
            CloseTarget::App => Ok(true),
            CloseTarget::Folder(folder) => {
                for (_, session) in target.sessions(w) {
                    let _ = session.input.send(super::Event::InputClosed);
                }
                for session in w
                    .sessions
                    .iter_mut()
                    .filter(|s| s.folder == folder && !s.retired)
                {
                    if let Some(worker) = session.worker.take() {
                        let _ = worker.join();
                    }
                    session.retired = true;
                    session.transcript = Vec::new();
                    session.partial = String::new();
                }
                for alert in &mut w.alerts {
                    if w.sessions[alert.session].folder == folder {
                        alert.pending = false;
                    }
                }
                self.close_folder(w, folder);
                Ok(false)
            }
        }
    }

    fn navigate(&mut self, w: &mut Workspace, down: bool) {
        let rows = tree(self, w);
        let Some(index) = rows
            .iter()
            .position(|(node, _)| Some(*node) == selection(w))
        else {
            return;
        };
        let next = if down {
            (index + 1).min(rows.len() - 1)
        } else {
            index.saturating_sub(1)
        };
        match rows[next].0 {
            Node::Folder(id) => w.select_folder(id),
            Node::Session(id) => w.select_session(id),
        }
        self.history_offset = 0;
    }

    fn files(&mut self, w: &Workspace, directory: &Path) -> Result<(), String> {
        let folder = w.folder.ok_or("Open a workspace first.")?;
        let root = &w.folders[folder];
        let mut items = Vec::new();
        if let Some(parent) = directory.parent() {
            items.push(("../".into(), Choice::File(parent.into())));
        }
        for entry in editor::files(root, directory).map_err(|e| e.to_string())? {
            let mut name = entry.file_name().unwrap().to_string_lossy().into_owned();
            if root.join(&entry).is_dir() {
                name.push('/');
            }
            items.push((name, Choice::File(entry)));
        }
        self.picker = Some(Picker {
            title: format!("Project files · {}", root.join(directory).display()),
            items,
            selected: 0,
        });
        Ok(())
    }

    fn edit(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
        closing: Option<editor::Exit>,
    ) -> Result<bool, String> {
        let mut editor = w.editor.take().ok_or("Open a file first.")?;
        if let Some(folder) = editor.folder {
            w.folder = Some(folder);
            w.selected = editor.session;
        }
        let outcome = editor.run_on(out, closing, || {
            for update in inbox.try_iter().take(256) {
                w.background(update);
            }
            self.tick_plugins(w);
            let count = w.alerts.iter().filter(|a| a.pending).count();
            let alerts = if count > 0 {
                format!("{count} pending · Ctrl+G")
            } else {
                String::new()
            };
            (alerts, Some(Sidebar::new(self, w)))
        });
        match outcome {
            Ok(editor::Exit::Suspend) => {
                w.editor = Some(editor);
                self.notice = "File suspended · E Resume file".into();
            }
            Ok(editor::Exit::Close) => {
                self.notice = "File closed.".into();
            }
            Ok(editor::Exit::Quit | editor::Exit::CloseWorkspace | editor::Exit::QuitApp) => {
                return Ok(true);
            }
            Err(e) => {
                w.editor = Some(editor);
                return Err(e.to_string());
            }
        }
        Ok(false)
    }

    fn skills_visible(&self) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|p| p.items.iter().any(|(_, a)| matches!(a, Choice::Skill(_))))
            || self
                .prompt
                .as_ref()
                .is_some_and(|p| matches!(p.purpose, Purpose::Skill(_)))
    }
    fn restore_skills(&mut self, w: &mut Workspace) {
        if let Some(screen) = self.return_to_skills.take() {
            self.picker = screen.picker;
            self.prompt = screen.prompt;
            w.folder = screen.folder;
            w.selected = screen.session;
        }
    }
    fn alerts(&mut self, w: &Workspace) {
        self.picker = Some(Picker {
            title: PENDING_REQUESTS.into(),
            items: Vec::new(),
            selected: 0,
        });
        self.append_alerts(w);
    }
    fn append_alerts(&mut self, w: &Workspace) {
        let Some(picker) = self.picker.as_mut().filter(|p| p.title == PENDING_REQUESTS) else {
            return;
        };
        let start = match picker.items.last() {
            Some((_, Choice::Alert(id))) => id + 1,
            _ => 0,
        };
        picker.items.extend(
            w.alerts
                .iter()
                .enumerate()
                .skip(start)
                .filter(|(_, a)| a.pending)
                .map(|(id, a)| {
                    let folder = w.sessions[a.session].folder;
                    (
                        format!(
                            "#{} {} · {}",
                            a.session + 1,
                            a.request.kind,
                            w.folder_label(folder)
                        ),
                        Choice::Alert(id),
                    )
                }),
        );
    }
    fn key(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
        key: KeyEvent,
    ) -> Result<bool, String> {
        if let Some((target, row)) = self.confirm {
            match key.code {
                KeyCode::Char('y') => {
                    self.confirm = None;
                    return self.commit_close(w, inbox, out, target);
                }
                KeyCode::Esc | KeyCode::Char('n') => {
                    self.confirm = None;
                    self.notice = "Cancelled.".into();
                }
                KeyCode::Down => {
                    self.confirm = Some((
                        target,
                        (row + 1).min(target.sessions(w).count().saturating_sub(1)),
                    ))
                }
                KeyCode::Up => self.confirm = Some((target, row.saturating_sub(1))),
                _ => {}
            }
            return Ok(false);
        }
        if key.code == KeyCode::F(2) && self.skills_visible() && w.alerts.iter().any(|a| a.pending)
        {
            self.return_to_skills = Some(SkillScreen {
                picker: self.picker.take(),
                prompt: self.prompt.take(),
                folder: w.folder,
                session: w.selected,
            });
            self.alerts(w);
            return Ok(false);
        }
        if let Some(picker) = &mut self.picker {
            match key.code {
                KeyCode::Esc => {
                    self.picker = None;
                    self.restore_skills(w)
                }
                KeyCode::Down => {
                    picker.selected =
                        (picker.selected + 1).min(picker.items.len().saturating_sub(1))
                }
                KeyCode::Up => picker.selected = picker.selected.saturating_sub(1),
                KeyCode::Char('d') => {
                    if let Some(path) = picker.recent_path() {
                        let paths = self
                            .profile
                            .forget_folder(&Repository::skills_home()?, path)
                            .map_err(|e| format!("Cannot forget recent folder: {e}"))?;
                        let selected = picker.selected;
                        self.show_recent_folders(paths, selected);
                        self.notice.clear();
                    }
                }
                KeyCode::Enter => {
                    let mut picker = self.picker.take().expect("active picker");
                    if !picker.items.is_empty() {
                        match picker.items.swap_remove(picker.selected).1 {
                            Choice::OpenByPath => self.open_prompt(),
                            Choice::Recent(path) => self.open(w, &path)?,
                            Choice::Profile(profile) => {
                                profile
                                    .select(&Repository::skills_home()?)
                                    .map_err(|e| format!("Cannot save profile: {e}"))?;
                                self.profile = profile;
                                self.library = None;
                                self.import_source = None;
                                if let Err(e) = self.refresh_plugins() {
                                    // A failed reload must also discard the previous profile's jobs.
                                    self.plugins = None;
                                    self.notice = format!("Plugin settings: {e}");
                                }
                            }
                            Choice::Plugin(action) => {
                                self.plugin_action(action).map_err(|e| e.to_string())?
                            }
                            Choice::Skill(action) => self.skill_action(w, inbox, out, action)?,
                            Choice::File(path) => {
                                let folder = w.folder.ok_or("Select a workspace first.")?;
                                let root = &w.folders[folder];
                                if root.join(&path).is_dir() {
                                    self.files(w, &path)?;
                                } else {
                                    w.editor = Some(
                                        editor::Editor::open(folder, root, &path, w.selected)
                                            .map_err(|e| format!("Open {}. {e}", path.display()))?,
                                    );
                                    self.edit(w, inbox, out, None)?;
                                }
                            }
                            Choice::Alert(id) => {
                                let alert = &w.alerts[id];
                                if !alert.pending {
                                    self.restore_skills(w);
                                    return Err("Request has ended.".into());
                                }
                                w.select_session(alert.session);
                                self.detail_row = 0;
                                self.prompt = Some(Prompt {
                                    purpose: Purpose::Answer(id),
                                    value: String::new(),
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
            return Ok(false);
        }
        if let Some(prompt) = &mut self.prompt {
            match key.code {
                KeyCode::Esc => {
                    self.prompt = None;
                    self.restore_skills(w)
                }
                KeyCode::Down if matches!(prompt.purpose, Purpose::Answer(_)) => {
                    self.detail_row = self.detail_row.saturating_add(1)
                }
                KeyCode::Up if matches!(prompt.purpose, Purpose::Answer(_)) => {
                    self.detail_row = self.detail_row.saturating_sub(1)
                }
                KeyCode::Backspace => {
                    prompt.value.pop();
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(event::KeyModifiers::CONTROL | event::KeyModifiers::ALT) =>
                {
                    prompt.value.push(ch)
                }
                KeyCode::Enter => {
                    let prompt = self.prompt.take().expect("active prompt");
                    match prompt.purpose {
                        Purpose::PluginFolder => self
                            .register_plugin(&prompt.value)
                            .map_err(|e| e.to_string())?,
                        Purpose::Skill(input) => self.skill_input(input, prompt.value)?,
                        Purpose::Repository => {
                            let repo = crate::skills::Repository::at(Path::new(&prompt.value))?;
                            if let Some(old) = &self.library {
                                let mut targets = old.targets(None).map_err(|e| e.to_string())?;
                                for id in &self.opened {
                                    targets.extend(
                                        old.targets(Some(&w.folders[*id]))
                                            .map_err(|e| e.to_string())?,
                                    )
                                }
                                if targets.iter().any(|t| {
                                    t.root.starts_with(&repo.root) || repo.root.starts_with(&t.root)
                                }) {
                                    return Err("Repository overlaps an installation target".into());
                                }
                            }
                            repo.index()?;
                            repo.remember(self.profile)
                                .map_err(|e| format!("Cannot save repository: {e}"))?;
                            self.library = Some(repo);
                            self.skills_home()?;
                        }
                        Purpose::Open => self.open(w, Path::new(&prompt.value))?,
                        Purpose::Message(id) => {
                            w.send_to(id, super::Event::Input(Ok(prompt.value.clone())))?;
                            w.sessions[id]
                                .transcript
                                .push(format!("You › {}", prompt.value));
                        }
                        Purpose::Answer(id) => {
                            self.restore_skills(w);
                            let alert = &w.alerts[id];
                            if !alert.pending {
                                return Err("Request has ended.".into());
                            }
                            w.send_to(
                                alert.session,
                                super::Event::Answer {
                                    request: alert.request.key,
                                    text: prompt.value,
                                    reply: None,
                                },
                            )?;
                        }
                    }
                }
                _ => {}
            }
            return Ok(false);
        }
        self.notice.clear();
        match key.code {
            KeyCode::Char('u') => {
                self.picker = Some(Picker {
                    title: "Choose profile".into(),
                    items: [Profile::Personal, Profile::Work]
                        .into_iter()
                        .map(|profile| (profile.label().into(), Choice::Profile(profile)))
                        .collect(),
                    selected: usize::from(self.profile == Profile::Work),
                });
            }
            KeyCode::Char('p') => self.plugin_list().map_err(|e| e.to_string())?,
            KeyCode::Char('s') => self.skills_home()?,
            KeyCode::Char('f') => {
                if w.editor.is_some() {
                    return Err(
                        "E Resume the open file and close it before opening another.".into(),
                    );
                }
                self.files(w, Path::new(""))?;
            }
            KeyCode::Char('e') => {
                self.edit(w, inbox, out, None)?;
            }
            KeyCode::Char('d') => {
                let id = w.selected.ok_or("Select the session to end.")?;
                w.send_to(id, super::Event::InputClosed)?;
            }
            KeyCode::Char('n') => {
                let folder = w.folder.ok_or("Open a workspace first.")?;
                w.start(folder);
                self.history_offset = 0;
            }
            KeyCode::Char('i') | KeyCode::Enter => {
                let id = w.selected.ok_or("Select a Codex session first.")?;
                if w.sessions[id].worker.is_none() {
                    return Err("Session has ended.".into());
                }
                self.prompt = Some(Prompt {
                    purpose: Purpose::Message(id),
                    value: String::new(),
                });
            }
            KeyCode::Char('a') => self.alerts(w),
            KeyCode::PageUp => self.history_offset = self.history_offset.saturating_add(5),
            KeyCode::PageDown => self.history_offset = self.history_offset.saturating_sub(5),
            KeyCode::Char('o') => self.open_prompt(),
            KeyCode::Char('r') => self.recent_folders()?,
            KeyCode::Char('x') => {
                if let Some(id) = w.folder {
                    return self.request_close(w, inbox, out, CloseTarget::Folder(id));
                }
            }
            KeyCode::Up => self.navigate(w, false),
            KeyCode::Down => self.navigate(w, true),
            KeyCode::Char('q') => return self.request_close(w, inbox, out, CloseTarget::App),
            _ => {}
        }
        Ok(false)
    }

    fn run(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
    ) -> io::Result<()> {
        self.draw(w, out)?;
        loop {
            let mut changed = false;
            for update in inbox.try_iter().take(256) {
                w.background(update);
                changed = true;
            }
            if changed {
                self.append_alerts(w);
            }
            changed |= self.tick_plugins(w);
            if !event::poll(Duration::from_millis(50))? {
                if changed {
                    self.draw(w, out)?;
                }
                continue;
            }
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    match self.key(w, inbox, out, key) {
                        Ok(true) => return Ok(()),
                        Ok(false) => {}
                        Err(error) => self.notice = error,
                    }
                }
                Event::Paste(value) if self.prompt.is_some() => {
                    self.prompt.as_mut().unwrap().value.push_str(&value)
                }
                Event::Resize(..) => {}
                _ => continue,
            }
            self.draw(w, out)?;
        }
    }
}
