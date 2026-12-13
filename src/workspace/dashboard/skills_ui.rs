use super::{Choice, Dashboard, Picker, Prompt, Purpose, Update, Workspace, editor};
use crate::i18n::{Locale, Message, Text};
use crate::skills::{Repository, Result};
use std::{io::Stdout, path::PathBuf, sync::mpsc::Receiver};

mod backups;
mod diagnostics;
use crate::skills::{backups::Snapshot, targets::Selection};
use backups::BackupAction;
mod installations;
use diagnostics::Subject;
use installations::Operation;

pub(super) enum SkillAction {
    Install(Box<Operation>),
    Backup(Box<BackupAction>),
    Register(Box<crate::skills::targets::Registration>),
    Rename(String),
    Sources,
    Global,
    Project,
    Diagnostics,
    Analyze(Subject),
    Finding(Subject, PathBuf, usize),
    Configure,
    Source(String),
    Ask(Ask),
    Candidate(usize),
    Delete(String, String),
    ConfirmDelete(String, String),
    Cancel,
    Browse(String, PathBuf),
    Edit(String, PathBuf),
    Info(Text),
}

pub(super) enum Ask {
    Snapshot(Box<Selection>),
    Transfer(Box<Selection>, bool),
    Promote(Box<Snapshot>),
    Target(Option<PathBuf>, String),
    Rename(Box<crate::skills::rename::Rename>),
    Create,
    Import,
    Archive,
    ImportNamed(PathBuf),
    CandidateName(usize),
    Export(String),
}
impl Ask {
    pub(super) fn label(&self, locale: Locale) -> &str {
        locale.text(match self {
            Self::Target(Some(_), _) => "tui.skill_ask_project_target",
            Self::Target(None, _) => "tui.skill_ask_global_target",
            Self::Rename(_) => "tui.skill_ask_new_source",
            Self::Snapshot(_) => "tui.skill_ask_snapshot",
            Self::Transfer(_, _) | Self::Promote(_) => "tui.skill_ask_save_source",
            Self::Create => "tui.skill_ask_new_skill",
            Self::Import => "tui.skill_ask_import",
            Self::Archive => "tui.skill_ask_archive",
            Self::ImportNamed(_) | Self::CandidateName(_) => "tui.skill_ask_save_as",
            Self::Export(_) => "tui.skill_ask_export",
        })
    }
}

