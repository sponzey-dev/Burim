use super::{Choice, Dashboard, Picker, Prompt, Purpose, Update, Workspace, editor};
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
    Info(String),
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
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Target(Some(_), _) => "Target path relative to project",
            Self::Target(None, _) => "Absolute global target path",
            Self::Rename(_) => "New source name",
            Self::Snapshot(_) => "Snapshot name",
            Self::Transfer(_, _) | Self::Promote(_) => "Save as source name",
            Self::Create => "New skill name",
            Self::Import => "Local folder or GitHub URL",
            Self::Archive => "Sponzey archive path",
            Self::ImportNamed(_) | Self::CandidateName(_) => "Save source as",
            Self::Export(_) => "Export archive path",
        }
    }
}

impl Dashboard {
    pub(super) fn skill_input(&mut self, input: Ask, value: String) -> Result<()> {
        let repo = self.library.clone().ok_or("Select a repository first.")?;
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
                            format!(
                                "Register {} · {}",
                                plan.target.label(),
                                plan.review.join(", ")
                            ),
                            vec![
                                ("Cancel".into(), SkillAction::Cancel),
                                (
                                    "Confirm High risk installations".into(),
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
                    self.notice =
                        format!("Renamed · {value} · {pending} modified open copies await sync");
                    return Ok(());
                }
                Ask::Snapshot(s) => {
                    repo.backup(&s, &value)?;
                    self.notice = format!("Backed up · {value}");
                    return Ok(());
                }
                Ask::Promote(b) => b.promote(&repo, &value)?,
                Ask::Transfer(s, false) => repo.transfer(&s, &value, false)?,
                Ask::Transfer(s, true) => {
                    self.skill_menu(
                        format!(
                            "Move {} from {} to source {value}?",
                            s.installed,
                            s.target.label()
                        ),
                        vec![
                            ("Cancel".into(), SkillAction::Cancel),
                            (
                                "Move and remove installation".into(),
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
                        .map(|(id, (name, _))| (name.clone(), SkillAction::Candidate(id)))
                        .collect();
                    self.import_source = Some(source);
                    self.skill_menu("Choose skill to import", items);
                    return Ok(());
                }
                Ask::CandidateName(id) => {
                    let source = self
                        .import_source
                        .take()
                        .ok_or("Choose an import source again.")?;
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
            self.notice = format!("Saved · {value}");
            Ok(())
        })();
        result.map_err(|e| e.to_string())
    }

    fn skill_prompt(&mut self, input: Ask, value: String) {
        self.prompt = Some(Prompt {
            purpose: Purpose::Skill(input),
            value,
        });
    }

    fn skill_menu(&mut self, title: impl Into<String>, actions: Vec<(String, SkillAction)>) {
        self.picker = Some(Picker {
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
        let title = format!("Skill library · {}", repo.root.display());
        let mut actions = vec![
            ("Source skills".into(), Sources),
            ("Global installations".into(), Global),
            ("Project installations".into(), Project),
            ("Diagnostics".into(), Diagnostics),
            ("Choose main repository".into(), Configure),
            ("Backups".into(), BackupAction::List.action()),
        ];
        match repo.inventory() {
            Ok(inventory) => actions.extend(
                inventory
                    .sources
                    .into_iter()
                    .map(|name| (format!("Source · {name}"), Source(name))),
            ),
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
        let repo = self.library.clone().ok_or("Choose a repository first.")?;
        use SkillAction::*;
        match action {
            Sources => {
                let mut items: Vec<_> = repo
                    .inventory()?
                    .sources
                    .into_iter()
                    .map(|s| (s.clone(), Source(s)))
                    .collect();
                items.extend([
                    ("Create skill".into(), Ask(self::Ask::Create)),
                    ("Import folder or GitHub".into(), Ask(self::Ask::Import)),
                    ("Import archive".into(), Ask(self::Ask::Archive)),
                ]);
                self.skill_menu(format!("Source skills · {}", repo.root.display()), items);
            }
            Register(plan) => {
                plan.commit(&repo, true).map_err(|e| e.to_string())?;
                self.notice = "Registered target".into()
            }
            Rename(name) => {
                let mut targets = repo.targets(None).map_err(|e| e.to_string())?;
                for &id in &self.opened {
                    targets.extend(
                        repo.targets(Some(&w.folders[id]))
                            .map_err(|e| e.to_string())?,
                    )
                }
                let rename = crate::skills::rename::Rename::observe(&repo, &name, &targets)
                    .map_err(|e| e.to_string())?;
                self.skill_prompt(self::Ask::Rename(Box::new(rename)), String::new());
            }
            Source(name) => {
                self.skill_menu(
                    format!("Source · {name}"),
                    vec![
                        ("Open files".into(), Browse(name.clone(), PathBuf::new())),
                        (
                            "Export archive".into(),
                            Ask(self::Ask::Export(name.clone())),
                        ),
                        (
                            "Delete source".into(),
                            Delete(
                                name.clone(),
                                repo.deletion_stamp(&name).map_err(|e| e.to_string())?,
                            ),
                        ),
                        ("Rename source".into(), Rename(name.clone())),
                        ("Analyze source".into(), Analyze(Subject::Source(name))),
                    ],
                );
            }
            Ask(input) => self.skill_prompt(input, String::new()),
            Candidate(id) => {
                let source = self
                    .import_source
                    .as_ref()
                    .ok_or("Choose the source again.")?;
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
                    format!("Delete source {name} and its global enrollment? Existing installations stay on disk."),
                    vec![
                        ("Cancel".into(), Cancel),
                        (
                            "Delete source".into(),
                            SkillAction::ConfirmDelete(name, stamp),
                        ),
                    ],
                );
            }
            ConfirmDelete(name, stamp) => {
                repo.delete_source(&name, &stamp)
                    .map_err(|e| e.to_string())?;
                self.notice = format!("Deleted source · {name}");
            }
            Cancel => self.notice = "Cancelled.".into(),
            Browse(name, relative) => {
                let root = repo.source(&name)?;
                let mut items = Vec::new();
                if let Some(parent) = relative.parent() {
                    items.push(("../".into(), Browse(name.clone(), parent.into())));
                }
                for entry in editor::files(&root, &relative).map_err(|e| e.to_string())? {
                    let label = entry.file_name().unwrap().to_string_lossy().to_string();
                    if root.join(&entry).is_dir() {
                        items.push((format!("{label}/"), Browse(name.clone(), entry)));
                    } else {
                        items.push((label, Edit(name.clone(), entry)));
                    }
                }
                self.skill_menu(
                    format!("Skill files · {name}/{}", relative.display()),
                    items,
                );
            }
            Edit(name, path) => {
                if w.editor.is_some() {
                    return Err("Resume and close the current file first.".into());
                }
                w.editor = Some(
                    editor::Editor::open(None, &repo.source(&name)?, &path, None)
                        .map_err(|e| e.to_string())?,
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
                self.diagnostic_list(&repo, w).map_err(|e| e.to_string())?;
            }
            Analyze(subject) => self
                .diagnostic_report(&repo, subject)
                .map_err(|e| e.to_string())?,
            Finding(subject, path, line) => {
                if w.editor.is_some() {
                    return Err("Resume and close the current file first.".into());
                }
                let root = subject.root(&repo).map_err(|e| e.to_string())?;
                let mut file =
                    editor::Editor::open(None, &root, &path, None).map_err(|e| e.to_string())?;
                file.go_to_line(line);
                w.editor = Some(file);
                self.edit(w, inbox, out, None)?;
            }
            Info(text) => self.notice = text,
            Global | Project => {
                let project = if matches!(action, Project) {
                    Some(w.folders[w.folder.ok_or("Open and select a workspace first.")?].clone())
                } else {
                    None
                };
                self.installation(&repo, Operation::Targets(project))
                    .map_err(|e| e.to_string())?;
            }
            Backup(action) => self
                .backup_action(&repo, w, *action)
                .map_err(|e| e.to_string())?,
            Install(op) => self.installation(&repo, *op).map_err(|e| e.to_string())?,
        }
        Ok(())
    }
}