impl Dashboard {
    pub(super) fn skill_input(&mut self, input: Ask, value: String) -> Result<()> {
        let repo = self
            .library
            .clone()
            .ok_or(Message::new("skill_error.choose_repository"))?;
        let result: crate::skills::disk::Disk<()> = (|| {
            match input {
                Ask::Target(project, client) => {
                    let plan = repo.registration(
                        project.as_deref(),
                        &client,
                        std::path::Path::new(&value),
                    )?;
                    if !plan.review.is_empty() {
                        self.skill_menu(
                            Message::new("tui.skill_review_registration")
                                .with("target", plan.target.label())
                                .with("detail", plan.review.join(", ")),
                            vec![
                                (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                                (
                                    Message::new("tui.skill_confirm_high_risk").into(),
                                    SkillAction::Register(Box::new(plan)),
                                ),
                            ],
                        );
                        return Ok(());
                    }
                    plan.commit(&repo, false)?
                }
                Ask::Rename(plan) => {
                    let pending = plan.run(&repo, &value)?;
                    self.notice = Message::new("tui.skill_rename_done")
                        .with("name", &value)
                        .with("count", pending.to_string())
                        .into();
                    return Ok(());
                }
                Ask::Snapshot(s) => {
                    repo.backup(&s, &value)?;
                    self.notice = Message::new("tui.skill_backup_done")
                        .with("name", &value)
                        .into();
                    return Ok(());
                }
                Ask::Promote(b) => b.promote(&repo, &value)?,
                Ask::Transfer(s, false) => repo.transfer(&s, &value, false)?,
                Ask::Transfer(s, true) => {
                    self.skill_menu(
                        Message::new("tui.skill_move_review")
                            .with("name", &s.installed)
                            .with("target", s.target.label())
                            .with("source", &value),
                        vec![
                            (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                            (
                                Message::new("tui.skill_move_remove").into(),
                                BackupAction::Move(s, value).action(),
                            ),
                        ],
                    );
                    return Ok(());
                }
                Ask::Create => repo.create(&value)?,
                Ask::Import => {
                    let source = crate::skills::ImportSource::discover(&value)?;
                    let items = source
                        .candidates
                        .iter()
                        .enumerate()
                        .map(|(id, (name, _))| (name.clone().into(), SkillAction::Candidate(id)))
                        .collect();
                    self.import_source = Some(source);
                    self.skill_menu(Message::new("tui.skill_import_choose"), items);
                    return Ok(());
                }
                Ask::CandidateName(id) => {
                    let source = self
                        .import_source
                        .take()
                        .ok_or(Message::new("tui.skill_reselect_import"))?;
                    repo.import_folder(&source.candidates[id].1, &value, &source.origin)?;
                }
                Ask::Archive => {
                    let path = PathBuf::from(value);
                    let name = Repository::archive_name(&path)?;
                    self.skill_prompt(Ask::ImportNamed(path), name);
                    return Ok(());
                }
                Ask::ImportNamed(path) => repo.import_archive(&path, &value)?,
                Ask::Export(name) => repo.export(&name, std::path::Path::new(&value))?,
            }
            self.notice = Message::new("tui.skill_saved").with("name", &value).into();
            Ok(())
        })();
        result.map_err(Text::from)
    }

    fn skill_prompt(&mut self, input: Ask, value: String) {
        self.prompt = Some(Prompt {
            purpose: Purpose::Skill(input),
            value,
        });
    }

    fn skill_menu(&mut self, title: impl Into<Text>, actions: Vec<(Text, SkillAction)>) {
        self.picker = Some(Picker {
            pending_requests: false,
            title: title.into(),
            items: actions
                .into_iter()
                .map(|(s, a)| (s, Choice::Skill(a)))
                .collect(),
            selected: 0,
        });
    }

    pub(super) fn skills_home(&mut self) -> Result<()> {
        if self.library.is_none() {
            match Repository::configured(self.profile) {
                Ok(repo) => self.library = Some(repo),
                Err(e) => {
                    self.prompt = Some(Prompt {
                        purpose: Purpose::Repository,
                        value: String::new(),
                    });
                    return Err(e);
                }
            }
        }
        use SkillAction::*;
        let repo = self.library.as_ref().expect("loaded repository");
        let title = Message::new("tui.skill_library").with("path", repo.root.display().to_string());
        let mut actions = vec![
            (Message::new("tui.skill_source_skills").into(), Sources),
            (
                Message::new("tui.skill_global_installations").into(),
                Global,
            ),
            (
                Message::new("tui.skill_project_installations").into(),
                Project,
            ),
            (Message::new("tui.skill_diagnostics").into(), Diagnostics),
            (
                Message::new("tui.skill_choose_repository").into(),
                Configure,
            ),
            (
                Message::new("tui.skill_backups").into(),
                BackupAction::List.action(),
            ),
        ];
        match repo.inventory() {
            Ok(inventory) => actions.extend(inventory.sources.into_iter().map(|name| {
                (
                    Message::new("tui.skill_source_named")
                        .with("name", &name)
                        .into(),
                    Source(name),
                )
            })),
            Err(error) => self.notice = error,
        }
        self.skill_menu(title, actions);
        Ok(())
    }

    pub(super) fn skill_action(
        &mut self,
        w: &mut Workspace,
        inbox: &Receiver<Update>,
        out: &mut Stdout,
        action: SkillAction,
    ) -> Result<()> {
        let repo = self
            .library
            .clone()
            .ok_or(Message::new("skill_error.choose_repository"))?;
        use SkillAction::*;
        match action {
            Sources => {
                let mut items: Vec<_> = repo
                    .inventory()?
                    .sources
                    .into_iter()
                    .map(|s| (s.clone().into(), Source(s)))
                    .collect();
                items.extend([
                    (
                        Message::new("tui.skill_create").into(),
                        Ask(self::Ask::Create),
                    ),
                    (
                        Message::new("tui.skill_import_folder").into(),
                        Ask(self::Ask::Import),
                    ),
                    (
                        Message::new("tui.skill_import_archive").into(),
                        Ask(self::Ask::Archive),
                    ),
                ]);
                self.skill_menu(
                    Message::new("tui.skill_source_path")
                        .with("path", repo.root.display().to_string()),
                    items,
                );
            }
            Register(plan) => {
                plan.commit(&repo, true).map_err(Text::from_error)?;
                self.notice = Message::new("tui.skill_target_registered").into()
            }
            Rename(name) => {
                let mut targets = repo.targets(None).map_err(Text::from_error)?;
                for &id in &self.opened {
                    targets.extend(
                        repo.targets(Some(&w.folders[id]))
                            .map_err(Text::from_error)?,
                    )
                }
                let rename = crate::skills::rename::Rename::observe(&repo, &name, &targets)
                    .map_err(Text::from_error)?;
                self.skill_prompt(self::Ask::Rename(Box::new(rename)), String::new());
            }
            Source(name) => {
                self.skill_menu(
                    Message::new("tui.skill_source_named").with("name", &name),
                    vec![
                        (
                            Message::new("tui.skill_open_files").into(),
                            Browse(name.clone(), PathBuf::new()),
                        ),
                        (
                            Message::new("tui.skill_export_archive").into(),
                            Ask(self::Ask::Export(name.clone())),
                        ),
                        (
                            Message::new("tui.skill_delete_source").into(),
                            Delete(
                                name.clone(),
                                repo.deletion_stamp(&name).map_err(Text::from_error)?,
                            ),
                        ),
                        (
                            Message::new("tui.skill_rename_source").into(),
                            Rename(name.clone()),
                        ),
                        (
                            Message::new("tui.skill_analyze_source").into(),
                            Analyze(Subject::Source(name)),
                        ),
                    ],
                );
            }
            Ask(input) => self.skill_prompt(input, String::new()),
            Candidate(id) => {
                let source = self
                    .import_source
                    .as_ref()
                    .ok_or(Message::new("tui.skill_reselect_source"))?;
                let name = source.candidates[id]
                    .1
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.skill_prompt(self::Ask::CandidateName(id), name);
            }
            Delete(name, stamp) => {
                self.skill_menu(
                    Message::new("tui.skill_delete_source_review").with("name", &name),
                    vec![
                        (Message::new("tui.skill_cancel").into(), Cancel),
                        (
                            Message::new("tui.skill_delete_source").into(),
                            SkillAction::ConfirmDelete(name, stamp),
                        ),
                    ],
                );
            }
            ConfirmDelete(name, stamp) => {
                repo.delete_source(&name, &stamp)
                    .map_err(Text::from_error)?;
                self.notice = Message::new("tui.skill_deleted").with("name", &name).into();
            }
            Cancel => self.notice = Message::new("tui.skill_cancelled").into(),
            Browse(name, relative) => {
                let root = repo.source(&name)?;
                let mut items = Vec::new();
                if let Some(parent) = relative.parent() {
                    items.push(("../".into(), Browse(name.clone(), parent.into())));
                }
                for entry in editor::files(&root, &relative).map_err(Text::from_error)? {
                    let label = entry.file_name().unwrap().to_string_lossy().to_string();
                    if root.join(&entry).is_dir() {
                        items.push((format!("{label}/").into(), Browse(name.clone(), entry)));
                    } else {
                        items.push((label.into(), Edit(name.clone(), entry)));
                    }
                }
                self.skill_menu(
                    Message::new("tui.skill_files")
                        .with("name", &name)
                        .with("path", relative.display().to_string()),
                    items,
                );
            }
            Edit(name, path) => {
                if w.editor.is_some() {
                    return Err(Message::new("tui.resume_before_open").into());
                }
                w.editor = Some(
                    editor::Editor::open(None, &repo.source(&name)?, &path, None)
                        .map_err(Text::from_error)?,
                );
                self.edit(w, inbox, out, None)?;
            }
            Configure => {
                self.prompt = Some(Prompt {
                    purpose: Purpose::Repository,
                    value: String::new(),
                })
            }
            Diagnostics => {
                self.diagnostic_list(&repo, w).map_err(Text::from_error)?;
            }
            Analyze(subject) => self
                .diagnostic_report(&repo, subject)
                .map_err(Text::from_error)?,
            Finding(subject, path, line) => {
                if w.editor.is_some() {
                    return Err(Message::new("tui.resume_before_open").into());
                }
                let root = subject.root(&repo).map_err(Text::from_error)?;
                let mut file =
                    editor::Editor::open(None, &root, &path, None).map_err(Text::from_error)?;
                file.go_to_line(line);
                w.editor = Some(file);
                self.edit(w, inbox, out, None)?;
            }
            Info(text) => self.notice = text.into(),
            Global | Project => {
                let project = if matches!(action, Project) {
                    Some(w.folders[w.folder.ok_or(Message::new("tui.open_first"))?].clone())
                } else {
                    None
                };
                self.installation(&repo, Operation::Targets(project))
                    .map_err(Text::from_error)?;
            }
            Backup(action) => self
                .backup_action(&repo, w, *action)
                .map_err(Text::from_error)?,
            Install(op) => self.installation(&repo, *op).map_err(Text::from_error)?,
        }
        Ok(())
    }
}
