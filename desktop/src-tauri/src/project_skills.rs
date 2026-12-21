use crate::i18n::{Message, Text};
use crate::{
    Desktop, Workspaces,
    editor::{Change as EditorChange, Opened, document},
    message, project_path,
    skills::{
        ImportSource, Repository,
        analysis::{self, Risk},
        backups::{Snapshot, sync_copy_effects},
        clipboard::copy_text,
        disk::Disk,
        profiles::Profile,
        rename::{Rename, RenameImpact, require_vacant},
        targets::{
            Installed, LinkCleanup, LinkTarget, ProjectClient, Registration, Selection, Target,
            Unregistration, UnregistrationPreview,
        },
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tauri::State;

pub struct ActiveProfile(Result<Profile, Text>);

pub(super) struct SkillSourceTarget {
    repository: PathBuf,
    revision: u32,
    entry: PathBuf,
}

impl Default for ActiveProfile {
    fn default() -> Self {
        Self(Ok(Profile::default()))
    }
}

impl ActiveProfile {
    pub fn load() -> Self {
        Self(Repository::skills_home().and_then(|home| Profile::last_used(&home)))
    }
}

#[derive(Serialize)]
struct Skill {
    name: String,
    source: bool,
    state: &'static str,
    mode: Option<&'static str>,
    install: bool,
    remove: bool,
    sync: bool,
    conversion: Option<Action>,
    name_sync: Option<String>,
    reconnect: bool,
    cleanup: bool,
    backup: bool,
    codex_invocation: bool,
    link: Option<LinkDetails>,
}

#[derive(Serialize)]
struct LinkDetails {
    installation_path: String,
    destination: Option<String>,
    target: LinkTarget,
}

#[derive(Serialize)]
pub struct Inventory {
    profile: &'static str,
    repository: String,
    target_path: String,
    target_paths: Vec<PathBuf>,
    registered_path: Option<PathBuf>,
    target_available: bool,
    skills: Vec<Skill>,
    diagnostics: Vec<Text>,
    revision: u32,
}

#[derive(Serialize)]
pub struct RepositoryInfo {
    profile: Profile,
    path: Result<String, Text>,
    overridden: bool,
    revision: u32,
}

#[tauri::command]
pub fn skills_repository(desktop: State<'_, Desktop>) -> Result<RepositoryInfo, Text> {
    let workspaces = desktop.workspaces.lock().map_err(message)?;
    let profile = workspaces.profile()?;
    let path = Repository::configured_path(profile).map(|path| {
        crate::skills::resolved(&path)
            .unwrap_or(path)
            .display()
            .to_string()
    });
    Ok(RepositoryInfo {
        profile,
        path,
        overridden: std::env::var_os("BURIM_SKILLS_REPOSITORY").is_some(),
        revision: workspaces.skill_repository_revision,
    })
}

#[tauri::command]
pub fn skills_switch_profile(
    app: tauri::AppHandle,
    desktop: State<'_, Desktop>,
    profile: Profile,
) -> Result<(), Text> {
    let home = Repository::skills_home()?;
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .switch_profile(profile, |profile| {
            profile.select(&home).map_err(|err| {
                Message::new("error.profile_save")
                    .with_text("detail", Text::from_error(err))
                    .into()
            })
        })?;
    let _ = tauri::Emitter::emit(&app, "skills-context-changed", ());
    Ok(())
}

impl Workspaces {
    pub(crate) fn profile(&self) -> Result<Profile, Text> {
        self.skills_profile.0.clone()
    }

    fn check_skill_revision(&self, revision: u32) -> Result<(), Text> {
        if revision != self.skill_repository_revision {
            return Err(Message::new("error.skill_context_changed").into());
        }
        Ok(())
    }

    fn next_skill_revision(&self) -> Result<u32, Text> {
        self.skill_repository_revision
            .checked_add(1)
            .ok_or(Message::new("error.skill_context_limit").into())
    }

    fn apply_skill_revision(&mut self, revision: u32) {
        self.skill_repository_revision = revision;
        self.github_skill_lookup = None;
        self.global_skills.clear_selection();
        for folder in self.folders.values_mut() {
            folder.skills.clear_selection();
        }
    }

    pub(crate) fn switch_profile(
        &mut self,
        profile: Profile,
        save: impl FnOnce(Profile) -> Result<(), Text>,
    ) -> Result<(), Text> {
        if self.profile().ok() == Some(profile) {
            return Ok(());
        }
        let revision = self.next_skill_revision()?;
        save(profile)?;
        self.skills_profile = ActiveProfile(Ok(profile));
        self.plugin_alerts.profile_changed();
        self.apply_skill_revision(revision);
        Ok(())
    }

    fn choose_repository(
        &mut self,
        path: &Path,
        current: Option<&Repository>,
        save: impl FnOnce(&Repository) -> Result<(), Text>,
    ) -> Result<(), Text> {
        let repo = Repository::at(path)?;
        std::fs::read_dir(&repo.root).map_err(|err| {
            Message::new("error.repository_open")
                .with("path", repo.root.display().to_string())
                .with_text("detail", Text::from_error(err))
        })?;
        repo.inventory()?;
        for project in std::iter::once(None).chain(
            self.folders
                .values()
                .map(|folder| Some(folder.path.as_path())),
        ) {
            repo.targets(project).map_err(Text::from_error)?;
            if let Some(current) = current {
                let known_targets = current.targets(project).map_err(Text::from_error)?;
                if known_targets.iter().any(|target| {
                    target.root.starts_with(&repo.root) || repo.root.starts_with(&target.root)
                }) {
                    return Err(Message::new("error.repository_overlap").into());
                }
            }
        }
        let revision = self.next_skill_revision()?;
        save(&repo)?;
        self.apply_skill_revision(revision);
        Ok(())
    }

    fn checked_skill_repository(
        &self,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<Repository, Text> {
        self.check_skill_revision(revision)?;
        let repo = configured(self.profile()?)?;
        if repo.root != repository {
            return Err(Message::new("error.repository_changed").into());
        }
        Ok(repo)
    }

    fn checked_skill_source(
        &self,
        name: &str,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<PathBuf, Text> {
        self.checked_skill_repository(repository, revision, configured)?
            .source(name)
    }

    fn list_skill_source(
        &self,
        name: &str,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SkillSourceView, Text> {
        let path = self.checked_skill_source(name, repository, revision, configured)?;
        let mut files = Vec::new();
        let mut directories = vec![PathBuf::new()];
        while let Some(directory) = directories.pop() {
            for relative in document::files(&path, &directory).map_err(Text::from_error)? {
                if relative.to_str().is_none() || relative == Path::new(".sponzey-source.json") {
                    continue;
                }
                let kind = std::fs::symlink_metadata(path.join(&relative))
                    .map_err(Text::from_error)?
                    .file_type();
                if kind.is_dir() {
                    directories.push(relative);
                } else if kind.is_file() {
                    files.push(relative);
                }
            }
        }
        files.sort_unstable();
        Ok(SkillSourceView { path, files })
    }

    fn open_skill_source(
        &mut self,
        name: &str,
        path: &Path,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<Opened, Text> {
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        let name = crate::skills::skill_name(name)?;
        if path == Path::new(".sponzey-source.json") {
            return Err(Message::new("error.skill_metadata").into());
        }
        let entry = Path::new("skills").join(name).join(path);
        repo.child(&entry)?;
        let opened = self.skill_source_editor.open(&repo.source(name)?, path)?;
        self.skill_source_target = Some(SkillSourceTarget {
            repository: repo.root,
            revision,
            entry,
        });
        Ok(opened)
    }

    fn save_skill_source(
        &mut self,
        document_id: u32,
        text: &str,
        reviewed: Option<&str>,
        load_disk: bool,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<EditorChange, Text> {
        let target = self
            .skill_source_target
            .as_ref()
            .ok_or(Message::new("error.source_closed"))?;
        let repo =
            self.checked_skill_repository(&target.repository, target.revision, configured)?;
        repo.child(&target.entry)?;
        repo.targets(None).map_err(Text::from_error)?;
        for folder in self.folders.values() {
            repo.targets(Some(&folder.path)).map_err(Text::from_error)?;
        }
        self.skill_source_editor
            .save(document_id, text, reviewed, load_disk)
    }

    fn create_skill(
        &self,
        name: &str,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SkillSourceResult, Text> {
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        let path = repo.source(name)?;
        repo.create(name).map_err(Text::from_error)?;
        Ok(SkillSourceResult {
            name: name.into(),
            path,
        })
    }

    fn import_skill_folder(
        &self,
        folder: &Path,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SkillSourceResult, Text> {
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        let name = folder
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Message::new("error.invalid_local_skill"))?;
        let path = repo.source(name)?;
        let source = folder.canonicalize().map_err(Text::from_error)?;
        let manifest = source.join("SKILL.md");
        match manifest.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Err(Message::new("error.manifest_not_regular").into()),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Err(Message::new("error.manifest_missing").into());
            }
            Err(err) => {
                return Err(Message::new("error.manifest_read")
                    .with("path", manifest.display().to_string())
                    .with_text("detail", Text::from_error(err))
                    .into());
            }
        }
        let origin = serde_json::json!({ "type": "local", "sourcePath": source });
        repo.import_folder(&source, name, &origin)
            .map_err(Text::from_error)?;
        Ok(SkillSourceResult {
            name: name.into(),
            path,
        })
    }

    fn export_skill_archive(
        &self,
        archive: &Path,
        name: &str,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<(), Text> {
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        repo.export(name, archive).map_err(Text::from_error)
    }

    fn import_skill_archive(
        &self,
        archive: &Path,
        name: &str,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SkillSourceResult, Text> {
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        let path = repo.source(name)?;
        repo.import_archive(archive, name)
            .map_err(Text::from_error)?;
        Ok(SkillSourceResult {
            name: name.into(),
            path,
        })
    }

    fn begin_github_lookup(
        &mut self,
        request: u32,
        repository: &Path,
        revision: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<(), Text> {
        self.checked_skill_repository(repository, revision, configured)?;
        self.github_skill_lookup = Some(GithubLookup {
            request,
            repository: repository.into(),
            revision,
            source: None,
        });
        Ok(())
    }

    fn finish_github_lookup(
        &mut self,
        request: u32,
        source: ImportSource,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<Vec<String>, Text> {
        let mut lookup = self.take_github_lookup(request)?;
        self.checked_skill_repository(&lookup.repository, lookup.revision, configured)?;
        let candidates = source
            .candidates
            .iter()
            .map(|(label, _)| label.clone())
            .collect();
        lookup.source = Some(source);
        self.github_skill_lookup = Some(lookup);
        Ok(candidates)
    }

    fn take_github_lookup(&mut self, request: u32) -> Result<GithubLookup, Text> {
        match &self.github_skill_lookup {
            Some(lookup) if lookup.request == request => {
                Ok(self.github_skill_lookup.take().unwrap())
            }
            _ => Err(Message::new("error.github_selection_expired").into()),
        }
    }

    fn cancel_github_lookup(&mut self, request: u32) {
        let _ = self.take_github_lookup(request);
    }

    fn import_github_skill(
        &mut self,
        request: u32,
        candidate: usize,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SkillSourceResult, Text> {
        let lookup = self.take_github_lookup(request)?;
        let repo =
            self.checked_skill_repository(&lookup.repository, lookup.revision, configured)?;
        let source = lookup
            .source
            .ok_or(Message::new("error.github_find_first"))?;
        let (_, folder) = source
            .candidates
            .get(candidate)
            .ok_or(Message::new("error.github_choose_skill"))?;
        let name = folder
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Message::new("error.invalid_skill_name"))?;
        let path = repo.source(name)?;
        repo.import_folder(folder, name, &source.origin)
            .map_err(Text::from_error)?;
        Ok(SkillSourceResult {
            name: name.into(),
            path,
        })
    }
}

pub struct GithubLookup {
    request: u32,
    repository: PathBuf,
    revision: u32,
    source: Option<ImportSource>,
}

fn discover_github(url: &str) -> Result<ImportSource, Text> {
    if !url.starts_with("https://github.com/") {
        return Err(Message::new("error.github_url_required").into());
    }
    ImportSource::discover(url).map_err(Text::from_error)
}

#[tauri::command]
pub async fn skills_lookup_github(
    desktop: State<'_, Desktop>,
    url: String,
    request: u32,
    repository: PathBuf,
    revision: u32,
) -> Result<Vec<String>, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .begin_github_lookup(request, &repository, revision, Repository::configured)?;
    let result = tauri::async_runtime::spawn_blocking(move || discover_github(&url)).await;
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    match result.map_err(Text::from_error).and_then(|result| result) {
        Ok(source) => workspaces.finish_github_lookup(request, source, Repository::configured),
        Err(error) => {
            workspaces.cancel_github_lookup(request);
            Err(error)
        }
    }
}

#[tauri::command]
pub fn skills_cancel_github(desktop: State<'_, Desktop>, request: u32) -> Result<(), Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .cancel_github_lookup(request);
    Ok(())
}

#[tauri::command]
pub fn skills_import_github(
    desktop: State<'_, Desktop>,
    request: u32,
    candidate: usize,
) -> Result<SkillSourceResult, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .import_github_skill(request, candidate, Repository::configured)
}

#[tauri::command]
pub fn skills_choose_repository(
    app: tauri::AppHandle,
    desktop: State<'_, Desktop>,
    path: PathBuf,
    revision: u32,
) -> Result<(), Text> {
    if std::env::var_os("BURIM_SKILLS_REPOSITORY").is_some() {
        return Err(Message::new("error.repository_overridden").into());
    }
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    workspaces.check_skill_revision(revision)?;
    let profile = workspaces.profile()?;
    let current = Repository::configured(profile).ok();
    workspaces.choose_repository(&path, current.as_ref(), |repo| {
        repo.remember(profile).map_err(|err| {
            Message::new("error.repository_save")
                .with_text("detail", Text::from_error(err))
                .into()
        })
    })?;
    drop(workspaces);
    let _ = tauri::Emitter::emit(&app, "skills-context-changed", ());
    Ok(())
}

#[derive(Serialize)]
pub struct SkillSourceResult {
    name: String,
    path: PathBuf,
}

#[derive(Serialize)]
pub struct SkillSourceView {
    path: PathBuf,
    files: Vec<PathBuf>,
}

#[derive(Serialize)]
pub struct SkillSourceDiagnostics {
    path: PathBuf,
    #[serde(flatten)]
    report: SkillDiagnostics,
}

#[derive(Serialize)]
struct SkillDiagnostics {
    risk: String,
    findings: Vec<DiagnosticFinding>,
}

#[derive(Serialize)]
struct DiagnosticFinding {
    risk: String,
    category: &'static str,
    path: String,
    line: Option<usize>,
    message: String,
    text: crate::i18n::Message,
}

impl SkillSourceDiagnostics {
    fn scan(path: PathBuf, name: &str) -> Result<Self, Text> {
        let report = SkillDiagnostics::scan(&path, name).map_err(|error| {
            Message::new("error.skill_inspect")
                .with("path", path.display().to_string())
                .with_text("detail", error)
        })?;
        Ok(Self { path, report })
    }
}

impl SkillDiagnostics {
    fn scan(path: &Path, name: &str) -> Result<Self, Text> {
        let report = analysis::analyze(path, name).map_err(Text::from_error)?;
        let findings = report
            .findings
            .into_iter()
            .map(|finding| DiagnosticFinding {
                risk: format!("{:?}", finding.risk),
                category: finding.category,
                line: (finding.category != "Skipped" && finding.path.to_str().is_some())
                    .then_some(finding.line),
                path: finding.path.display().to_string(),
                message: finding.message.to_string(),
                text: finding.message,
            })
            .collect();
        Ok(Self {
            risk: format!("{:?}", report.risk),
            findings,
        })
    }
}

#[tauri::command]
pub async fn skills_source_diagnostics(
    desktop: State<'_, Desktop>,
    name: String,
    repository: PathBuf,
    revision: u32,
) -> Result<SkillSourceDiagnostics, Text> {
    let path = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .checked_skill_source(&name, &repository, revision, Repository::configured)?;
    tauri::async_runtime::spawn_blocking(move || SkillSourceDiagnostics::scan(path, &name))
        .await
        .map_err(Text::from_error)?
}

#[tauri::command]
pub fn skills_source_files(
    desktop: State<'_, Desktop>,
    name: String,
    repository: PathBuf,
    revision: u32,
) -> Result<SkillSourceView, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .list_skill_source(&name, &repository, revision, Repository::configured)
}

#[tauri::command]
pub fn skills_source_open(
    desktop: State<'_, Desktop>,
    name: String,
    path: PathBuf,
    repository: PathBuf,
    revision: u32,
) -> Result<Opened, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .open_skill_source(&name, &path, &repository, revision, Repository::configured)
}

#[tauri::command]
pub fn skills_source_save(
    desktop: State<'_, Desktop>,
    document_id: u32,
    text: String,
    reviewed: Option<String>,
    load_disk: bool,
) -> Result<EditorChange, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .save_skill_source(
            document_id,
            &text,
            reviewed.as_deref(),
            load_disk,
            Repository::configured,
        )
}

#[tauri::command]
pub fn skills_create(
    desktop: State<'_, Desktop>,
    name: String,
    repository: PathBuf,
    revision: u32,
) -> Result<SkillSourceResult, Text> {
    desktop.workspaces.lock().map_err(message)?.create_skill(
        &name,
        &repository,
        revision,
        Repository::configured,
    )
}

#[tauri::command]
pub fn skills_import_folder(
    desktop: State<'_, Desktop>,
    path: PathBuf,
    repository: PathBuf,
    revision: u32,
) -> Result<SkillSourceResult, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .import_skill_folder(&path, &repository, revision, Repository::configured)
}

#[tauri::command]
pub fn skills_export_archive(
    desktop: State<'_, Desktop>,
    path: PathBuf,
    name: String,
    repository: PathBuf,
    revision: u32,
) -> Result<(), Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .export_skill_archive(&path, &name, &repository, revision, Repository::configured)
}

#[tauri::command]
pub fn skills_archive_name(path: PathBuf) -> Result<String, Text> {
    Repository::archive_name(&path).map_err(Text::from_error)
}

#[tauri::command]
pub fn skills_import_archive(
    desktop: State<'_, Desktop>,
    path: PathBuf,
    name: String,
    repository: PathBuf,
    revision: u32,
) -> Result<SkillSourceResult, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .import_skill_archive(&path, &name, &repository, revision, Repository::configured)
}

#[derive(Clone)]
enum Scope {
    Global(PathBuf),
    RegisteredGlobal { home: PathBuf, path: PathBuf },
    Project(PathBuf),
    RegisteredProject { project: PathBuf, path: PathBuf },
}

impl Scope {
    fn with_target_path(
        &self,
        repo: &Repository,
        client: ProjectClient,
        path: &Path,
    ) -> Result<Self, Text> {
        if target(repo, self, client)?.root == path {
            return Ok(self.clone());
        }
        let scope = match self {
            Self::Global(home) => Self::RegisteredGlobal {
                home: home.clone(),
                path: path.into(),
            },
            Self::Project(project) => Self::RegisteredProject {
                project: project.clone(),
                path: path.into(),
            },
            _ => return Err(Message::new("error.target_path_changed").into()),
        };
        target(repo, &scope, client)?;
        Ok(scope)
    }

    fn project(&self) -> Option<&Path> {
        match self {
            Self::Project(project) | Self::RegisteredProject { project, .. } => Some(project),
            Self::Global(_) | Self::RegisteredGlobal { .. } => None,
        }
    }
}

fn registered_targets(repo: &Repository, scope: &Scope) -> Result<Vec<Target>, Text> {
    let default_roots = [ProjectClient::Codex, ProjectClient::Claude]
        .map(|client| target(repo, scope, client).map(|t| t.root));
    let roots = default_roots.into_iter().collect::<Result<Vec<_>, _>>()?;
    let registered: Vec<_> = repo
        .registered_folders(scope.project())
        .map_err(Text::from_error)?
        .into_iter()
        .filter_map(|folder| folder.target(repo).ok())
        .collect();
    let overlaps = |left: &Path, right: &Path| left.starts_with(right) || right.starts_with(left);
    Ok(registered
        .iter()
        .enumerate()
        .filter(|(index, target)| {
            !roots.iter().any(|root| overlaps(root, &target.root))
                && !registered
                    .iter()
                    .enumerate()
                    .any(|(other, folder)| other != *index && overlaps(&folder.root, &target.root))
        })
        .map(|(_, target)| target.clone())
        .collect())
}

fn registered_target(
    repo: &Repository,
    scope: &Scope,
    client: ProjectClient,
    path: &Path,
) -> Result<Target, Text> {
    registered_targets(repo, scope)?
        .into_iter()
        .find(|target| target.client == client.id() && target.root == path)
        .ok_or_else(|| Message::new("error.target_registration_changed").into())
}

fn current_target(
    repo: &Repository,
    scope: &Scope,
    client: ProjectClient,
    selected: &Target,
) -> Result<Target, Text> {
    target(
        repo,
        &scope.with_target_path(repo, client, &selected.root)?,
        client,
    )
}

fn target(repo: &Repository, scope: &Scope, client: ProjectClient) -> Result<Target, Text> {
    let (target, expected) = match scope {
        Scope::RegisteredGlobal { home, path } => {
            return registered_target(repo, &Scope::Global(home.clone()), client, path);
        }
        Scope::RegisteredProject { project, path } => {
            return registered_target(repo, &Scope::Project(project.clone()), client, path);
        }
        Scope::Global(home) => (
            repo.default_global_target(home, client)
                .map_err(Text::from_error)?,
            crate::skills::resolved(home)?.join(client.relative_path()),
        ),
        Scope::Project(project) => {
            if project_path::project_directory(project)? != *project {
                return Err(Message::new("error.workspace_path_changed").into());
            }
            (
                repo.default_project_target(project, client)
                    .map_err(Text::from_error)?,
                project.join(client.relative_path()),
            )
        }
    };
    if target.root != expected {
        return Err(Message::new("error.installation_redirect")
            .with("path", expected.display().to_string())
            .into());
    }
    Ok(target)
}

#[derive(Serialize)]
pub struct SkillInstallationDiagnostics {
    installation_path: String,
    destination: Option<String>,
    report: Result<SkillDiagnostics, Text>,
}

fn inspect_installation(
    repo: &Repository,
    placement: &Target,
    name: &str,
) -> Result<SkillInstallationDiagnostics, Text> {
    let path = placement.path(name).map_err(Text::from_error)?;
    let mut destination = None;
    let report = (|| {
        let metadata = path.symlink_metadata().map_err(Text::from_error)?;
        let root = if metadata.is_symlink() {
            let stored = std::fs::read_link(&path).map_err(Text::from_error)?;
            destination = Some(placement.root.join(stored).display().to_string());
            let item = repo.inspect(placement, name).map_err(Text::from_error)?;
            let link = item
                .link
                .ok_or(Message::new("error.installation_inspection_stale"))?;
            match link.target {
                LinkTarget::Missing => return Err(Message::new("error.link_missing").into()),
                LinkTarget::Unknown => return Err(Message::new("error.link_unverified").into()),
                LinkTarget::Exists => {}
            }
            let source = repo.source(
                item.source
                    .as_deref()
                    .ok_or(Message::new("error.link_unmanaged"))?,
            )?;
            if path.canonicalize().map_err(Text::from_error)? != source {
                return Err(Message::new("error.link_destination_changed").into());
            }
            destination = Some(source.display().to_string());
            source
        } else {
            if !metadata.is_dir() {
                return Err(Message::new("error.installation_not_directory").into());
            }
            path.clone()
        };
        if root.canonicalize().map_err(Text::from_error)? != root {
            return Err(Message::new("error.installation_directory_changed").into());
        }
        SkillDiagnostics::scan(&root, name)
    })();
    Ok(SkillInstallationDiagnostics {
        installation_path: path.display().to_string(),
        destination,
        report,
    })
}

fn list(
    repo: &Repository,
    scope: &Scope,
    profile: Profile,
    client: ProjectClient,
) -> Result<Inventory, Text> {
    let source = repo.inventory()?;
    let target = target(repo, scope, client)?;
    let names: BTreeSet<_> = target
        .names()
        .map_err(Text::from_error)?
        .into_iter()
        .chain(source.sources.iter().cloned())
        .collect();
    let mut skills = Vec::new();
    for name in names {
        let source = source.sources.binary_search(&name).is_ok();
        let path = target.path(&name).map_err(Text::from_error)?;
        let (
            state,
            mode,
            install,
            remove,
            sync,
            conversion,
            name_sync,
            cleanup,
            backup,
            codex_invocation,
            link,
        ) = match path.symlink_metadata() {
            Ok(metadata) => {
                let item = repo.inspect(&target, &name).map_err(Text::from_error)?;
                let mode = if item.link.is_some() {
                    Some("symlink")
                } else if item.state != "Unmanaged" {
                    Some("copy")
                } else {
                    None
                };
                (
                    item.state,
                    mode,
                    false,
                    item.source.is_some() && item.state != "Broken link",
                    can_sync(&item, &name),
                    conversion_action(&item, &name),
                    if item.state == "Name sync pending" {
                        item.source.clone()
                    } else {
                        None
                    },
                    repo.cleanup_available(&name, &item),
                    metadata.is_dir() && managed_copy(&item, &target),
                    item.supports_codex_invocation(&target),
                    item.link.map(|link| LinkDetails {
                        installation_path: link.installation_path.display().to_string(),
                        destination: link.destination.map(|path| path.display().to_string()),
                        target: link.target,
                    }),
                )
            }
            Err(err) if err.kind() == ErrorKind::NotFound => (
                "Not installed",
                None,
                source,
                false,
                false,
                None,
                None,
                false,
                false,
                false,
                None,
            ),
            Err(err) => return Err(format!("{}: {err}", path.display()).into()),
        };
        skills.push(Skill {
            name,
            source,
            state,
            mode,
            install,
            remove,
            sync,
            conversion,
            name_sync,
            reconnect: source && state == "Broken link",
            cleanup,
            backup,
            codex_invocation,
            link,
        });
    }
    Ok(Inventory {
        profile: profile.label(),
        repository: repo.root.display().to_string(),
        target_path: target.root.display().to_string(),
        target_paths: Vec::new(),
        registered_path: None,
        target_available: true,
        skills,
        diagnostics: source.diagnostics,
        revision: 0,
    })
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Install,
    InstallLink,
    Remove,
    SyncCopy,
    ConvertToLink,
    ConvertToCopy,
    ApplyName,
    ReconnectLink,
    CleanupLink,
}

fn conversion_action(item: &Installed, name: &str) -> Option<Action> {
    if item.source.as_deref() != Some(name) {
        return None;
    }
    match item.state {
        "Linked" => Some(Action::ConvertToCopy),
        "In sync" | "Source changed" | "Copy changed" | "Both changed" => {
            Some(Action::ConvertToLink)
        }
        _ => None,
    }
}

fn can_sync(item: &Installed, name: &str) -> bool {
    item.link.is_none()
        && item.source.as_deref() == Some(name)
        && matches!(
            item.state,
            "Source changed" | "Copy changed" | "Both changed"
        )
}

fn source_warning(path: &Path, name: &str) -> Result<Option<crate::i18n::Message>, Text> {
    let report = analysis::analyze(path, name).map_err(Text::from_error)?;
    match report.risk {
        Risk::Critical => Err(message(report.gate(false).unwrap_err())),
        Risk::High => Ok(report.warning(false)),
        _ => Ok(None),
    }
}

#[derive(Serialize)]
struct SourceChangePreview {
    source_path: PathBuf,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<Vec<crate::i18n::Message>>,
}

#[derive(Clone, Serialize)]
struct NameSyncPreview {
    source_path: PathBuf,
    new_path: PathBuf,
    mode: &'static str,
    replaces_local_edits: bool,
}

#[derive(Clone, Serialize)]
struct ReconnectPreview {
    old_destination: String,
    source_path: String,
}

#[derive(Serialize)]
struct CleanupPreview {
    old_destination: String,
    updates_record: bool,
}

fn managed_copy(item: &Installed, target: &Target) -> bool {
    item.metadata["applyMode"] == "copy" && item.metadata["targetId"] == target.id
}

fn select_managed_copy(repo: &Repository, target: &Target, name: &str) -> Result<Selection, Text> {
    let selection = Selection::new(repo, target, name, name).map_err(Text::from_error)?;
    let path = target.path(name).map_err(Text::from_error)?;
    if !path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
        || !managed_copy(
            &repo.inspect(target, name).map_err(Text::from_error)?,
            target,
        )
    {
        return Err(Message::new("error.choose_managed_copy").into());
    }
    Ok(selection)
}

fn backup_matches(snapshot: &Snapshot, selection: &Selection, path: &Path) -> bool {
    snapshot.name == selection.installed && snapshot.matches_target(&selection.target, path)
}

fn installation_backups(repo: &Repository, selection: &Selection) -> Result<Vec<String>, Text> {
    let path = selection
        .target
        .path(&selection.installed)
        .map_err(Text::from_error)?;
    let backups = repo
        .snapshots_for(&selection.installed)
        .map_err(Text::from_error)?
        .into_iter()
        .filter_map(|(_, snapshot)| snapshot.ok())
        .filter(|snapshot| backup_matches(snapshot, selection, &path))
        .map(|snapshot| snapshot.id)
        .collect();
    selection.check(repo).map_err(Text::from_error)?;
    Ok(backups)
}

#[derive(Serialize)]
pub struct RecoveryBackup {
    name: String,
    backup_name: String,
    installation_path: PathBuf,
}

fn recovery_backups(repo: &Repository, target: &Target) -> Result<Vec<RecoveryBackup>, Text> {
    let mut backups = Vec::new();
    for (_, snapshot) in repo.snapshots().map_err(Text::from_error)? {
        let Ok(snapshot) = snapshot else { continue };
        let installation_path = target.path(&snapshot.name).map_err(Text::from_error)?;
        if snapshot.matches_target(target, &installation_path)
            && installation_path
                .symlink_metadata()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound)
            && snapshot.is_copy_backup(repo).unwrap_or(false)
        {
            backups.push(RecoveryBackup {
                name: snapshot.name,
                backup_name: snapshot.id,
                installation_path,
            });
        }
    }
    Ok(backups)
}

#[derive(Serialize)]
pub struct BackupComparison {
    differences: Vec<crate::i18n::Message>,
    stamp: String,
}

fn compare_installation_backup(
    repo: &Repository,
    selection: &Selection,
    backup_name: &str,
) -> Result<BackupComparison, Text> {
    let snapshot = snapshot_for_installation(repo, selection, backup_name)?;
    let differences = snapshot
        .compare(repo, selection)
        .map_err(Text::from_error)?;
    Ok(BackupComparison {
        differences,
        stamp: snapshot.stamp,
    })
}

fn promote_compared_backup(
    repo: &Repository,
    selection: &Selection,
    backup_name: &str,
    stamp: &str,
    source_name: &str,
) -> Result<PathBuf, Text> {
    let snapshot = snapshot_for_installation(repo, selection, backup_name)?;
    if snapshot.stamp != stamp {
        return Err(Message::new("error.backup_changed").into());
    }
    let destination = repo.source(source_name)?;
    snapshot
        .promote(repo, source_name)
        .map_err(Text::from_error)?;
    Ok(destination)
}

fn snapshot_for_installation(
    repo: &Repository,
    selection: &Selection,
    backup_name: &str,
) -> Result<Snapshot, Text> {
    let snapshot = Snapshot::open(repo, &selection.installed, backup_name).map_err(|error| {
        Message::new("error.backup_open")
            .with("name", backup_name)
            .with_text("detail", Text::from_error(error))
    })?;
    let path = selection
        .target
        .path(&selection.installed)
        .map_err(Text::from_error)?;
    if !backup_matches(&snapshot, selection, &path) {
        return Err(Message::new("error.backup_other_installation").into());
    }
    Ok(snapshot)
}

struct DeleteBackup {
    repository: PathBuf,
    target: Target,
    client: ProjectClient,
    snapshot: Snapshot,
}

impl DeleteBackup {
    fn prepare(
        repo: &Repository,
        target: &Target,
        client: ProjectClient,
        name: &str,
        backup_name: &str,
    ) -> Result<Self, Text> {
        let installation_path = target.path(name).map_err(Text::from_error)?;
        let snapshot = Snapshot::open(repo, name, backup_name).map_err(Text::from_error)?;
        if !snapshot.matches_target(target, &installation_path) {
            return Err(Message::new("error.backup_other_installation").into());
        }
        if !snapshot.is_copy_backup(repo).map_err(Text::from_error)? {
            return Err(Message::new("error.choose_managed_backup").into());
        }
        Ok(Self {
            repository: repo.root.clone(),
            target: target.clone(),
            client,
            snapshot,
        })
    }

    fn commit(self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        if self.repository != repo.root
            || self.target != current_target(repo, scope, self.client, &self.target)?
        {
            return Err(Message::new("error.review_backup_deletion").into());
        }
        self.snapshot.delete(repo).map_err(Text::from_error)
    }
}

struct RestoreChange {
    repository: PathBuf,
    selection: Selection,
    client: ProjectClient,
    snapshot: Snapshot,
}

#[derive(Serialize)]
struct RestorePreview {
    installation_path: PathBuf,
    effects: Vec<crate::i18n::Message>,
    warning: Option<crate::i18n::Message>,
}

impl RestoreChange {
    fn prepare(
        repo: &Repository,
        selection: Selection,
        client: ProjectClient,
        backup_name: &str,
    ) -> Result<(Self, RestorePreview), Text> {
        let snapshot = snapshot_for_installation(repo, &selection, backup_name)?;
        Self::preview(repo, selection, client, snapshot)
    }

    fn preview(
        repo: &Repository,
        selection: Selection,
        client: ProjectClient,
        snapshot: Snapshot,
    ) -> Result<(Self, RestorePreview), Text> {
        let installation_path = selection
            .target
            .path(&selection.installed)
            .map_err(Text::from_error)?;
        let (effects, warning) = snapshot
            .restore_preview(repo, &selection)
            .map_err(Text::from_error)?;
        Ok((
            Self {
                repository: repo.root.clone(),
                selection,
                client,
                snapshot,
            },
            RestorePreview {
                installation_path,
                effects,
                warning,
            },
        ))
    }

    fn commit(self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        if self.repository != repo.root
            || self.selection.target
                != current_target(repo, scope, self.client, &self.selection.target)?
        {
            return Err(Message::new("error.review_restore").into());
        }
        if self.selection.target_stamp.is_none() {
            self.snapshot
                .recover_copy(repo, &self.selection, true)
                .map_err(Text::from_error)
        } else {
            self.snapshot
                .restore(repo, &self.selection, true)
                .map_err(Text::from_error)
        }
    }
}

struct InstallationCopy {
    repository: PathBuf,
    selection: Selection,
    client: ProjectClient,
}

impl InstallationCopy {
    fn prepare(
        repo: &Repository,
        target: &Target,
        client: ProjectClient,
        name: &str,
    ) -> Result<Self, Text> {
        Ok(Self {
            repository: repo.root.clone(),
            selection: select_managed_copy(repo, target, name)?,
            client,
        })
    }

    fn check_context(&self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        if self.repository != repo.root
            || self.selection.target
                != current_target(repo, scope, self.client, &self.selection.target)?
        {
            return Err(Message::new("error.installation_context_changed").into());
        }
        Ok(())
    }

    fn commit(&self, repo: &Repository, scope: &Scope, name: &str) -> Result<PathBuf, Text> {
        self.check_context(repo, scope)?;
        let destination = repo.source(name)?;
        repo.transfer(&self.selection, name, false)
            .map_err(Text::from_error)?;
        Ok(destination)
    }
}

struct InstallationMove {
    installation: InstallationCopy,
    source_name: String,
    source_path: PathBuf,
}

impl InstallationMove {
    fn prepare(
        repo: &Repository,
        target: &Target,
        client: ProjectClient,
        installed_name: &str,
        source_name: &str,
    ) -> Result<Self, Text> {
        let installation = InstallationCopy::prepare(repo, target, client, installed_name)?;
        let source_path = repo
            .transfer_destination(source_name)
            .map_err(Text::from_error)?;
        require_vacant(&source_path).map_err(Text::from_error)?;
        installation
            .selection
            .check(repo)
            .map_err(Text::from_error)?;
        Ok(Self {
            installation,
            source_name: source_name.into(),
            source_path,
        })
    }

    fn commit(self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        self.installation.check_context(repo, scope)?;
        if repo
            .transfer_destination(&self.source_name)
            .map_err(Text::from_error)?
            != self.source_path
        {
            return Err(Message::new("error.review_move").into());
        }
        repo.transfer(&self.installation.selection, &self.source_name, true)
            .map_err(Text::from_error)
    }
}

struct BackupChange {
    repository: PathBuf,
    selection: Selection,
    client: ProjectClient,
    name: String,
    destination: PathBuf,
}

impl BackupChange {
    fn prepare(
        repo: &Repository,
        scope: &Scope,
        client: ProjectClient,
        name: &str,
        backup_name: &str,
    ) -> Result<Self, Text> {
        let target = target(repo, scope, client)?;
        let selection = select_managed_copy(repo, &target, name)?;
        let destination = repo
            .backup_destination(name, backup_name)
            .map_err(Text::from_error)?;
        require_vacant(&destination).map_err(Text::from_error)?;
        selection.check(repo).map_err(Text::from_error)?;
        Ok(Self {
            repository: repo.root.clone(),
            selection,
            client,
            name: backup_name.into(),
            destination,
        })
    }

    fn commit(self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        if self.repository != repo.root
            || self.selection.target
                != current_target(repo, scope, self.client, &self.selection.target)?
        {
            return Err(Message::new("error.review_backup").into());
        }
        self.selection.check(repo).map_err(Text::from_error)?;
        require_vacant(&self.destination).map_err(Text::from_error)?;
        repo.backup(&self.selection, &self.name)
            .map_err(Text::from_error)?;
        Ok(())
    }
}

pub struct Change {
    repository: PathBuf,
    selection: Selection,
    client: ProjectClient,
    action: Action,
    confirmation: Option<crate::i18n::Message>,
    source_preview: Option<SourceChangePreview>,
    name_sync: Option<NameSyncPreview>,
    reconnect: Option<ReconnectPreview>,
    cleanup: Option<LinkCleanup>,
}

impl Change {
    fn commit(self, repo: &Repository, scope: &Scope) -> Result<(), Text> {
        let target = current_target(repo, scope, self.client, &self.selection.target)?;
        if self.repository != repo.root
            || self.selection.target.id != target.id
            || self.selection.target.root != target.root
        {
            return Err(Message::new("error.review_skill_selection").into());
        }
        self.selection.check(repo).map_err(Text::from_error)?;
        let confirmed = self.confirmation.is_some();
        match self.action {
            Action::SyncCopy | Action::ConvertToCopy => {
                repo.apply(&self.selection, "copy", confirmed)
            }
            Action::ConvertToLink => repo.apply(&self.selection, "symlink", confirmed),
            Action::ApplyName => repo.apply(
                &self.selection,
                self.name_sync
                    .as_ref()
                    .ok_or(Message::new("error.name_preview_missing"))?
                    .mode,
                confirmed,
            ),
            Action::Remove => repo.remove(&self.selection),
            Action::ReconnectLink => repo.reconnect(&self.selection, confirmed),
            Action::CleanupLink => repo.cleanup_link(
                &self.selection,
                self.cleanup
                    .as_ref()
                    .ok_or(Message::new("error.cleanup_preview_missing"))?,
            ),
            Action::Install | Action::InstallLink => {
                let mode = if matches!(self.action, Action::InstallLink) {
                    "symlink"
                } else {
                    "copy"
                };
                if target.project.is_none() {
                    repo.enroll_one(&self.selection, mode, confirmed)
                } else {
                    repo.apply(&self.selection, mode, confirmed)
                }
            }
        }
        .map_err(Text::from_error)
    }
}

fn prepare(
    repo: &Repository,
    scope: &Scope,
    client: ProjectClient,
    name: &str,
    action: Action,
) -> Result<Change, Text> {
    let target = target(repo, scope, client)?;
    let mut name_sync = None;
    let mut reconnect = None;
    let mut cleanup = None;
    let (selection, confirmation, source_preview) = match action {
        Action::Install | Action::InstallLink => {
            let selection = Selection::new(repo, &target, name, name).map_err(Text::from_error)?;
            if selection.target_stamp.is_some() {
                return Err(Message::new("error.entry_exists").into());
            }
            (selection, source_warning(&repo.source(name)?, name)?, None)
        }
        Action::SyncCopy | Action::ConvertToLink | Action::ConvertToCopy => {
            let selection = Selection::new(repo, &target, name, name).map_err(Text::from_error)?;
            let item = repo.inspect(&target, name).map_err(Text::from_error)?;
            if action == Action::SyncCopy {
                if !can_sync(&item, name) {
                    return Err(Message::new("error.choose_changed_copy").into());
                }
            } else if conversion_action(&item, name) != Some(action) {
                return Err(Message::new("error.invalid_conversion").into());
            }
            let source_path = repo.source(name)?;
            let confirmation = source_warning(&source_path, name)?;
            let effects = if action == Action::SyncCopy {
                let installation = target.path(name).map_err(Text::from_error)?;
                Some(sync_copy_effects(&source_path, &installation).map_err(Text::from_error)?)
            } else {
                None
            };
            (
                selection,
                confirmation,
                Some(SourceChangePreview {
                    source_path,
                    state: item.state,
                    effects,
                }),
            )
        }
        Action::Remove => {
            let item = repo.inspect(&target, name).map_err(Text::from_error)?;
            let source = item
                .source
                .filter(|_| item.state != "Broken link")
                .ok_or(Message::new("error.choose_managed_removal"))?;
            let selection =
                Selection::new(repo, &target, name, &source).map_err(Text::from_error)?;
            let checked = repo.inspect(&target, name).map_err(Text::from_error)?;
            if checked.link.is_some() != item.link.is_some()
                || checked.state == "Broken link"
                || checked.source.as_deref() != Some(&source)
            {
                return Err(Message::new("error.installation_changed").into());
            }
            (
                selection,
                Some(crate::i18n::Message::new(crate::i18n::skill_state_key(
                    checked.state,
                ))),
                None,
            )
        }
        Action::ReconnectLink => {
            let selection = Selection::new(repo, &target, name, name).map_err(Text::from_error)?;
            let old_destination = repo
                .reconnect_destination(&selection)
                .map_err(Text::from_error)?;
            let source_path = repo.source(name)?;
            let warning = source_warning(&source_path, name)?;
            reconnect = Some(ReconnectPreview {
                old_destination: old_destination.display().to_string(),
                source_path: source_path.display().to_string(),
            });
            (selection, warning, None)
        }
        Action::CleanupLink => {
            let selection = Selection::new(repo, &target, name, name).map_err(Text::from_error)?;
            cleanup = Some(repo.cleanup_preview(&selection).map_err(Text::from_error)?);
            (selection, None, None)
        }
        Action::ApplyName => {
            let item = repo.inspect(&target, name).map_err(Text::from_error)?;
            let source = item
                .source
                .filter(|_| item.state == "Name sync pending")
                .ok_or(Message::new("error.choose_pending_name_change"))?;
            let selection =
                Selection::new(repo, &target, name, &source).map_err(Text::from_error)?;
            let item = repo.inspect(&target, name).map_err(Text::from_error)?;
            if item.state != "Name sync pending" || item.source.as_deref() != Some(&source) {
                return Err(Message::new("error.installation_changed").into());
            }
            let new_path = target.path(&source).map_err(Text::from_error)?;
            require_vacant(&new_path).map_err(Text::from_error)?;
            let source_path = repo.source(&source)?;
            let warning = source_warning(&source_path, &source)?;
            let old_path = target.path(name).map_err(Text::from_error)?;
            name_sync = Some(NameSyncPreview {
                source_path,
                new_path,
                mode: if item.link.is_some() {
                    "symlink"
                } else {
                    "copy"
                },
                replaces_local_edits: item
                    .may_replace_local_edits(&old_path)
                    .map_err(Text::from_error)?,
            });
            (selection, warning, None)
        }
    };
    selection.check(repo).map_err(Text::from_error)?;
    Ok(Change {
        repository: repo.root.clone(),
        selection,
        client,
        action,
        confirmation,
        source_preview,
        name_sync,
        reconnect,
        cleanup,
    })
}

#[derive(Serialize)]
pub struct Preview {
    token: u32,
    target_path: String,
    confirmation: Option<crate::i18n::Message>,
    sync: Option<SourceChangePreview>,
    conversion: Option<SourceChangePreview>,
    name_sync: Option<NameSyncPreview>,
    reconnect: Option<ReconnectPreview>,
    cleanup: Option<CleanupPreview>,
}

struct SourceRename {
    repository: PathBuf,
    opened: Vec<(u32, PathBuf)>,
    targets: Vec<Target>,
    rename: Rename,
    new_name: String,
}

impl SourceRename {
    fn prepare(
        repo: &Repository,
        home: PathBuf,
        opened: Vec<(u32, PathBuf)>,
        name: &str,
        new_name: String,
    ) -> Result<(Self, Vec<RenameImpact>), Text> {
        let targets = rename_targets(repo, home, &opened)?;
        let rename = Rename::observe(repo, name, &targets).map_err(Text::from_error)?;
        let impact = rename.impact(repo, &new_name).map_err(Text::from_error)?;
        Ok((
            Self {
                repository: repo.root.clone(),
                opened,
                targets,
                rename,
                new_name,
            },
            impact,
        ))
    }

    fn commit(
        self,
        repo: &Repository,
        home: PathBuf,
        opened: &[(u32, PathBuf)],
    ) -> Result<(), Text> {
        if self.repository != repo.root || self.opened != opened {
            return Err(Message::new("error.review_rename").into());
        }
        let targets = rename_targets(repo, home, opened)?;
        if self.targets != targets
            || self.rename
                != Rename::observe(repo, &self.rename.name, &targets).map_err(Text::from_error)?
        {
            return Err(Message::new("error.rename_selection_changed").into());
        }
        self.rename
            .run(repo, &self.new_name)
            .map_err(Text::from_error)?;
        Ok(())
    }
}

fn rename_targets(
    repo: &Repository,
    home: PathBuf,
    opened: &[(u32, PathBuf)],
) -> Result<Vec<Target>, Text> {
    let scopes = std::iter::once(Scope::Global(home))
        .chain(opened.iter().map(|(_, path)| Scope::Project(path.clone())));
    let mut targets = Vec::new();
    let mut roots = BTreeSet::new();
    for scope in scopes {
        for client in [ProjectClient::Codex, ProjectClient::Claude] {
            let placement = target(repo, &scope, client)?;
            if roots.insert(placement.root.clone()) {
                targets.push(placement);
            }
        }
        for placement in registered_targets(repo, &scope)? {
            if roots.insert(placement.root.clone()) {
                targets.push(placement);
            }
        }
    }
    Ok(targets)
}

struct SourceDeletion {
    repository: PathBuf,
    revision: u32,
    name: String,
    stamp: String,
}

enum PendingChange {
    Placement(Change),
    SourceRename(Box<SourceRename>),
    SourceDeletion(SourceDeletion),
    InstallationCopy(InstallationCopy),
    InstallationMove(InstallationMove),
    Backup(BackupChange),
    Restore(RestoreChange),
    DeleteBackup(DeleteBackup),
    RegisterTarget {
        repository: PathBuf,
        registration: Box<Registration>,
    },
    UnregisterTarget(Box<Unregistration>),
}

#[derive(Default)]
pub struct SkillView {
    generation: u32,
    pending: Option<(u32, PendingChange)>,
    target: Option<(ProjectClient, PathBuf)>,
}

impl SkillView {
    fn advance(&mut self, generation: u32) {
        if generation > self.generation {
            self.generation = generation;
            self.clear_selection();
        }
    }

    fn clear_selection(&mut self) {
        self.pending = None;
        self.target = None;
    }

    fn select_target(&mut self, client: ProjectClient, path: PathBuf) {
        let selected = Some((client, path));
        if self.target != selected {
            self.pending = None;
            self.target = selected;
        }
    }

    fn check_target(&self, client: ProjectClient, path: &Path) -> Result<(), Text> {
        if self
            .target
            .as_ref()
            .is_some_and(|(selected_client, selected_path)| {
                *selected_client == client && selected_path == path
            })
        {
            Ok(())
        } else {
            Err(Message::new("error.selected_installation_changed").into())
        }
    }

    fn check(&self, generation: u32) -> Result<(), Text> {
        if self.generation != generation {
            return Err(Message::new("error.skills_view_changed").into());
        }
        Ok(())
    }

    fn take(&mut self, token: u32) -> Option<PendingChange> {
        let (pending, _) = self.pending.as_ref()?;
        if *pending != token {
            return None;
        }
        self.pending.take().map(|(_, change)| change)
    }
}

impl Workspaces {
    fn preview_source_deletion(
        &mut self,
        name: &str,
        repository: &Path,
        revision: u32,
        generation: u32,
        configured: impl FnOnce(Profile) -> Result<Repository, Text>,
    ) -> Result<SourceDeletionPreview, Text> {
        self.global_skills.check(generation)?;
        let repo = self.checked_skill_repository(repository, revision, configured)?;
        let source_path = repo.source(name)?;
        if !repo
            .inventory()?
            .sources
            .iter()
            .any(|source| source == name)
        {
            return Err(Message::new("error.skill_source_unavailable").into());
        }
        let profile = self.profile()?.label();
        let change = SourceDeletion {
            stamp: repo.deletion_stamp(name).map_err(Text::from_error)?,
            repository: repo.root,
            revision,
            name: name.into(),
        };
        let token = self.keep_skill_change(None, PendingChange::SourceDeletion(change))?;
        Ok(SourceDeletionPreview {
            token,
            source_path,
            profile,
        })
    }

    fn commit_skill_change(
        &mut self,
        id: Option<u32>,
        token: u32,
        repo: &Repository,
        scope: &Scope,
    ) -> Result<(), Text> {
        let change = self
            .skill_view(id)?
            .take(token)
            .ok_or(Message::new("error.skill_request_expired"))?;
        match change {
            PendingChange::Placement(change) => change.commit(repo, scope),
            PendingChange::InstallationCopy(_) => {
                Err(Message::new("error.new_source_name_required").into())
            }
            PendingChange::InstallationMove(change) => change.commit(repo, scope),
            PendingChange::Backup(change) => change.commit(repo, scope),
            PendingChange::Restore(change) => change.commit(repo, scope),
            PendingChange::DeleteBackup(change) => change.commit(repo, scope),
            PendingChange::RegisterTarget {
                repository,
                registration,
            } => {
                if repository != repo.root
                    || scope.project() != registration.target.project.as_deref()
                {
                    return Err(Message::new("error.review_registration").into());
                }
                if let Some(project) = scope.project()
                    && project_path::project_directory(project)? != project
                {
                    return Err(Message::new("error.workspace_path_changed").into());
                }
                registration.commit(repo, true).map_err(Text::from_error)
            }
            PendingChange::UnregisterTarget(change) => {
                if scope.project() != change.preview.project.as_deref() {
                    return Err(Message::new("error.review_removal").into());
                }
                if let Some(project) = scope.project()
                    && project_path::project_directory(project)? != project
                {
                    return Err(Message::new("error.workspace_path_changed").into());
                }
                change
                    .commit(repo, &Repository::skills_home()?)
                    .map_err(Text::from_error)
            }
            PendingChange::SourceRename(rename) => rename.commit(
                repo,
                Repository::skills_home()?,
                &self.opened_skill_workspaces(),
            ),
            PendingChange::SourceDeletion(change) => {
                self.checked_skill_repository(&change.repository, change.revision, |_| {
                    Ok(repo.clone())
                })?;
                repo.delete_source(&change.name, &change.stamp)
                    .map_err(Text::from_error)
            }
        }
    }

    fn opened_skill_workspaces(&self) -> Vec<(u32, PathBuf)> {
        self.folders
            .iter()
            .map(|(&id, folder)| (id, folder.path.clone()))
            .collect()
    }

    fn keep_skill_change(&mut self, id: Option<u32>, change: PendingChange) -> Result<u32, Text> {
        let token = self.next_skill_change;
        self.next_skill_change = token
            .checked_add(1)
            .ok_or(Message::new("error.skill_operation_limit"))?;
        self.skill_view(id)?.pending = Some((token, change));
        Ok(token)
    }
    fn skill_view(&mut self, id: Option<u32>) -> Result<&mut SkillView, Text> {
        match id {
            Some(id) => Ok(&mut self.folder_mut(id)?.skills),
            None => Ok(&mut self.global_skills),
        }
    }

    fn skill_scope(&mut self, id: Option<u32>) -> Result<Scope, Text> {
        match id {
            Some(id) => Ok(Scope::Project(self.folder_mut(id)?.path.clone())),
            None => Ok(Scope::Global(Repository::skills_home()?)),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillScopeRequest {
    id: Option<u32>,
    client: ProjectClient,
    revision: u32,
    generation: u32,
    repository: String,
    target_path: String,
}

impl SkillScopeRequest {
    fn selected_view(&self, workspaces: &mut Workspaces) -> Result<(Repository, Scope), Text> {
        workspaces.check_skill_revision(self.revision)?;
        let view = workspaces.skill_view(self.id)?;
        view.check(self.generation)?;
        let path = Path::new(&self.target_path);
        view.check_target(self.client, path)?;
        let repo = Repository::configured(workspaces.profile()?)?;
        if repo.root != Path::new(&self.repository) {
            return Err(Message::new("error.repository_changed").into());
        }
        Ok((repo, workspaces.skill_scope(self.id)?))
    }

    fn context(&self, workspaces: &mut Workspaces) -> Result<(Repository, Scope), Text> {
        let (repo, scope) = self.selected_view(workspaces)?;
        let scope = scope.with_target_path(&repo, self.client, Path::new(&self.target_path))?;
        Ok((repo, scope))
    }

    fn check_target(&self, target: &Target) -> Result<(), Text> {
        if target.root != Path::new(&self.target_path) {
            return Err(Message::new("error.target_path_changed").into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
pub struct PlacementRequest {
    #[serde(flatten)]
    view: SkillScopeRequest,
    name: String,
}

fn copy_codex_invocation(
    repo: &Repository,
    placement: &Target,
    name: &str,
    write: impl FnOnce(&str) -> Disk<()>,
) -> Result<(), Text> {
    let item = repo.inspect(placement, name).map_err(Text::from_error)?;
    let source = item
        .source
        .ok_or(Message::new("error.choose_global_codex"))?;
    let selected = Selection::new(repo, placement, name, &source).map_err(Text::from_error)?;
    write(&selected.codex_invocation(repo).map_err(Text::from_error)?).map_err(Text::from_error)
}

#[tauri::command]
pub async fn skills_copy_codex_invocation(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let placement = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&placement)?;
    copy_codex_invocation(&repo, &placement, &request.name, copy_text)
}

#[tauri::command]
pub async fn skills_installation_diagnostics(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
) -> Result<SkillInstallationDiagnostics, Text> {
    let (repo, scope) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        request.view.context(&mut workspaces)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let placement = target(&repo, &scope, request.view.client)?;
        request.view.check_target(&placement)?;
        inspect_installation(&repo, &placement, &request.name)
    })
    .await
    .map_err(Text::from_error)?
}

#[derive(Serialize)]
struct TargetInstallation {
    name: String,
    mode: String,
    path: PathBuf,
}

#[derive(Serialize)]
pub struct TargetRegistrationPreview {
    token: u32,
    path: PathBuf,
    project: Option<PathBuf>,
    installations: Vec<TargetInstallation>,
    review: Vec<String>,
}

fn prepare_target_registration(
    repo: &Repository,
    scope: &Scope,
    client: ProjectClient,
    path: &Path,
) -> Result<Registration, Text> {
    let path = crate::skills::resolved(path)?;
    if !path.is_dir() {
        return Err(Message::new("error.existing_installation_directory").into());
    }
    let path_in_scope = if let Some(project) = scope.project() {
        if project_path::project_directory(project)? != project {
            return Err(Message::new("error.workspace_path_changed").into());
        }
        path.strip_prefix(project)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty())
            .ok_or(Message::new("error.local_installation_directory"))?
    } else {
        &path
    };
    repo.registration(scope.project(), client.id(), path_in_scope)
        .map_err(Text::from_error)
}

#[tauri::command]
pub fn skills_preview_target_registration(
    desktop: State<'_, Desktop>,
    request: SkillScopeRequest,
    path: PathBuf,
) -> Result<TargetRegistrationPreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.context(&mut workspaces)?;
    let registration = prepare_target_registration(&repo, &scope, request.client, &path)?;
    let installations = registration
        .installations()
        .map_err(Text::from_error)?
        .into_iter()
        .map(|(name, mode, path)| TargetInstallation {
            name: name.into(),
            mode: mode.into(),
            path,
        })
        .collect();
    let path = registration.target.root.clone();
    let project = registration.target.project.clone();
    let review = registration.review.clone();
    let token = workspaces.keep_skill_change(
        request.id,
        PendingChange::RegisterTarget {
            repository: repo.root,
            registration: Box::new(registration),
        },
    )?;
    Ok(TargetRegistrationPreview {
        token,
        path,
        project,
        installations,
        review,
    })
}

#[derive(Serialize)]
pub struct TargetUnregistrationPreview {
    token: u32,
    #[serde(flatten)]
    impact: UnregistrationPreview,
}

#[tauri::command]
pub fn skills_preview_target_unregistration(
    desktop: State<'_, Desktop>,
    request: SkillScopeRequest,
    stored_path: PathBuf,
) -> Result<TargetUnregistrationPreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.selected_view(&mut workspaces)?;
    if let Some(project) = scope.project()
        && project_path::project_directory(project)? != project
    {
        return Err(Message::new("error.workspace_path_changed").into());
    }
    let change = repo
        .unregistration(
            &Repository::skills_home()?,
            scope.project(),
            request.client,
            &stored_path,
        )
        .map_err(Text::from_error)?;
    if change.preview.path != Path::new(&request.target_path) {
        return Err(Message::new("error.installation_directory_stale").into());
    }
    let impact = change.preview.clone();
    let token = workspaces.keep_skill_change(
        request.id,
        PendingChange::UnregisterTarget(Box::new(change)),
    )?;
    Ok(TargetUnregistrationPreview { token, impact })
}

#[derive(Deserialize)]
pub struct SkillRequest {
    #[serde(flatten)]
    placement: PlacementRequest,
    action: Action,
}

#[tauri::command]
pub fn skills_prepare(desktop: State<'_, Desktop>, request: SkillRequest) -> Result<Preview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let placement = request.placement;
    let (repo, scope) = placement.view.context(&mut workspaces)?;
    let mut change = prepare(
        &repo,
        &scope,
        placement.view.client,
        &placement.name,
        request.action,
    )?;
    placement.view.check_target(&change.selection.target)?;
    let confirmation = change.confirmation.clone();
    let (sync, conversion) = match request.action {
        Action::SyncCopy => (change.source_preview.take(), None),
        Action::ConvertToLink | Action::ConvertToCopy => (None, change.source_preview.take()),
        _ => (None, None),
    };
    let target_path = change
        .selection
        .target
        .path(&placement.name)
        .map_err(Text::from_error)?
        .display()
        .to_string();
    let name_sync = change.name_sync.clone();
    let reconnect = change.reconnect.clone();
    let cleanup = change.cleanup.as_ref().map(|cleanup| CleanupPreview {
        old_destination: cleanup
            .destination
            .to_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{:?}", cleanup.destination)),
        updates_record: cleanup.updates_record(),
    });
    let token =
        workspaces.keep_skill_change(placement.view.id, PendingChange::Placement(change))?;
    Ok(Preview {
        token,
        target_path,
        confirmation,
        sync,
        conversion,
        name_sync,
        reconnect,
        cleanup,
    })
}

#[derive(Serialize)]
pub struct InstallationCopyPreview {
    token: u32,
    installation_path: PathBuf,
}

#[tauri::command]
pub fn skills_prepare_installation_copy(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
) -> Result<InstallationCopyPreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let change = InstallationCopy::prepare(&repo, &target, request.view.client, &request.name)?;
    let installation_path = target.path(&request.name).map_err(Text::from_error)?;
    let token =
        workspaces.keep_skill_change(request.view.id, PendingChange::InstallationCopy(change))?;
    Ok(InstallationCopyPreview {
        token,
        installation_path,
    })
}

#[tauri::command]
pub fn skills_copy_installation_to_source(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    token: u32,
    source_name: String,
) -> Result<PathBuf, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let view = workspaces.skill_view(request.view.id)?;
    let Some((pending, PendingChange::InstallationCopy(change))) = &view.pending else {
        return Err(Message::new("error.copy_request_expired").into());
    };
    if *pending != token
        || change.client != request.view.client
        || change.selection.installed != request.name
    {
        return Err(Message::new("error.copy_request_expired").into());
    }
    request.view.check_target(&change.selection.target)?;
    let destination = change.commit(&repo, &scope, &source_name)?;
    view.pending = None;
    Ok(destination)
}

#[derive(Serialize)]
pub struct InstallationMovePreview {
    token: u32,
    installation_path: PathBuf,
    source_path: PathBuf,
}

#[tauri::command]
pub fn skills_preview_installation_move(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    source_name: String,
) -> Result<InstallationMovePreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let change = InstallationMove::prepare(
        &repo,
        &target,
        request.view.client,
        &request.name,
        &source_name,
    )?;
    let installation_path = target.path(&request.name).map_err(Text::from_error)?;
    let source_path = change.source_path.clone();
    let token =
        workspaces.keep_skill_change(request.view.id, PendingChange::InstallationMove(change))?;
    Ok(InstallationMovePreview {
        token,
        installation_path,
        source_path,
    })
}

#[derive(Serialize)]
pub struct BackupPreview {
    token: u32,
    installation_path: PathBuf,
    backup_path: PathBuf,
}

#[tauri::command]
pub fn skills_preview_backup(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
) -> Result<BackupPreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let change = BackupChange::prepare(
        &repo,
        &scope,
        request.view.client,
        &request.name,
        &backup_name,
    )?;
    request.view.check_target(&change.selection.target)?;
    let installation_path = change
        .selection
        .target
        .path(&request.name)
        .map_err(Text::from_error)?;
    let backup_path = change.destination.clone();
    let token = workspaces.keep_skill_change(request.view.id, PendingChange::Backup(change))?;
    Ok(BackupPreview {
        token,
        installation_path,
        backup_path,
    })
}

fn backup_context(
    desktop: &Desktop,
    request: &PlacementRequest,
) -> Result<(Repository, Selection), Text> {
    let (repo, scope) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        request.view.context(&mut workspaces)?
    };
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let selection = select_managed_copy(&repo, &target, &request.name)?;
    Ok((repo, selection))
}

#[derive(Serialize)]
pub struct InstallationBackups {
    installation_path: PathBuf,
    names: Vec<String>,
}

#[tauri::command]
pub async fn skills_list_backups(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
) -> Result<InstallationBackups, Text> {
    let (repo, selection) = backup_context(&desktop, &request)?;
    Ok(InstallationBackups {
        installation_path: selection
            .target
            .path(&request.name)
            .map_err(Text::from_error)?,
        names: installation_backups(&repo, &selection)?,
    })
}

#[tauri::command]
pub async fn skills_compare_backup(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
) -> Result<BackupComparison, Text> {
    let (repo, selection) = backup_context(&desktop, &request)?;
    compare_installation_backup(&repo, &selection, &backup_name)
}

#[tauri::command]
pub fn skills_promote_backup(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
    stamp: String,
    source_name: String,
) -> Result<PathBuf, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let placement = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&placement)?;
    let selection = select_managed_copy(&repo, &placement, &request.name)?;
    promote_compared_backup(&repo, &selection, &backup_name, &stamp, &source_name)
}

#[derive(Serialize)]
pub struct PendingRestore {
    token: u32,
    #[serde(flatten)]
    preview: RestorePreview,
}

#[derive(Serialize)]
pub struct DeleteBackupPreview {
    token: u32,
    installation_path: PathBuf,
    backup_path: PathBuf,
}

#[tauri::command]
pub fn skills_preview_backup_deletion(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
) -> Result<DeleteBackupPreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let change = DeleteBackup::prepare(
        &repo,
        &target,
        request.view.client,
        &request.name,
        &backup_name,
    )?;
    let installation_path = target.path(&request.name).map_err(Text::from_error)?;
    let backup_path = repo
        .backup_destination(&request.name, &backup_name)
        .map_err(Text::from_error)?;
    let token =
        workspaces.keep_skill_change(request.view.id, PendingChange::DeleteBackup(change))?;
    Ok(DeleteBackupPreview {
        token,
        installation_path,
        backup_path,
    })
}

#[tauri::command]
pub async fn skills_recovery_backups(
    desktop: State<'_, Desktop>,
    request: SkillScopeRequest,
) -> Result<Vec<RecoveryBackup>, Text> {
    let (repo, scope) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        request.context(&mut workspaces)?
    };
    let target = target(&repo, &scope, request.client)?;
    request.check_target(&target)?;
    recovery_backups(&repo, &target)
}

#[tauri::command]
pub fn skills_preview_recovery(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
) -> Result<PendingRestore, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let snapshot = Snapshot::open(&repo, &request.name, &backup_name).map_err(Text::from_error)?;
    let selection = snapshot
        .recovery_selection(&repo, &target)
        .map_err(Text::from_error)?;
    let (change, preview) =
        RestoreChange::preview(&repo, selection, request.view.client, snapshot)?;
    let token = workspaces.keep_skill_change(request.view.id, PendingChange::Restore(change))?;
    Ok(PendingRestore { token, preview })
}

#[tauri::command]
pub fn skills_preview_restore(
    desktop: State<'_, Desktop>,
    request: PlacementRequest,
    backup_name: String,
) -> Result<PendingRestore, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let (repo, scope) = request.view.context(&mut workspaces)?;
    let target = target(&repo, &scope, request.view.client)?;
    request.view.check_target(&target)?;
    let selection = select_managed_copy(&repo, &target, &request.name)?;
    let (change, preview) =
        RestoreChange::prepare(&repo, selection, request.view.client, &backup_name)?;
    let token = workspaces.keep_skill_change(request.view.id, PendingChange::Restore(change))?;
    Ok(PendingRestore { token, preview })
}

#[derive(Serialize)]
pub struct RenamePreview {
    token: u32,
    old_path: PathBuf,
    new_path: PathBuf,
    impact: Vec<RenameImpact>,
}

#[tauri::command]
pub fn skills_preview_rename(
    desktop: State<'_, Desktop>,
    name: String,
    new_name: String,
    revision: u32,
    generation: u32,
    repository: String,
) -> Result<RenamePreview, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    workspaces.check_skill_revision(revision)?;
    workspaces.global_skills.check(generation)?;
    let repo = Repository::configured(workspaces.profile()?)?;
    if repo.root != Path::new(&repository) {
        return Err(Message::new("error.repository_changed").into());
    }
    let old_path = repo.source(&name)?;
    let new_path = repo.source(&new_name)?;
    let (rename, impact) = SourceRename::prepare(
        &repo,
        Repository::skills_home()?,
        workspaces.opened_skill_workspaces(),
        &name,
        new_name,
    )?;
    let token =
        workspaces.keep_skill_change(None, PendingChange::SourceRename(Box::new(rename)))?;
    Ok(RenamePreview {
        token,
        old_path,
        new_path,
        impact,
    })
}

#[tauri::command]
pub fn skills_preview_source_deletion(
    desktop: State<'_, Desktop>,
    name: String,
    repository: PathBuf,
    revision: u32,
    generation: u32,
) -> Result<SourceDeletionPreview, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .preview_source_deletion(
            &name,
            &repository,
            revision,
            generation,
            Repository::configured,
        )
}

#[derive(Serialize)]
pub struct SourceDeletionPreview {
    token: u32,
    source_path: PathBuf,
    profile: &'static str,
}

#[tauri::command]
pub fn skills_commit(desktop: State<'_, Desktop>, id: Option<u32>, token: u32) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let repo = Repository::configured(workspaces.profile()?)?;
    let scope = workspaces.skill_scope(id)?;
    workspaces.commit_skill_change(id, token, &repo, &scope)
}

#[tauri::command]
pub fn skills_cancel(desktop: State<'_, Desktop>, id: Option<u32>, token: u32) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    if let Ok(view) = workspaces.skill_view(id) {
        view.take(token);
    }
    Ok(())
}

#[tauri::command]
pub fn skills_leave(
    desktop: State<'_, Desktop>,
    id: Option<u32>,
    generation: u32,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    if let Ok(view) = workspaces.skill_view(id) {
        view.advance(generation);
    }
    Ok(())
}

#[tauri::command]
pub fn skills_list(
    desktop: State<'_, Desktop>,
    id: Option<u32>,
    client: ProjectClient,
    generation: u32,
    target_path: Option<PathBuf>,
) -> Result<Inventory, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let view = workspaces.skill_view(id)?;
    view.advance(generation);
    view.check(generation)?;
    let profile = workspaces.profile()?;
    let repo = Repository::configured(profile)?;
    let scope = workspaces.skill_scope(id)?;
    let default = target(&repo, &scope, client)?.root;
    let registered = repo
        .registered_folders(scope.project())
        .map_err(Text::from_error)?;
    let mut paths = vec![default.clone()];
    let mut seen = BTreeSet::from([default.clone()]);
    let requested = target_path.unwrap_or_else(|| default.clone());
    let mut selected_folder = None;
    for folder in registered
        .iter()
        .filter(|folder| folder.client == client.id())
    {
        let location = folder.location();
        if location == requested && location != default {
            selected_folder = Some(folder);
        }
        if seen.insert(location.clone()) {
            paths.push(location);
        }
    }
    let selected_inventory = || {
        let selected_scope = scope.with_target_path(&repo, client, &requested)?;
        list(&repo, &selected_scope, profile, client)
    };
    let mut inventory = match selected_inventory() {
        Ok(inventory) => inventory,
        Err(error) if selected_folder.is_some() => Inventory {
            profile: profile.label(),
            repository: repo.root.display().to_string(),
            target_path: requested.display().to_string(),
            target_paths: Vec::new(),
            registered_path: None,
            target_available: false,
            skills: Vec::new(),
            diagnostics: vec![
                Message::new("error.installation_unavailable")
                    .with_text("detail", error)
                    .into(),
            ],
            revision: 0,
        },
        Err(error) => return Err(error),
    };
    inventory.target_paths = paths;
    inventory.registered_path = selected_folder.map(|folder| folder.path.clone());
    inventory.revision = workspaces.skill_repository_revision;
    workspaces
        .skill_view(id)?
        .select_target(client, PathBuf::from(&inventory.target_path));
    Ok(inventory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn selected_project_path_is_scoped_to_workspace_and_client() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("repo")).unwrap();
        let a = root.join("A/api");
        let b = root.join("B/api");
        let relative = Path::new("도구 모음/팀 스킬");
        let custom = a.join(relative);
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::create_dir_all(b.join(relative)).unwrap();
        repo.registration(Some(&a), "codex", relative)
            .unwrap()
            .commit(&repo, false)
            .unwrap();
        let workspace = Scope::Project(a.clone());
        let client = ProjectClient::Codex;
        let chosen = workspace.with_target_path(&repo, client, &custom).unwrap();
        assert!(
            workspace
                .with_target_path(&repo, ProjectClient::Claude, &custom)
                .is_err()
        );
        assert!(
            Scope::Project(b.clone())
                .with_target_path(&repo, client, &custom)
                .is_err()
        );
        assert!(
            Scope::Project(b)
                .with_target_path(&repo, client, &root.join("B/api").join(relative))
                .is_err()
        );
        let repo = Repository::at(&root.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let change = prepare(&repo, &chosen, client, "guide", Action::Install).unwrap();
        assert_eq!(change.selection.target.root, custom);
        change.commit(&repo, &workspace).unwrap();
        let inventory = list(&repo, &chosen, Profile::Personal, client).unwrap();
        assert_eq!(inventory.target_path, custom.to_str().unwrap());
        assert!(!inventory.skills[0].codex_invocation);
        assert!(custom.join("guide/SKILL.md").is_file());
        assert!(!a.join(".agents/skills/guide").exists());

        let backup = root.join("old-target");
        let pending = prepare(&repo, &chosen, client, "guide", Action::Remove).unwrap();
        std::fs::rename(&custom, &backup).unwrap();
        std::fs::create_dir(&custom).unwrap();
        std::fs::rename(backup.join("guide"), custom.join("guide")).unwrap();
        assert!(
            pending
                .commit(&repo, &workspace)
                .unwrap_err()
                .to_string()
                .contains("directory changed")
        );
        assert!(custom.join("guide/SKILL.md").is_file());
    }

    #[test]
    fn project_registration_refuses_invalid_or_replaced_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let project = root.join("api");
        let outside = root.join("outside");
        let registered = project.join("local/skills");
        let child = registered.join("child");
        let repo = Repository::at(&project.join("repository")).unwrap();
        std::fs::create_dir_all(&child).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("redirect")).unwrap();
        let scope = Scope::Project(project.clone());
        let client = ProjectClient::Codex;
        for invalid in [
            project.clone(),
            outside,
            project.join("../api/local"),
            project.join("redirect"),
            repo.root.clone(),
        ] {
            assert!(
                prepare_target_registration(&repo, &scope, client, &invalid).is_err(),
                "{invalid:?}"
            );
        }
        let preview = prepare_target_registration(&repo, &scope, client, &registered).unwrap();
        assert!(preview.installations().unwrap().is_empty());
        let config = repo.root.join(".sponzey/burim-targets.json");
        assert!(!config.exists());
        let moved = root.join("moved");
        std::fs::rename(&registered, &moved).unwrap();
        std::fs::create_dir_all(&child).unwrap();
        assert!(
            preview
                .commit(&repo, true)
                .unwrap_err()
                .to_string()
                .contains("directory changed")
        );
        assert!(!config.exists());
        prepare_target_registration(&repo, &scope, client, &registered)
            .unwrap()
            .commit(&repo, true)
            .unwrap();
        let before = std::fs::read(&config).unwrap();
        for overlap in [&registered, &child, &project.join("local")] {
            assert!(
                prepare_target_registration(&repo, &scope, ProjectClient::Claude, overlap).is_err()
            );
        }
        assert_eq!(std::fs::read(&config).unwrap(), before);
    }

    #[test]
    fn selected_global_path_controls_listing_installation_and_invocation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("repo")).unwrap();
        let scope = Scope::Global(root.join("home"));
        let client = ProjectClient::Codex;
        let path = root.join("개인 스킬/Codex A");
        repo.registration(None, "codex", &path)
            .unwrap()
            .commit(&repo, false)
            .unwrap();
        let chosen = scope.with_target_path(&repo, client, &path).unwrap();
        assert!(
            scope
                .with_target_path(&repo, ProjectClient::Claude, &path)
                .is_err()
        );
        assert!(
            scope
                .with_target_path(&repo, client, &root.join("unknown"))
                .is_err()
        );
        repo.create("guide").unwrap();
        let change = prepare(&repo, &chosen, client, "guide", Action::Install).unwrap();
        assert_eq!(change.selection.target.root, path);
        change.commit(&repo, &scope).unwrap();
        let inventory = list(&repo, &chosen, Profile::Personal, client).unwrap();
        assert_eq!(inventory.target_path, path.to_str().unwrap());
        assert!(inventory.skills[0].codex_invocation);
        let mut prompt = String::new();
        copy_codex_invocation(
            &repo,
            &target(&repo, &chosen, client).unwrap(),
            "guide",
            |text| {
                prompt = text.to_owned();
                Ok(())
            },
        )
        .unwrap();
        assert!(prompt.ends_with(&format!("<{}/guide/SKILL.md>", path.display())));
        assert!(
            !target(&repo, &scope, client)
                .unwrap()
                .path("guide")
                .unwrap()
                .exists()
        );
    }

    #[test]
    fn source_deletion_removes_only_the_confirmed_origin_and_enrollment() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let personal = Repository::at(&root.join("personal")).unwrap();
        let work = Repository::at(&root.join("work")).unwrap();
        let scope = Scope::Global(root.join("home"));
        let global = target(&personal, &scope, ProjectClient::Codex).unwrap();
        let name = "guide";
        work.create(name).unwrap();
        let work_source = work.source(name).unwrap();
        std::fs::write(work_source.join("work.txt"), "Work").unwrap();
        for skill in [name, "other"] {
            personal.create(skill).unwrap();
            let selection = Selection::new(&personal, &global, skill, skill).unwrap();
            personal.enroll_one(&selection, "copy", false).unwrap();
        }
        personal.create("unregistered").unwrap();
        let copied = global.path(name).unwrap();
        let copy_stamp = crate::skills::disk::stamp(&copied).unwrap();
        let mut state = Workspaces::default();
        let preview = state
            .preview_source_deletion(name, &personal.root, 0, 0, |_| Ok(personal.clone()))
            .unwrap();
        assert_eq!(preview.source_path, personal.source(name).unwrap());
        assert_eq!(preview.profile, "Personal");
        state
            .commit_skill_change(None, preview.token, &personal, &scope)
            .unwrap();
        assert!(
            state
                .commit_skill_change(None, preview.token, &personal, &scope)
                .is_err()
        );
        assert!(!preview.source_path.exists());
        assert_eq!(
            personal.inventory().unwrap().sources,
            ["other", "unregistered"]
        );
        assert_eq!(crate::skills::disk::stamp(&copied).unwrap(), copy_stamp);
        assert_eq!(
            personal.inspect(&global, name).unwrap().state,
            "Missing source"
        );
        assert_eq!(
            std::fs::read_to_string(work_source.join("work.txt")).unwrap(),
            "Work"
        );
        let records: serde_json::Value =
            crate::skills::disk::json_file(&personal.root.join(".sponzey/global-enrollments.json"))
                .unwrap();
        assert_eq!(records["enrollments"].as_array().unwrap().len(), 1);
        assert_eq!(
            records["enrollments"][0]["sourceSkillId"],
            personal.source_id("other").unwrap()
        );

        let preview = state
            .preview_source_deletion("unregistered", &personal.root, 0, 0, |_| {
                Ok(personal.clone())
            })
            .unwrap();
        state
            .commit_skill_change(None, preview.token, &personal, &scope)
            .unwrap();
        assert_eq!(personal.inventory().unwrap().sources, ["other"]);
    }

    #[test]
    fn source_deletion_rejects_changed_files_records_and_context() {
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("personal")).unwrap();
        let work = Repository::at(&root.join("work")).unwrap();
        let scope = Scope::Global(root.join("home"));
        let name = "guide";
        repo.create(name).unwrap();
        work.create(name).unwrap();
        let source = repo.source(name).unwrap();
        let work_source = work.source(name).unwrap();
        let global = target(&repo, &scope, ProjectClient::Codex).unwrap();
        repo.enroll_one(
            &Selection::new(&repo, &global, name, name).unwrap(),
            "copy",
            false,
        )
        .unwrap();
        let mut state = Workspaces::default();
        let preview = |state: &mut Workspaces| {
            state
                .preview_source_deletion(
                    name,
                    &repo.root,
                    state.skill_repository_revision,
                    0,
                    |_| Ok(repo.clone()),
                )
                .unwrap()
                .token
        };
        for path in [
            source.join("SKILL.md"),
            repo.root.join(".sponzey/index.json"),
            repo.root.join(".sponzey/global-enrollments.json"),
        ] {
            let token = preview(&mut state);
            let mut body = fs::read(&path).unwrap();
            body.push(b'\n');
            fs::write(&path, &body).unwrap();
            let error = state
                .commit_skill_change(None, token, &repo, &scope)
                .unwrap_err();
            assert!(
                error.to_string().contains("Changed since selection"),
                "{error}"
            );
            assert_eq!(fs::read(path).unwrap(), body);
            assert!(
                state
                    .commit_skill_change(None, token, &repo, &scope)
                    .is_err()
            );
        }

        let token = preview(&mut state);
        let error = state
            .commit_skill_change(None, token, &work, &scope)
            .unwrap_err();
        assert!(
            error.to_string().contains("Main Repository changed"),
            "{error}"
        );
        let token = preview(&mut state);
        state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert!(
            state
                .commit_skill_change(None, token, &work, &scope)
                .is_err()
        );
        state.switch_profile(Profile::Personal, |_| Ok(())).unwrap();
        let token = preview(&mut state);
        state
            .choose_repository(&work.root, Some(&repo), |_| Ok(()))
            .unwrap();
        assert!(
            state
                .commit_skill_change(None, token, &work, &scope)
                .is_err()
        );
        assert!(work_source.join("SKILL.md").exists());
        assert!(source.join("SKILL.md").exists());

        let token = preview(&mut state);
        state.global_skills.advance(1);
        assert!(
            state
                .commit_skill_change(None, token, &repo, &scope)
                .is_err()
        );
        assert!(source.join("SKILL.md").exists());
    }

    #[test]
    fn desktop_deletes_only_the_confirmed_backup_for_one_workspace() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let scope = Scope::Project(base.join("a"));
        let other_scope = Scope::Project(base.join("b"));
        fs::create_dir(base.join("a")).unwrap();
        fs::create_dir(base.join("b")).unwrap();
        let client = ProjectClient::Codex;
        let a = target(&repo, &scope, client).unwrap();
        let b = target(&repo, &other_scope, client).unwrap();
        let select = |place| Selection::new(&repo, place, "guide", "guide").unwrap();
        for place in [&a, &b] {
            repo.apply(&select(place), "copy", false).unwrap();
        }
        let installed = a.path("guide").unwrap();
        repo.backup(&select(&a), "first").unwrap();
        fs::write(installed.join("notes.md"), "keep this version").unwrap();
        repo.backup(&select(&a), "second").unwrap();
        repo.backup(&select(&b), "other").unwrap();
        let first = repo.backup_destination("guide", "first").unwrap();
        let second = repo.backup_destination("guide", "second").unwrap();
        let other = repo.backup_destination("guide", "other").unwrap();
        let stamp = |p: &Path| crate::skills::disk::stamp(p).unwrap();
        let saved = [
            stamp(&second),
            stamp(&other),
            stamp(&b.path("guide").unwrap()),
        ];
        let preview = |name| DeleteBackup::prepare(&repo, &a, client, "guide", name);
        assert!(preview("other").is_err());
        let pending = preview("first").expect("select the first backup for workspace A");
        drop(pending);
        assert!(first.is_dir());

        let stale = preview("first").unwrap();
        fs::write(first.join("notes.md"), "edited during confirmation").unwrap();
        assert!(
            stale
                .commit(&repo, &scope)
                .unwrap_err()
                .to_string()
                .contains("Backup changed")
        );
        assert_eq!(
            fs::read(first.join("notes.md")).unwrap(),
            b"edited during confirmation"
        );
        assert!(
            preview("first")
                .unwrap()
                .commit(&repo, &other_scope)
                .is_err()
        );

        let pending = preview("first").unwrap();
        repo.remove(&select(&a)).unwrap();
        pending.commit(&repo, &scope).unwrap();
        assert!(!first.exists());
        assert!(!installed.exists());
        assert_eq!(
            saved,
            [
                stamp(&second),
                stamp(&other),
                stamp(&b.path("guide").unwrap())
            ]
        );
        let remaining = Snapshot::open(&repo, "guide", "second").unwrap();
        let vacant = remaining.recovery_selection(&repo, &a).unwrap();
        remaining.recover_copy(&repo, &vacant, true).unwrap();
        assert_eq!(
            fs::read(installed.join("notes.md")).unwrap(),
            b"keep this version"
        );
    }

    #[test]
    fn recovery_backups_only_lists_absent_copies_for_the_selected_workspace() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let a = base.join("a");
        let b = base.join("b");
        for project in [&a, &b] {
            fs::create_dir(project).unwrap();
        }
        let a = target(&repo, &Scope::Project(a), ProjectClient::Codex).unwrap();
        let b = target(&repo, &Scope::Project(b), ProjectClient::Codex).unwrap();
        let select = |place| Selection::new(&repo, place, "guide", "guide").unwrap();
        for place in [&a, &b] {
            repo.apply(&select(place), "copy", false).unwrap();
        }
        let installed = a.path("guide").unwrap();
        let first = repo.backup(&select(&a), "a-first").unwrap();
        fs::write(installed.join("notes.md"), "second version").unwrap();
        let second = repo.backup(&select(&a), "a-second").unwrap();
        repo.backup(&select(&b), "b-first").unwrap();
        assert!(recovery_backups(&repo, &a).unwrap().is_empty());
        repo.remove(&select(&a)).unwrap();
        repo.remove(&select(&b)).unwrap();
        let backups = recovery_backups(&repo, &a).unwrap();
        assert_eq!(
            backups
                .iter()
                .map(|entry| entry.backup_name.as_str())
                .collect::<Vec<_>>(),
            ["a-first", "a-second"]
        );
        assert!(
            backups
                .iter()
                .all(|entry| entry.installation_path == installed)
        );
        let (first_files, _) = first.restore_preview(&repo, &select(&a)).unwrap();
        let (second_files, _) = second.restore_preview(&repo, &select(&a)).unwrap();
        assert_eq!(
            first_files
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["Restore · SKILL.md"]
        );
        assert_eq!(
            second_files
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["Restore · SKILL.md", "Restore · notes.md"]
        );
        assert!(!installed.exists());
    }

    #[test]
    fn desktop_moves_one_renamed_installation_by_its_source_identity() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let scope = Scope::Global(base.join("home"));
        let client = ProjectClient::Codex;
        let codex = target(&repo, &scope, client).unwrap();
        let claude = target(&repo, &scope, ProjectClient::Claude).unwrap();
        let select = |place| Selection::new(&repo, place, "guide", "guide").unwrap();
        repo.enroll(&[select(&codex), select(&claude)], "copy", false)
            .unwrap();

        // An installation can use the updated name while its source ID remains stable.
        Rename::observe(&repo, "guide", &[])
            .unwrap()
            .run(&repo, "updated")
            .unwrap();
        let old_path = codex.path("guide").unwrap();
        let installed = codex.path("updated").unwrap();
        fs::rename(old_path, &installed).unwrap();
        fs::write(installed.join("SKILL.md"), "local instructions").unwrap();
        fs::write(installed.join("notes.md"), "local notes").unwrap();
        let other = claude.path("guide").unwrap();
        let other_before = fs::read(other.join("SKILL.md")).unwrap();

        let first = InstallationMove::prepare(&repo, &codex, client, "updated", "moved").unwrap();
        fs::write(installed.join("notes.md"), "changed after confirmation").unwrap();
        assert!(first.commit(&repo, &scope).is_err());
        assert!(!repo.source("moved").unwrap().exists());

        let next = InstallationMove::prepare(&repo, &codex, client, "updated", "moved").unwrap();
        assert!(InstallationMove::prepare(&repo, &codex, client, "updated", "updated").is_err());
        assert!(
            InstallationMove::prepare(&repo, &codex, client, "updated", ".burim-stage-hidden")
                .is_err()
        );
        let mut view = SkillView::default();
        view.pending = Some((1, PendingChange::InstallationMove(next)));
        let Some(PendingChange::InstallationMove(next)) = view.take(1) else {
            panic!("missing move")
        };
        next.commit(&repo, &scope).unwrap();
        assert!(view.take(1).is_none());
        let registered = repo.source("moved").unwrap();
        assert_eq!(
            fs::read(registered.join("SKILL.md")).unwrap(),
            b"local instructions"
        );
        assert_eq!(
            fs::read(registered.join("notes.md")).unwrap(),
            b"changed after confirmation"
        );
        assert!(!registered.join(".sponzey-applied.json").exists());
        assert!(!installed.exists());
        assert!(repo.source("updated").unwrap().exists());
        assert_eq!(fs::read(other.join("SKILL.md")).unwrap(), other_before);
        let enrollments =
            crate::skills::disk::json_file(&repo.root.join(".sponzey/global-enrollments.json"))
                .unwrap();
        assert_eq!(enrollments["enrollments"][0]["sourceSkillId"], "guide");
        assert_eq!(
            enrollments["enrollments"][0]["placements"],
            serde_json::json!([
                {"targetId": claude.id, "applyMode": "copy"}
            ])
        );
    }

    #[test]
    fn desktop_copies_the_selected_live_installation() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let scope = Scope::Global(base.join("home"));
        let client = ProjectClient::Codex;
        let place = target(&repo, &scope, client).unwrap();
        let select = || Selection::new(&repo, &place, "guide", "guide").unwrap();
        repo.apply(&select(), "copy", false).unwrap();
        repo.backup(&select(), "older").unwrap();
        let installed = place.path("guide").unwrap();
        let manifest = installed.join("SKILL.md");
        let original = fs::read(&manifest).unwrap();
        fs::write(&manifest, "latest instructions").unwrap();
        fs::write(installed.join("reference.md"), "latest companion").unwrap();
        let change = InstallationCopy::prepare(&repo, &place, client, "guide").unwrap();
        assert!(change.commit(&repo, &scope, "guide").is_err());
        assert!(change.commit(&repo, &scope, ".burim-stage-hidden").is_err());
        assert!(
            change
                .commit(&repo, &Scope::Global(base.join("elsewhere")), "wrong")
                .is_err()
        );
        let path = change.commit(&repo, &scope, "independent").unwrap();
        assert_eq!(
            fs::read(path.join("SKILL.md")).unwrap(),
            b"latest instructions"
        );
        assert_eq!(
            fs::read(path.join("reference.md")).unwrap(),
            b"latest companion"
        );
        assert!(!path.join(".sponzey-applied.json").exists());
        assert_eq!(
            fs::read(
                repo.backup_destination("guide", "older")
                    .unwrap()
                    .join("SKILL.md")
            )
            .unwrap(),
            original
        );

        let stale = InstallationCopy::prepare(&repo, &place, client, "guide").unwrap();
        fs::write(&manifest, "changed externally").unwrap();
        let index = repo.index().unwrap();
        assert!(stale.commit(&repo, &scope, "stale").is_err());
        assert!(!repo.source("stale").unwrap().exists());
        assert_eq!(repo.index().unwrap(), index);
        assert_eq!(fs::read(&manifest).unwrap(), b"changed externally");
    }

    #[test]
    fn desktop_promotes_only_the_compared_backup() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let scope = Scope::Global(base.join("home"));
        let target = target(&repo, &scope, ProjectClient::Codex).unwrap();
        let select = || Selection::new(&repo, &target, "guide", "guide").unwrap();
        repo.apply(&select(), "copy", false).unwrap();
        let path = target.path("guide").unwrap().join("SKILL.md");
        fs::write(&path, "backup payload").unwrap();
        repo.backup(&select(), "snapshot").unwrap();
        fs::write(&path, "current installation").unwrap();
        let selection = select();
        let snapshot = snapshot_for_installation(&repo, &selection, "snapshot").unwrap();
        let register =
            |name| promote_compared_backup(&repo, &selection, "snapshot", &snapshot.stamp, name);
        assert!(register("guide").is_err());
        assert!(register(".burim-stage-hidden").is_err());
        let destination = register("independent").unwrap();
        assert_eq!(
            fs::read(destination.join("SKILL.md")).unwrap(),
            b"backup payload"
        );
        assert_eq!(fs::read(path).unwrap(), b"current installation");
        assert!(register("independent").is_err());
        let backup = repo.backup_destination("guide", "snapshot").unwrap();
        fs::write(backup.join("SKILL.md"), "updated backup").unwrap();
        let index = repo.index().unwrap();
        assert!(register("stale").is_err());
        assert!(!repo.source("stale").unwrap().exists());
        assert_eq!(repo.index().unwrap(), index);
    }

    #[test]
    fn desktop_restores_only_the_previewed_copy_and_snapshot() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("repo")).unwrap();
        repo.create("guide").unwrap();
        let workspace = root.join("workspace");
        fs::create_dir(&workspace).unwrap();
        let scope = Scope::Project(workspace);
        let global_scope = Scope::Global(root.join("home"));
        let client = ProjectClient::Codex;
        let project = target(&repo, &scope, client).unwrap();
        let global = target(&repo, &global_scope, client).unwrap();
        for target in [&project, &global] {
            let selection = Selection::new(&repo, target, "guide", "guide").unwrap();
            repo.apply(&selection, "copy", false).unwrap();
        }
        let global = select_managed_copy(&repo, &global, "guide").unwrap();
        repo.backup(&global, "global").unwrap();
        let path = project.path("guide").unwrap();
        let original = fs::read(path.join("SKILL.md")).unwrap();
        fs::create_dir(path.join("references")).unwrap();
        fs::write(path.join("references/old.md"), "original").unwrap();
        std::os::unix::fs::symlink("old.md", path.join("references/link")).unwrap();
        let select = || select_managed_copy(&repo, &project, "guide").unwrap();
        repo.backup(&select(), "project").unwrap();
        let backup_path = repo.backup_destination("guide", "project").unwrap();
        let prepare = || RestoreChange::prepare(&repo, select(), client, "project");

        fs::write(path.join("SKILL.md"), "external edit").unwrap();
        fs::remove_file(path.join("references/old.md")).unwrap();
        fs::write(path.join("references/new.md"), "extra").unwrap();
        fs::remove_file(path.join("references/link")).unwrap();
        std::os::unix::fs::symlink("new.md", path.join("references/link")).unwrap();

        assert!(RestoreChange::prepare(&repo, select(), client, "global").is_err());
        let (stale, preview) = prepare().unwrap();
        assert_eq!(
            preview
                .effects
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [
                "Overwrite · SKILL.md",
                "Overwrite · references/link",
                "Delete · references/new.md",
                "Restore · references/old.md",
            ],
        );
        fs::write(path.join("SKILL.md"), "later edit").unwrap();
        assert!(stale.commit(&repo, &scope).is_err());
        assert_eq!(fs::read(path.join("SKILL.md")).unwrap(), b"later edit");
        let (stale, _) = prepare().unwrap();
        fs::write(backup_path.join("references/old.md"), "later backup edit").unwrap();
        assert!(stale.commit(&repo, &scope).is_err());
        assert_eq!(fs::read(path.join("SKILL.md")).unwrap(), b"later edit");

        let (restore, _) = prepare().unwrap();
        let mut view = SkillView::default();
        view.pending = Some((1, PendingChange::Restore(restore)));
        view.advance(1);
        assert!(view.take(1).is_none());
        let (restore, _) = prepare().unwrap();
        view.pending = Some((2, PendingChange::Restore(restore)));
        let Some(PendingChange::Restore(restore)) = view.take(2) else {
            panic!("missing restore")
        };
        assert!(view.take(2).is_none());
        restore.commit(&repo, &scope).unwrap();
        assert_eq!(fs::read(path.join("SKILL.md")).unwrap(), original);
        assert_eq!(
            fs::read(path.join("references/old.md")).unwrap(),
            b"later backup edit"
        );
        assert_eq!(
            path.join("references/link").read_link().unwrap(),
            Path::new("old.md")
        );
        assert!(!path.join("references/new.md").exists());
        global.check(&repo).unwrap();
        assert!(
            compare_installation_backup(&repo, &select(), "project")
                .unwrap()
                .differences
                .is_empty()
        );

        fs::write(
            backup_path.join("SKILL.md"),
            "---\ndescription: Missing name.\n---\n",
        )
        .unwrap();
        let (_, high) = prepare().unwrap();
        assert!(high.warning.unwrap().to_string().contains("High"));
        fs::remove_file(backup_path.join("SKILL.md")).unwrap();
        assert!(prepare().err().unwrap().to_string().contains("Critical"));
    }

    #[test]
    fn desktop_compares_only_backups_of_the_selected_copy() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("main")).unwrap();
        repo.create("guide").unwrap();
        let project = base.join("project");
        fs::create_dir(&project).unwrap();
        let client = ProjectClient::Codex;
        let global = target(&repo, &Scope::Global(base.join("home")), client).unwrap();
        let project = target(&repo, &Scope::Project(project), client).unwrap();
        for target in [&global, &project] {
            let selection = Selection::new(&repo, target, "guide", "guide").unwrap();
            repo.apply(&selection, "copy", false).unwrap();
        }
        let global = Selection::new(&repo, &global, "guide", "guide").unwrap();
        let selection = Selection::new(&repo, &project, "guide", "guide").unwrap();
        repo.backup(&global, "global").unwrap();
        assert!(installation_backups(&repo, &selection).unwrap().is_empty());
        let path = project.path("guide").unwrap();
        fs::create_dir(path.join("references")).unwrap();
        fs::write(path.join("references/old.md"), "old").unwrap();
        let selection = Selection::new(&repo, &project, "guide", "guide").unwrap();
        for name in ["first", "second"] {
            repo.backup(&selection, name).unwrap();
        }
        assert_eq!(
            installation_backups(&repo, &selection).unwrap(),
            ["first", "second"]
        );
        assert!(compare_installation_backup(&repo, &selection, "global").is_err());
        assert!(compare_installation_backup(&repo, &selection, "missing").is_err());
        assert!(
            compare_installation_backup(&repo, &selection, "first")
                .unwrap()
                .differences
                .is_empty()
        );
        fs::write(path.join("SKILL.md"), "edited").unwrap();
        fs::remove_file(path.join("references/old.md")).unwrap();
        fs::write(path.join("references/new.md"), "new").unwrap();
        let selection = Selection::new(&repo, &project, "guide", "guide").unwrap();
        assert_eq!(
            compare_installation_backup(&repo, &selection, "first")
                .unwrap()
                .differences
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [
                "Modified · SKILL.md",
                "Only in installation · references/new.md",
                "Only in backup · references/old.md"
            ]
        );
    }

    #[test]
    fn desktop_backup_uses_only_the_selected_installation() {
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("main")).unwrap();
        repo.create("guide").unwrap();
        let project = base.join("project");
        fs::create_dir(&project).unwrap();
        let global = Scope::Global(base.join("home"));
        let project = Scope::Project(project);
        let client = ProjectClient::Codex;
        let place = |scope| target(&repo, scope, client).unwrap();
        let source = repo.source("guide").unwrap().join("SKILL.md");
        let source_bytes = fs::read(&source).unwrap();
        for scope in [&global, &project] {
            let target = place(scope);
            let selection = Selection::new(&repo, &target, "guide", "guide").unwrap();
            repo.apply(&selection, "copy", false).unwrap();
            fs::write(target.path("guide").unwrap().join("SKILL.md"), target.id).unwrap();
        }

        let change = BackupChange::prepare(&repo, &project, client, "guide", "review").unwrap();
        change.commit(&repo, &project).unwrap();
        let placement = place(&project);
        let backup = repo.root.join("backups/guide/review");
        assert_eq!(
            fs::read_to_string(backup.join("SKILL.md")).unwrap(),
            placement.id
        );
        let marker: serde_json::Value =
            serde_json::from_slice(&fs::read(backup.join(".sponzey-backup.json")).unwrap())
                .unwrap();
        assert_eq!(marker["targetId"], placement.id);
        assert_eq!(
            marker["targetPath"],
            serde_json::json!(placement.path("guide").unwrap())
        );
        assert_eq!(
            fs::read_to_string(place(&global).path("guide").unwrap().join("SKILL.md")).unwrap(),
            place(&global).id
        );
        assert_eq!(fs::read(source).unwrap(), source_bytes);
        assert!(
            BackupChange::prepare(&repo, &global, client, "guide", "review")
                .err()
                .unwrap()
                .to_string()
                .contains("Name already exists")
        );
        assert!(BackupChange::prepare(&repo, &project, client, "guide", "bad/name").is_err());
        assert!(
            BackupChange::prepare(&repo, &project, client, "guide", ".burim-stage-hidden").is_err()
        );
        let old = BackupChange::prepare(&repo, &project, client, "guide", "another").unwrap();
        let installed = placement.path("guide").unwrap();
        fs::write(installed.join("SKILL.md"), "New local edit").unwrap();
        assert!(
            old.commit(&repo, &project)
                .unwrap_err()
                .to_string()
                .contains("Changed since selection")
        );
        assert!(!repo.root.join("backups/guide/another").exists());
        assert_eq!(
            fs::read_to_string(installed.join("SKILL.md")).unwrap(),
            "New local edit"
        );
        let placeholder =
            BackupChange::prepare(&repo, &project, client, "guide", "review-2").unwrap();
        let concurrent =
            BackupChange::prepare(&repo, &global, client, "guide", "review-2").unwrap();
        concurrent.commit(&repo, &global).unwrap();
        assert!(
            placeholder
                .commit(&repo, &project)
                .unwrap_err()
                .to_string()
                .contains("Name already exists")
        );
        assert_eq!(
            fs::read_to_string(repo.root.join("backups/guide/review-2/SKILL.md")).unwrap(),
            place(&global).id
        );
    }

    #[test]
    fn installation_diagnostics_keep_copies_and_links_in_their_selected_targets() {
        use std::{fs, os::unix::fs::symlink};

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("repo")).unwrap();
        let name = "guide";
        repo.create(name).unwrap();
        let source = repo.source(name).unwrap();
        let clean = "---\nname: guide\ndescription: Check working notes for release.\n---\n\n한글 설명\nReady.\n";
        fs::write(source.join("SKILL.md"), clean).unwrap();
        let mut projects = Vec::new();
        for folder in ["A", "B"] {
            let project = root.join(folder);
            fs::create_dir(&project).unwrap();
            let placement = target(&repo, &Scope::Project(project), ProjectClient::Codex).unwrap();
            let selection = Selection::new(&repo, &placement, name, name).unwrap();
            repo.apply(&selection, "copy", false).unwrap();
            projects.push(placement);
        }
        let a = projects[0].path(name).unwrap();
        let b = projects[1].path(name).unwrap();
        let broken = clean.replace("Ready.", "See references/missing.md");
        fs::write(a.join("SKILL.md"), &broken).unwrap();
        assert!(
            inspect_installation(&repo, &projects[0], name)
                .unwrap()
                .report
                .unwrap()
                .findings
                .iter()
                .any(|finding| finding.category == "Reference" && finding.line == Some(7))
        );
        let report = inspect_installation(&repo, &projects[1], name).unwrap();
        assert_eq!(report.installation_path, b.to_str().unwrap());
        assert!(report.report.unwrap().findings.is_empty());
        assert!(
            SkillSourceDiagnostics::scan(source.clone(), name)
                .unwrap()
                .report
                .findings
                .is_empty()
        );
        assert_eq!(fs::read_to_string(a.join("SKILL.md")).unwrap(), broken);

        let global = Scope::Global(root.join("home"));
        let codex = target(&repo, &global, ProjectClient::Codex).unwrap();
        let selection = Selection::new(&repo, &codex, name, name).unwrap();
        repo.apply(&selection, "symlink", false).unwrap();
        fs::write(source.join("SKILL.md"), &broken).unwrap();
        let report = inspect_installation(&repo, &codex, name).unwrap();
        assert_eq!(
            report.installation_path,
            codex.path(name).unwrap().to_str().unwrap()
        );
        assert_eq!(report.destination.as_deref(), source.to_str());
        assert!(
            report
                .report
                .unwrap()
                .findings
                .iter()
                .any(|finding| finding.line == Some(7))
        );

        let claude = target(&repo, &global, ProjectClient::Claude).unwrap();
        fs::create_dir_all(&claude.root).unwrap();
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("SKILL.md"), broken).unwrap();
        symlink(&outside, claude.path(name).unwrap()).unwrap();
        let unmanaged = inspect_installation(&repo, &claude, name).unwrap();
        assert_eq!(unmanaged.destination.as_deref(), outside.to_str());
        assert!(
            unmanaged
                .report
                .err()
                .unwrap()
                .to_string()
                .contains("ownership")
        );
        symlink("missing-folder", claude.path("broken").unwrap()).unwrap();
        let broken = inspect_installation(&repo, &claude, "broken").unwrap();
        assert!(broken.report.err().unwrap().to_string().contains("missing"));
        let removed = inspect_installation(&repo, &claude, "removed").unwrap();
        assert_eq!(
            removed.installation_path,
            claude.path("removed").unwrap().to_str().unwrap()
        );
        assert!(removed.report.is_err());
    }

    #[test]
    fn copy_codex_invocation_uses_the_installed_path_and_validates_before_copying() {
        use std::{cell::RefCell, fs};

        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&base.join("Library")).unwrap();
        let scope = Scope::Global(base.join("시험 Home"));
        let codex = target(&repo, &scope, ProjectClient::Codex).unwrap();
        let claude = target(&repo, &scope, ProjectClient::Claude).unwrap();
        let clipboard = RefCell::new("original".to_string());
        let write = |text: &str| {
            clipboard.replace(text.to_string());
            Ok(())
        };
        for (name, mode) in [("copy-guide", "copy"), ("link-guide", "symlink")] {
            repo.create(name).unwrap();
            let selection = Selection::new(&repo, &codex, name, name).unwrap();
            repo.apply(&selection, mode, false).unwrap();
            copy_codex_invocation(&repo, &codex, name, write).unwrap();
            assert!(clipboard.borrow().ends_with(&format!(
                "<{}/SKILL.md>",
                codex.path(name).unwrap().display()
            )));
            let inventory = list(&repo, &scope, Profile::Personal, ProjectClient::Codex).unwrap();
            assert!(
                inventory
                    .skills
                    .iter()
                    .find(|item| item.name == name)
                    .unwrap()
                    .codex_invocation
            );
        }
        let before = clipboard.borrow().clone();
        fs::remove_dir_all(repo.source("link-guide").unwrap()).unwrap();
        assert!(copy_codex_invocation(&repo, &codex, "link-guide", write).is_err());
        fs::remove_dir_all(codex.path("copy-guide").unwrap()).unwrap();
        assert!(copy_codex_invocation(&repo, &codex, "copy-guide", write).is_err());
        let selection = Selection::new(&repo, &claude, "copy-guide", "copy-guide").unwrap();
        repo.apply(&selection, "copy", false).unwrap();
        assert!(copy_codex_invocation(&repo, &claude, "copy-guide", write).is_err());
        assert_eq!(*clipboard.borrow(), before);

        let mut workspaces = Workspaces::default();
        let request = SkillScopeRequest {
            id: None,
            client: ProjectClient::Codex,
            revision: 0,
            generation: 0,
            repository: repo.root.display().to_string(),
            target_path: codex.root.display().to_string(),
        };
        workspaces.global_skills.advance(1);
        assert!(
            request
                .context(&mut workspaces)
                .err()
                .unwrap()
                .to_string()
                .contains("Skills view changed")
        );
        assert!(request.check_target(&claude).is_err());
    }

    #[test]
    fn skills_list_keeps_link_diagnostics_with_the_selected_scope_and_client() {
        use std::{fs, os::unix::fs::symlink};

        let fixture = tempfile::tempdir().unwrap();
        let repo = Repository::at(&fixture.path().join("main")).unwrap();
        repo.create("guide").unwrap();
        let project = fixture.path().canonicalize().unwrap().join("workspace");
        fs::create_dir(&project).unwrap();
        let scopes = [
            Scope::Global(fixture.path().join("home")),
            Scope::Project(project),
        ];
        for (scope_index, scope) in scopes.iter().enumerate() {
            for client in [ProjectClient::Codex, ProjectClient::Claude] {
                let target = target(&repo, scope, client).unwrap();
                fs::create_dir_all(&target.root).unwrap();
                let path = target.path("guide").unwrap();
                let destination = format!("missing-{scope_index}-{client:?}");
                symlink(&destination, &path).unwrap();
                symlink("looped", target.path("looped").unwrap()).unwrap();
                symlink(
                    repo.source("guide").unwrap(),
                    target.path("normal").unwrap(),
                )
                .unwrap();
                let inventory = list(&repo, scope, Profile::Personal, client).unwrap();
                let serialized = serde_json::to_value(inventory).unwrap();
                let rows = serialized["skills"].as_array().unwrap();
                let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
                assert_eq!(row("guide")["state"], "Broken link");
                assert_eq!(row("guide")["reconnect"], true);
                assert_eq!(
                    row("guide")["link"]["installation_path"],
                    path.to_str().unwrap()
                );
                assert_eq!(row("guide")["link"]["destination"], destination);
                assert_eq!(row("guide")["link"]["target"], "missing");
                for action in ["install", "remove", "sync", "backup"] {
                    assert_eq!(row("guide")[action], false);
                }
                assert!(row("guide")["name_sync"].is_null());
                assert!(row("guide")["conversion"].is_null());
                assert_eq!(row("looped")["link"]["target"], "unknown");
                assert_eq!(row("normal")["link"]["target"], "exists");
                assert_eq!(row("normal")["reconnect"], false);
                assert_eq!(row("looped")["reconnect"], false);
                let change = prepare(&repo, scope, client, "guide", Action::ReconnectLink).unwrap();
                assert_eq!(
                    change.reconnect.as_ref().unwrap().old_destination,
                    destination
                );
                assert_eq!(fs::read_link(&path).unwrap().to_str().unwrap(), destination);
                change.commit(&repo, scope).unwrap();
                assert_eq!(fs::read_link(&path).unwrap(), repo.source("guide").unwrap());
                assert_eq!(
                    list(&repo, scope, Profile::Personal, client)
                        .unwrap()
                        .skills[0]
                        .state,
                    "Linked"
                );
            }
        }
    }

    #[test]
    fn saves_only_the_opened_skill_source() {
        use std::fs;

        let fixture = tempfile::tempdir().unwrap();
        let personal = Repository::at(&fixture.path().join("personal")).unwrap();
        let work = Repository::at(&fixture.path().join("work")).unwrap();
        let name = "review-notes";
        let path = Path::new("references/guide.md");
        for (repo, text) in [(&personal, "개인\r\n"), (&work, "업무\r\n")] {
            repo.create(name).unwrap();
            let file = repo.source(name).unwrap().join(path);
            fs::create_dir(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let mut state = Workspaces::default();
        let opened = state
            .open_skill_source(name, path, &personal.root, 0, configured)
            .unwrap();
        state
            .save_skill_source(opened.id, "개인 수정\n", None, false, configured)
            .unwrap();
        assert_eq!(
            fs::read_to_string(personal.source(name).unwrap().join(path)).unwrap(),
            "개인 수정\r\n"
        );
        assert_eq!(
            fs::read_to_string(work.source(name).unwrap().join(path)).unwrap(),
            "업무\r\n"
        );
    }

    #[test]
    fn skill_source_save_rechecks_review_and_recovers_from_write_failure() {
        use std::fs;

        let fixture = tempfile::tempdir().unwrap();
        let repo = Repository::at(fixture.path()).unwrap();
        repo.create("guide").unwrap();
        let path = Path::new("SKILL.md");
        let file = repo.source("guide").unwrap().join(path);
        let mut state = Workspaces::default();
        let configured = |_| Ok(repo.clone());
        let id = state
            .open_skill_source("guide", path, &repo.root, 0, configured)
            .unwrap()
            .id;
        let mine = "편집본\n";
        let mut save = |reviewed, load_disk| {
            state.save_skill_source(id, mine, reviewed, load_disk, configured)
        };
        fs::write(&file, "외부 수정\n").unwrap();
        assert!(
            matches!(save(None, false).unwrap(), EditorChange::Conflict { disk } if disk == "외부 수정\n")
        );
        fs::write(&file, "두 번째 외부 수정\n").unwrap();
        for load_disk in [false, true] {
            assert!(matches!(
                save(Some("외부 수정\n"), load_disk).unwrap(),
                EditorChange::Conflict { disk } if disk == "두 번째 외부 수정\n"
            ));
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), "두 번째 외부 수정\n");
        assert!(matches!(
            save(Some("두 번째 외부 수정\n"), true).unwrap(),
            EditorChange::Saved { text, .. } if text == "두 번째 외부 수정\n"
        ));
        let permissions = fs::metadata(&file).unwrap().permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&file, read_only).unwrap();
        assert!(
            save(None, false)
                .err()
                .unwrap()
                .to_string()
                .contains("read-only")
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "두 번째 외부 수정\n");
        fs::set_permissions(&file, permissions).unwrap();
        assert!(matches!(save(None, false).unwrap(), EditorChange::Saved { text, .. } if text == mine));
        assert_eq!(fs::read_to_string(&file).unwrap(), mine);
    }

    #[test]
    fn skill_source_save_rejects_removed_files_links_and_stale_targets() {
        use std::{fs, os::unix::fs::symlink};

        let fixture = tempfile::tempdir().unwrap();
        let personal = Repository::at(&fixture.path().join("personal")).unwrap();
        let work = Repository::at(&fixture.path().join("work")).unwrap();
        let path = Path::new("SKILL.md");
        for repo in [&personal, &work] {
            repo.create("guide").unwrap();
        }
        let file = personal.source("guide").unwrap().join(path);
        let outside = work.source("guide").unwrap().join(path);
        let original = fs::read(&file).unwrap();
        let mut state = Workspaces::default();
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let id = state
            .open_skill_source("guide", path, &personal.root, 0, configured)
            .unwrap()
            .id;
        assert!(
            state
                .save_skill_source(id, "changed", None, false, |_| Ok(work.clone()))
                .is_err()
        );
        fs::remove_file(&file).unwrap();
        assert!(
            state
                .save_skill_source(id, "changed", None, false, configured)
                .is_err()
        );
        assert!(!file.exists());
        symlink(&outside, &file).unwrap();
        assert!(
            state
                .save_skill_source(id, "changed", None, false, configured)
                .is_err()
        );
        assert_eq!(fs::read_link(&file).unwrap(), outside);
        fs::remove_file(&file).unwrap();
        fs::write(&file, &original).unwrap();
        state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert!(
            state
                .save_skill_source(id, "changed", None, false, configured)
                .is_err()
        );
        let revision = state.skill_repository_revision;
        state
            .open_skill_source("guide", path, &work.root, revision, configured)
            .unwrap();
        assert!(
            state
                .save_skill_source(id, "changed", None, false, configured)
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(fs::read(&outside).unwrap(), original);
    }

    #[test]
    fn source_diagnostics_report_the_selected_repository_and_refuse_stale_edits() {
        use std::fs;

        let fixture = tempfile::tempdir().unwrap();
        let personal = Repository::at(&fixture.path().join("personal")).unwrap();
        let work = Repository::at(&fixture.path().join("work")).unwrap();
        let name = "guide";
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let mut state = Workspaces::default();
        let personal_path = personal.source(name).unwrap();
        let work_path = work.source(name).unwrap();
        let header = "---\nname: guide\ndescription: Check working notes for release.\n---\n\n";
        let broken = format!("{header}한글 설명\nSee references/missing.md\n");
        for (path, contents) in [
            (&personal_path, broken.clone()),
            (&work_path, format!("{header}업무 원본\n")),
        ] {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join("SKILL.md"), contents).unwrap();
        }
        fs::write(personal_path.join("asset.bin"), [0, 1]).unwrap();

        let root = state
            .checked_skill_source(name, &personal.root, 0, configured)
            .unwrap();
        let expected = analysis::analyze(&root, name).unwrap();
        let report = SkillSourceDiagnostics::scan(root, name).unwrap();
        assert_eq!(report.path, personal_path);
        assert_eq!(report.report.risk, format!("{:?}", expected.risk));
        assert_eq!(report.report.findings.len(), 2);
        for (result, finding) in report.report.findings.iter().zip(expected.findings) {
            assert_eq!(result.risk, format!("{:?}", finding.risk));
            assert_eq!(result.category, finding.category);
            assert_eq!(result.path, finding.path.display().to_string());
            assert_eq!(result.message, finding.message.to_string());
            assert_eq!(result.text.key, finding.message.key);
        }
        assert!(
            report
                .report
                .findings
                .iter()
                .any(|f| f.category == "Skipped" && f.line.is_none())
        );
        assert!(
            report
                .report
                .findings
                .iter()
                .any(|f| f.category == "Reference" && f.line == Some(7))
        );
        assert_eq!(
            fs::read_to_string(personal_path.join("SKILL.md")).unwrap(),
            broken
        );

        state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert!(
            state
                .checked_skill_source(name, &personal.root, 0, configured)
                .is_err()
        );
        assert!(
            state
                .open_skill_source(name, Path::new("SKILL.md"), &personal.root, 0, configured)
                .is_err()
        );
        let revision = state.skill_repository_revision;
        let root = state
            .checked_skill_source(name, &work.root, revision, configured)
            .unwrap();
        let report = SkillSourceDiagnostics::scan(root.clone(), name).unwrap();
        assert!(report.report.findings.is_empty());
        fs::remove_dir_all(&work_path).unwrap();
        assert!(SkillSourceDiagnostics::scan(root, name).is_err());
    }

    #[test]
    fn reads_skill_source_files_from_the_selected_profile() {
        use std::{fs, os::unix::fs::symlink};

        let fixture = tempfile::tempdir().unwrap();
        let personal = Repository::at(&fixture.path().join("personal")).unwrap();
        let work = Repository::at(&fixture.path().join("work")).unwrap();
        let name = "review-notes";
        let manifest = Path::new("SKILL.md");
        let guide = Path::new("references/guide.md");
        for (repo, text) in [(&personal, "개인 원본"), (&work, "업무 원본")] {
            repo.create(name).unwrap();
            let folder = repo.source(name).unwrap();
            fs::write(folder.join(manifest), format!("# {text}\r\n\r\n본문\r\n")).unwrap();
            fs::create_dir(folder.join("references")).unwrap();
            fs::write(folder.join(guide), format!("{text}의 안내\n둘째 줄\n")).unwrap();
        }
        let folder = work.source(name).unwrap();
        fs::write(folder.join("binary"), b"\0").unwrap();
        let personal_manifest = personal.source(name).unwrap().join(manifest);
        symlink(&personal_manifest, folder.join("outside.md")).unwrap();
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let mut state = Workspaces::default();
        state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        let revision = state.skill_repository_revision;
        let index_before = fs::read(work.root.join(".sponzey/index.json")).unwrap();

        let source = state
            .list_skill_source(name, &work.root, revision, configured)
            .unwrap();
        assert_eq!(source.path, folder);
        assert!(source.files.contains(&manifest.into()));
        assert!(source.files.contains(&guide.into()));
        assert!(!source.files.contains(&PathBuf::from("outside.md")));
        let mut read = |path: &Path| {
            state
                .open_skill_source(name, path, &work.root, revision, configured)
                .map(|opened| opened.text)
        };
        assert_eq!(read(manifest).unwrap(), "# 업무 원본\n\n본문\n");
        assert_eq!(read(guide).unwrap(), "업무 원본의 안내\n둘째 줄\n");
        for invalid in [
            Path::new("../SKILL.md"),
            &personal_manifest,
            Path::new("outside.md"),
            Path::new("binary"),
            Path::new(".sponzey-source.json"),
        ] {
            assert!(read(invalid).is_err(), "{}", invalid.display());
        }
        fs::rename(folder.join(guide), folder.join("moved-guide.md")).unwrap();
        assert!(read(guide).is_err());
        assert_eq!(
            fs::read(folder.join(manifest)).unwrap(),
            "# 업무 원본\r\n\r\n본문\r\n".as_bytes()
        );
        assert_eq!(
            fs::read(work.root.join(".sponzey/index.json")).unwrap(),
            index_before
        );

        state.switch_profile(Profile::Personal, |_| Ok(())).unwrap();
        assert!(
            state
                .open_skill_source(name, manifest, &work.root, revision, configured)
                .is_err()
        );
        assert!(
            state
                .list_skill_source(
                    name,
                    &work.root,
                    state.skill_repository_revision,
                    configured
                )
                .is_err()
        );
        assert_eq!(
            state
                .open_skill_source(
                    name,
                    manifest,
                    &personal.root,
                    state.skill_repository_revision,
                    configured
                )
                .unwrap()
                .text,
            "# 개인 원본\n\n본문\n",
        );
    }

    #[test]
    fn imports_only_the_selected_github_skill_into_work() {
        use std::{fs, process::Command};

        const FOLDER_ENV: &str = "BURIM_GITHUB_IMPORT_TEST_FOLDER";
        const URL: &str = "https://github.com/test-burim/skill-fixture";
        if let Some(folder) = std::env::var_os(FOLDER_ENV) {
            let root = PathBuf::from(folder);
            let personal = Repository::at(&root.join("personal")).unwrap();
            let work = Repository::at(&root.join("work")).unwrap();
            let configured = |profile| match profile {
                Profile::Personal => Ok(personal.clone()),
                Profile::Work => Ok(work.clone()),
            };
            let mut state = Workspaces::default();
            state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
            let revision = state.skill_repository_revision;
            let before = work.index().unwrap();

            let discover = |state: &mut Workspaces, request| {
                state
                    .begin_github_lookup(request, &work.root, revision, configured)
                    .unwrap();
                state
                    .finish_github_lookup(request, discover_github(URL).unwrap(), configured)
                    .unwrap()
            };
            let candidates = discover(&mut state, 1);
            assert_eq!(candidates, ["skills/release-notes", "skills/review-notes"]);
            assert_eq!(work.index().unwrap(), before);
            assert!(work.inventory().unwrap().sources.is_empty());
            state.cancel_github_lookup(1);
            assert!(state.import_github_skill(1, 1, configured).is_err());
            assert_eq!(work.index().unwrap(), before);

            discover(&mut state, 2);
            discover(&mut state, 3);
            assert!(state.import_github_skill(2, 1, configured).is_err());
            let result = state.import_github_skill(3, 1, configured).unwrap();
            assert_eq!(result.name, "review-notes");
            let reopened = Repository::at(&work.root).unwrap();
            assert_eq!(reopened.inventory().unwrap().sources, ["review-notes"]);
            assert_eq!(
                fs::read_to_string(result.path.join("guide.md")).unwrap(),
                "review-notes"
            );
            assert!(
                fs::read_to_string(result.path.join(".sponzey-source.json"))
                    .unwrap()
                    .contains(URL)
            );
            let after = reopened.index().unwrap().unwrap();
            assert_eq!(after["sources"].as_array().unwrap().len(), 1);
            assert_eq!(
                after["sources"][0]["sourcePath"],
                serde_json::json!(result.path)
            );

            discover(&mut state, 4);
            assert!(state.import_github_skill(4, 2, configured).is_err());
            discover(&mut state, 5);
            state.switch_profile(Profile::Personal, |_| Ok(())).unwrap();
            assert!(state.import_github_skill(5, 0, configured).is_err());
            assert_eq!(reopened.index().unwrap(), Some(after));
            assert!(personal.inventory().unwrap().sources.is_empty());
            return;
        }

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let remote = root.join("upstream");
        fs::create_dir(&remote).unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&remote)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-b", "main"]);
        for name in ["release-notes", "review-notes"] {
            let folder = remote.join("skills").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
            fs::write(folder.join("guide.md"), name).unwrap();
        }
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@invalid",
            "commit",
            "-m",
            "skills",
        ]);
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "project_skills::tests::imports_only_the_selected_github_skill_into_work",
            ])
            .env(FOLDER_ENV, &root)
            .env("GIT_CONFIG_COUNT", "1")
            .env(
                "GIT_CONFIG_KEY_0",
                format!("url.file://{}.insteadOf", remote.display()),
            )
            .env("GIT_CONFIG_VALUE_0", format!("{URL}.git"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    #[test]
    fn creates_a_skill_in_the_selected_profiles_repository() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let personal = Repository::at(&root.join("personal")).unwrap();
        let work = Repository::at(&root.join("work")).unwrap();
        personal.create("personal-notes").unwrap();
        let personal_before = personal.index().unwrap();
        let personal_source_before = personal.source_stamp("personal-notes").unwrap();
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let mut workspaces = Workspaces::default();
        workspaces
            .switch_profile(Profile::Work, |_| Ok(()))
            .unwrap();
        let revision = workspaces.skill_repository_revision;
        let created = workspaces
            .create_skill("review-notes", &work.root, revision, configured)
            .unwrap();
        let reopened = Repository::at(&work.root).unwrap();
        assert_eq!(created.name, "review-notes");
        assert_eq!(created.path, reopened.source("review-notes").unwrap());
        let manifest = std::fs::read_to_string(created.path.join("SKILL.md")).unwrap();
        assert!(manifest.lines().any(|line| line == "name: review-notes"));
        assert!(manifest.lines().any(|line| line == "# review-notes"));
        assert!(manifest.contains("description: Describe when to use this skill."));
        let index = reopened.index().unwrap().unwrap();
        let entries = index["sources"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["sourceName"], "review-notes");
        assert_eq!(entries[0]["sourcePath"], serde_json::json!(created.path));
        let stamp = reopened.source_stamp("review-notes").unwrap();

        for (name, error) in [
            ("team/review", "Invalid skill name"),
            ("review-notes", "Source already exists"),
        ] {
            let result = workspaces.create_skill(name, &work.root, revision, configured);
            assert!(matches!(result, Err(message) if message.to_string().contains(error)));
        }
        let wrong_repository =
            workspaces.create_skill("release-notes", &personal.root, revision, configured);
        assert!(
            matches!(wrong_repository, Err(message) if message.to_string().contains("Main Repository changed"))
        );
        workspaces
            .switch_profile(Profile::Personal, |_| Ok(()))
            .unwrap();
        let stale = workspaces.create_skill("release-notes", &work.root, revision, configured);
        assert!(
            matches!(stale, Err(message) if message.to_string().contains("Profile or Main Repository changed"))
        );
        assert_eq!(reopened.index().unwrap(), Some(index));
        assert_eq!(reopened.source_stamp("review-notes").unwrap(), stamp);
        assert_eq!(reopened.inventory().unwrap().sources, ["review-notes"]);
        assert!(!work.root.join("skills/team").exists());
        assert_eq!(personal.index().unwrap(), personal_before);
        assert_eq!(
            personal.source_stamp("personal-notes").unwrap(),
            personal_source_before
        );
        assert_eq!(personal.inventory().unwrap().sources, ["personal-notes"]);
    }

    #[test]
    fn exports_only_the_selected_profile_and_rejects_stale_destinations() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let personal = Repository::at(&root.join("personal")).unwrap();
        let work = Repository::at(&root.join("work")).unwrap();
        let name = "review-notes";
        let file = Path::new("references/guide.md");
        for (repo, body) in [(&personal, "개인용\n"), (&work, "업무용\n")] {
            repo.create(name).unwrap();
            let path = repo.source(name).unwrap().join(file);
            std::fs::create_dir(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Ok(work.clone()),
        };
        let mut state = Workspaces::default();
        let revision = state.skill_repository_revision;
        let archive = root.join("guide.json");
        state
            .export_skill_archive(&archive, name, &personal.root, revision, configured)
            .unwrap();
        let bytes = std::fs::read(&archive).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["format"], "sponzey-skill-archive-v1");
        assert_eq!(json["skillName"], name);
        assert_eq!(json["files"]["references/guide.md"], "개인용\n");
        assert!(
            state
                .export_skill_archive(&archive, name, &personal.root, revision, configured)
                .is_err()
        );
        assert_eq!(std::fs::read(&archive).unwrap(), bytes);

        let inside = personal.source(name).unwrap().join("archive.json");
        assert!(
            state
                .export_skill_archive(&inside, name, &personal.root, revision, configured)
                .is_err()
        );
        assert!(!inside.exists());
        let before = [
            personal.source_stamp(name).unwrap(),
            work.source_stamp(name).unwrap(),
        ];
        let stale = root.join("stale.json");
        assert!(
            state
                .export_skill_archive(&stale, name, &personal.root, revision, |_| Ok(work.clone()))
                .unwrap_err()
                .to_string()
                .contains("Main Repository changed")
        );
        state.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert!(
            state
                .export_skill_archive(&stale, name, &personal.root, revision, configured)
                .unwrap_err()
                .to_string()
                .contains("Profile or Main Repository changed")
        );
        let work_revision = state.skill_repository_revision;
        state
            .choose_repository(&personal.root, Some(&work), |_| Ok(()))
            .unwrap();
        assert!(
            state
                .export_skill_archive(&stale, name, &work.root, work_revision, |_| Ok(
                    personal.clone()
                ))
                .unwrap_err()
                .to_string()
                .contains("Profile or Main Repository changed")
        );
        assert!(!stale.exists());
        assert_eq!(
            [
                personal.source_stamp(name).unwrap(),
                work.source_stamp(name).unwrap()
            ],
            before
        );
    }

    #[test]
    fn imports_exported_archive_into_the_selected_profiles_repository() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let work = root.join("work");
        let personal = Repository::at(&root.join("personal")).unwrap();
        personal.create("review-notes").unwrap();
        let source = personal.source("review-notes").unwrap();
        std::fs::create_dir(source.join("references")).unwrap();
        std::fs::write(source.join("references/guide.md"), "참조\n").unwrap();
        let archive = root.join("export.json");
        personal.export("review-notes", &archive).unwrap();
        let original = personal.source_stamp("review-notes").unwrap();
        let personal_index = personal.index().unwrap();
        let configured = |profile| match profile {
            Profile::Personal => Ok(personal.clone()),
            Profile::Work => Repository::at(&work),
        };
        let mut workspaces = Workspaces::default();
        workspaces
            .switch_profile(Profile::Work, |_| Ok(()))
            .unwrap();
        let revision = workspaces.skill_repository_revision;
        let name = Repository::archive_name(&archive).unwrap();
        let imported = workspaces
            .import_skill_archive(&archive, &name, &work, revision, configured)
            .unwrap();
        let repo = Repository::at(&work).unwrap();
        assert_eq!(imported.name, "review-notes");
        assert_eq!(imported.path, repo.source("review-notes").unwrap());
        for file in ["SKILL.md", "references/guide.md"] {
            assert_eq!(
                std::fs::read(imported.path.join(file)).unwrap(),
                std::fs::read(source.join(file)).unwrap()
            );
        }
        assert_eq!(repo.inventory().unwrap().sources, ["review-notes"]);
        let index = repo.index().unwrap().unwrap();
        assert_eq!(index["sources"].as_array().unwrap().len(), 1);
        assert_eq!(index["sources"][0]["sourceName"], "review-notes");

        let duplicate =
            workspaces.import_skill_archive(&archive, &name, &work, revision, configured);
        assert!(
            duplicate
                .err()
                .unwrap()
                .to_string()
                .contains("already exists: review-notes")
        );
        let moved = workspaces.import_skill_archive(
            &archive,
            "review-copy",
            &personal.root,
            revision,
            configured,
        );
        assert!(
            moved
                .err()
                .unwrap()
                .to_string()
                .contains("Main Repository changed")
        );
        workspaces
            .switch_profile(Profile::Personal, |_| Ok(()))
            .unwrap();
        let stale =
            workspaces.import_skill_archive(&archive, "review-copy", &work, revision, configured);
        assert!(
            stale
                .err()
                .unwrap()
                .to_string()
                .contains("Profile or Main Repository changed")
        );
        assert_eq!(repo.index().unwrap(), Some(index));
        assert_eq!(repo.inventory().unwrap().sources, ["review-notes"]);
        assert_eq!(personal.index().unwrap(), personal_index);
        assert_eq!(personal.source_stamp("review-notes").unwrap(), original);
    }

    #[test]
    fn rejects_invalid_skill_archives_and_allows_a_valid_retry() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("work")).unwrap();
        repo.create("review-notes").unwrap();
        let index = repo.index().unwrap();
        let stamp = repo.source_stamp("review-notes").unwrap();
        let exported = root.join("export.json");
        repo.export("review-notes", &exported).unwrap();
        let input = root.join("input.json");
        let workspaces = Workspaces::default();
        let configured = |_| Ok(repo.clone());
        let revision = workspaces.skill_repository_revision;

        std::fs::write(&input, "{broken").unwrap();
        assert!(
            Repository::archive_name(&input)
                .unwrap_err()
                .to_string()
                .contains("Cannot read skill archive")
        );
        std::fs::write(&input, r#"{"format":"sponzey-skill-archive-v2"}"#).unwrap();
        assert_eq!(
            Repository::archive_name(&input).unwrap_err().to_string(),
            "Unknown Sponzey archive format."
        );
        std::fs::write(
            &input,
            r#"{"format":"sponzey-skill-archive-v1","files":{"references/guide.md":"companion"}}"#,
        )
        .unwrap();
        assert!(
            workspaces
                .import_skill_archive(&input, "review-copy", &repo.root, revision, configured)
                .is_err()
        );
        assert_eq!(repo.index().unwrap(), index);
        assert_eq!(repo.source_stamp("review-notes").unwrap(), stamp);
        assert!(!repo.source("review-copy").unwrap().exists());

        let imported = workspaces
            .import_skill_archive(&exported, "review-copy", &repo.root, revision, configured)
            .unwrap();
        assert_eq!(imported.name, "review-copy");
        assert_eq!(
            repo.inventory().unwrap().sources,
            ["review-copy", "review-notes"]
        );
        assert_eq!(repo.source_stamp("review-notes").unwrap(), stamp);
    }

    #[test]
    fn imports_one_local_skill_into_the_selected_profiles_repository() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let work = root.join("work");
        let personal = root.join("personal");
        let input = root.join("review-notes");
        let manifest = "A local skill";
        std::fs::create_dir_all(input.join("references")).unwrap();
        std::fs::write(input.join("SKILL.md"), manifest).unwrap();
        std::fs::write(input.join("references/guide.md"), "companion").unwrap();
        let configured = |profile| {
            Repository::at(match profile {
                Profile::Personal => &personal,
                Profile::Work => &work,
            })
        };
        let mut workspaces = Workspaces::default();
        workspaces
            .switch_profile(Profile::Work, |_| Ok(()))
            .unwrap();
        let revision = workspaces.skill_repository_revision;
        let imported = workspaces
            .import_skill_folder(&input, &work, revision, configured)
            .unwrap();
        let repo = Repository::at(&work).unwrap();
        let source = repo.source("review-notes").unwrap();
        assert_eq!(imported.name, "review-notes");
        assert_eq!(imported.path, source);
        assert_eq!(
            std::fs::read_to_string(source.join("SKILL.md")).unwrap(),
            manifest
        );
        assert_eq!(
            std::fs::read_to_string(source.join("references/guide.md")).unwrap(),
            "companion"
        );
        assert_eq!(repo.inventory().unwrap().sources, ["review-notes"]);
        let index = work.join(".sponzey/index.json");
        let before = std::fs::read(&index).unwrap();
        assert_eq!(
            repo.index().unwrap().unwrap()["sources"][0]["sourceName"],
            "review-notes"
        );
        let origin: serde_json::Value =
            serde_json::from_slice(&std::fs::read(source.join(".sponzey-source.json")).unwrap())
                .unwrap();
        assert_eq!(origin["origin"]["type"], "local");
        assert_eq!(origin["origin"]["sourcePath"], input.to_str().unwrap());

        let parent = root.join("container");
        std::fs::create_dir_all(parent.join("nested")).unwrap();
        std::fs::write(parent.join("nested/SKILL.md"), manifest).unwrap();
        let missing = workspaces.import_skill_folder(&parent, &work, revision, configured);
        assert!(missing.err().unwrap().to_string().contains("SKILL.md"));
        let duplicate = workspaces.import_skill_folder(&input, &work, revision, configured);
        assert!(
            duplicate
                .err()
                .unwrap()
                .to_string()
                .contains("already exists: review-notes")
        );
        let moved = workspaces.import_skill_folder(&parent, &personal, revision, configured);
        assert!(
            moved
                .err()
                .unwrap()
                .to_string()
                .contains("Main Repository changed")
        );
        workspaces
            .switch_profile(Profile::Personal, |_| Ok(()))
            .unwrap();
        let stale = workspaces.import_skill_folder(&parent, &work, revision, configured);
        assert!(
            stale
                .err()
                .unwrap()
                .to_string()
                .contains("Profile or Main Repository changed")
        );
        assert_eq!(std::fs::read(index).unwrap(), before);
        assert!(!personal.exists());
        assert_eq!(repo.inventory().unwrap().sources, ["review-notes"]);
    }

    #[test]
    fn source_rename_guards_the_preview_and_repairs_only_the_confirmed_installation() {
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        repo.create("guide").unwrap();
        repo.create("occupied").unwrap();
        let source = repo.source("guide").unwrap();
        fs::write(source.join("notes.md"), "original").unwrap();
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let global = Scope::Global(root.clone());
        let project_a = Scope::Project(a.clone());
        let project_b = Scope::Project(b.clone());
        let codex = ProjectClient::Codex;
        let claude = ProjectClient::Claude;
        for (scope, client, action) in [
            (&global, codex, Action::Install),
            (&global, claude, Action::InstallLink),
            (&project_a, claude, Action::Install),
            (&project_b, codex, Action::InstallLink),
        ] {
            prepare(&repo, scope, client, "guide", action)
                .unwrap()
                .commit(&repo, scope)
                .unwrap();
        }
        let global_copy = target(&repo, &global, codex).unwrap();
        let global_link = target(&repo, &global, claude).unwrap();
        let a_target = target(&repo, &project_a, claude).unwrap();
        let b_target = target(&repo, &project_b, codex).unwrap();
        let a_file = a_target.path("guide").unwrap().join("notes.md");
        fs::write(&a_file, "keep this edit").unwrap();
        let record_path = repo.root.join(".sponzey/global-enrollments.json");
        let index_path = repo.root.join(".sponzey/index.json");
        let registration = fs::read(&record_path).unwrap();
        let index = fs::read(&index_path).unwrap();
        let opened = [(1, a)];
        let rename = |name: &str| {
            SourceRename::prepare(&repo, root.clone(), opened.to_vec(), "guide", name.into())
        };
        assert!(
            rename("occupied")
                .err()
                .unwrap()
                .to_string()
                .contains(&repo.source("occupied").unwrap().display().to_string())
        );
        let collision = global_copy.path("atlas").unwrap();
        fs::create_dir(&collision).unwrap();
        assert!(
            rename("atlas")
                .err()
                .unwrap()
                .to_string()
                .contains(&collision.display().to_string())
        );
        fs::remove_dir(&collision).unwrap();
        let (stale, impact) = rename("atlas").unwrap();
        assert_eq!(impact.len(), 3);
        assert_eq!(
            impact
                .iter()
                .filter(|p| p.deferred_reason.is_none())
                .count(),
            2
        );
        assert!(
            impact
                .iter()
                .any(|p| p.old_path == a_target.path("guide").unwrap()
                    && p.deferred_reason == Some("Copy changed"))
        );
        let (scope_stale, _) = rename("atlas").unwrap();
        assert!(
            scope_stale
                .commit(&repo, root.clone(), &[(2, b)])
                .unwrap_err()
                .to_string()
                .contains("open workspaces changed")
        );
        fs::write(&a_file, "later edit").unwrap();
        assert!(
            stale
                .commit(&repo, root.clone(), &opened)
                .unwrap_err()
                .to_string()
                .contains("Changed since selection")
        );
        assert!(source.is_dir());
        assert!(!collision.exists());
        assert_eq!(fs::read(&record_path).unwrap(), registration);
        assert_eq!(fs::read(&index_path).unwrap(), index);

        let (denied, _) = rename("atlas").unwrap();
        let records_dir = index_path.parent().unwrap();
        let original = fs::metadata(records_dir).unwrap().permissions();
        fs::set_permissions(records_dir, fs::Permissions::from_mode(0o500)).unwrap();
        let result = denied.commit(&repo, root.clone(), &opened);
        fs::set_permissions(records_dir, original).unwrap();
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Permission denied")
        );
        assert_eq!(fs::read(&index_path).unwrap(), index);
        assert!(source.is_dir());
        assert!(!collision.exists());

        rename("atlas")
            .unwrap()
            .0
            .commit(&repo, root, &opened)
            .unwrap();
        let renamed = repo.source("atlas").unwrap();
        assert_eq!(repo.source_id("atlas").unwrap(), "guide");
        assert_eq!(
            fs::read_link(global_link.path("atlas").unwrap()).unwrap(),
            renamed
        );
        assert_eq!(
            repo.inspect(&global_copy, "atlas").unwrap().state,
            "In sync"
        );
        assert_eq!(fs::read(&record_path).unwrap(), registration);
        assert_eq!(fs::read_to_string(&a_file).unwrap(), "later edit");
        assert_eq!(
            repo.inspect(&b_target, "guide").unwrap().state,
            "Name sync pending"
        );
        let repair_link = prepare(&repo, &project_b, codex, "guide", Action::ApplyName).unwrap();
        assert!(!repair_link.name_sync.as_ref().unwrap().replaces_local_edits);
        repair_link.commit(&repo, &project_b).unwrap();
        assert_eq!(
            fs::read_link(b_target.path("atlas").unwrap()).unwrap(),
            renamed
        );
        assert!(b_target.path("guide").unwrap().symlink_metadata().is_err());
        assert_eq!(fs::read_to_string(&a_file).unwrap(), "later edit");

        let repair_copy =
            || prepare(&repo, &project_a, claude, "guide", Action::ApplyName).unwrap();
        let preview = repair_copy();
        assert!(preview.name_sync.as_ref().unwrap().replaces_local_edits);
        drop(preview);
        assert_eq!(fs::read_to_string(&a_file).unwrap(), "later edit");
        repair_copy().commit(&repo, &project_a).unwrap();
        assert!(!a_file.exists());
        let repaired = repo.inspect(&a_target, "atlas").unwrap();
        assert_eq!(repaired.state, "In sync");
        assert_eq!(
            repaired.metadata["sourceHash"],
            repaired.metadata["targetHash"]
        );
    }

    #[test]
    fn project_conversion_cancels_then_replaces_only_the_selected_copy() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: Test fixture\n---\n",
        )
        .unwrap();
        std::fs::write(source.join("guide.md"), "original").unwrap();
        let a = Scope::Project(root.join("a"));
        let b = Scope::Project(root.join("b"));
        std::fs::create_dir(root.join("a")).unwrap();
        std::fs::create_dir(root.join("b")).unwrap();
        let client = ProjectClient::Codex;
        for scope in [&a, &b] {
            prepare(&repo, scope, client, "example", Action::Install)
                .unwrap()
                .commit(&repo, scope)
                .unwrap();
        }
        let a_target = target(&repo, &a, client).unwrap();
        let a_path = a_target.path("example").unwrap();
        let b_path = target(&repo, &b, client).unwrap().path("example").unwrap();
        let before = repo.inspect(&a_target, "example").unwrap().metadata;
        std::fs::write(a_path.join("guide.md"), "local edit").unwrap();

        let change = || {
            let action = serde_json::from_str(r#""convertToLink""#).unwrap();
            prepare(&repo, &a, client, "example", action).unwrap()
        };
        let mut view = SkillView {
            pending: Some((1, PendingChange::Placement(change()))),
            ..Default::default()
        };
        assert!(view.take(1).is_some());
        assert!(view.take(1).is_none());
        assert_eq!(
            std::fs::read_to_string(a_path.join("guide.md")).unwrap(),
            "local edit"
        );
        assert_eq!(repo.inspect(&a_target, "example").unwrap().metadata, before);

        change().commit(&repo, &a).unwrap();
        assert_eq!(std::fs::read_link(a_path).unwrap(), source);
        assert!(b_path.symlink_metadata().unwrap().is_dir());
        assert_eq!(
            std::fs::read_to_string(b_path.join("guide.md")).unwrap(),
            "original"
        );
    }

    #[test]
    fn conversion_checks_snapshots_and_records_in_each_scope_and_client() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: Test fixture\n---\n",
        )
        .unwrap();
        let source_guide = source.join("guide.md");
        fs::write(&source_guide, "original").unwrap();
        let global = Scope::Global(root.clone());
        let project = Scope::Project(root.join("project"));
        fs::create_dir(root.join("project")).unwrap();
        let enrollment = repo.root.join(".sponzey/global-enrollments.json");
        let records = || {
            serde_json::from_slice::<serde_json::Value>(&fs::read(&enrollment).unwrap()).unwrap()
        };
        for scope in [&global, &project] {
            for client in [ProjectClient::Codex, ProjectClient::Claude] {
                prepare(&repo, scope, client, "example", Action::Install)
                    .unwrap()
                    .commit(&repo, scope)
                    .unwrap();
            }
        }
        for scope in [&global, &project] {
            for client in [ProjectClient::Codex, ProjectClient::Claude] {
                let installation = target(&repo, scope, client).unwrap();
                let path = installation.path("example").unwrap();
                let guide = path.join("guide.md");
                let change = |action| prepare(&repo, scope, client, "example", action);
                let listed = || {
                    list(&repo, scope, Profile::Personal, client)
                        .unwrap()
                        .skills[0]
                        .conversion
                };
                let initial_record = records();
                assert_eq!(listed(), Some(Action::ConvertToLink));
                assert!(change(Action::ConvertToCopy).is_err());
                let outdated = change(Action::ConvertToLink).unwrap();
                fs::write(&guide, "late local change").unwrap();
                assert!(
                    outdated
                        .commit(&repo, scope)
                        .unwrap_err()
                        .to_string()
                        .contains("Changed since selection")
                );
                let convert = change(Action::ConvertToLink).unwrap();
                assert!(matches!(
                    convert.source_preview.as_ref().unwrap().state,
                    "Copy changed" | "Both changed"
                ));

                if matches!(scope, Scope::Global(_)) {
                    let records_dir = enrollment.parent().unwrap();
                    let permissions = fs::metadata(records_dir).unwrap().permissions();
                    fs::set_permissions(records_dir, fs::Permissions::from_mode(0o500)).unwrap();
                    let denied = convert.commit(&repo, scope);
                    fs::set_permissions(records_dir, permissions).unwrap();
                    assert!(
                        denied
                            .unwrap_err()
                            .to_string()
                            .contains("Permission denied")
                    );
                    assert!(path.symlink_metadata().unwrap().is_dir());
                    assert_eq!(fs::read_to_string(&guide).unwrap(), "late local change");
                    assert_eq!(records(), initial_record);
                } else {
                    drop(convert);
                }
                change(Action::ConvertToLink)
                    .unwrap()
                    .commit(&repo, scope)
                    .unwrap();
                assert_eq!(fs::read_link(&path).unwrap(), source);
                let mut expected = initial_record.clone();
                if matches!(scope, Scope::Global(_)) {
                    let placement = expected["enrollments"][0]["placements"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .find(|p| p["targetId"] == installation.id)
                        .unwrap();
                    placement["applyMode"] = "symlink".into();
                }
                assert_eq!(records(), expected);
                assert_eq!(listed(), Some(Action::ConvertToCopy));

                let outdated = change(Action::ConvertToCopy).unwrap();
                let next = format!("{:?} {}", client, installation.id);
                fs::write(&source_guide, &next).unwrap();
                assert!(
                    outdated
                        .commit(&repo, scope)
                        .unwrap_err()
                        .to_string()
                        .contains("Changed since selection")
                );
                assert_eq!(fs::read_link(&path).unwrap(), source);
                assert_eq!(records(), expected);
                change(Action::ConvertToCopy)
                    .unwrap()
                    .commit(&repo, scope)
                    .unwrap();
                assert!(path.symlink_metadata().unwrap().is_dir());
                let item = repo.inspect(&installation, "example").unwrap();
                assert_eq!(item.state, "In sync");
                assert_eq!(item.metadata["sourceHash"], item.metadata["targetHash"]);
                assert!(item.metadata["sourceHash"].as_str().is_some());
                assert_eq!(records(), initial_record);
                fs::write(&source_guide, "later source change").unwrap();
                assert_eq!(fs::read_to_string(&guide).unwrap(), next);
                assert_eq!(
                    repo.inspect(&installation, "example").unwrap().state,
                    "Source changed"
                );
            }
        }
    }

    #[test]
    fn sync_copy_updates_only_the_selected_workspace() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        let manifest = "---\nname: example\ndescription: Test fixture\n---\n";
        std::fs::write(source.join("SKILL.md"), manifest).unwrap();
        std::fs::write(source.join("guide.md"), "original").unwrap();
        let global = Scope::Global(root.clone());
        let project_a = Scope::Project(root.join("a"));
        let project_b = Scope::Project(root.join("b"));
        std::fs::create_dir(root.join("a")).unwrap();
        std::fs::create_dir(root.join("b")).unwrap();
        let client = ProjectClient::Codex;
        for scope in [&global, &project_a, &project_b] {
            prepare(&repo, scope, client, "example", Action::Install)
                .unwrap()
                .commit(&repo, scope)
                .unwrap();
        }
        let updated = format!("{manifest}\nNew instructions.\n");
        std::fs::write(source.join("SKILL.md"), &updated).unwrap();
        std::fs::write(source.join("guide.md"), "updated").unwrap();
        let sync_action = serde_json::from_str(r#""syncCopy""#).unwrap();
        prepare(&repo, &project_a, client, "example", sync_action)
            .unwrap()
            .commit(&repo, &project_a)
            .unwrap();
        for (scope, expected_state, text, guide) in [
            (&project_a, "In sync", updated.as_str(), "updated"),
            (&project_b, "Source changed", manifest, "original"),
            (&global, "Source changed", manifest, "original"),
        ] {
            let installation = target(&repo, scope, client).unwrap();
            let item = repo.inspect(&installation, "example").unwrap();
            assert_eq!(item.state, expected_state);
            let path = installation.path("example").unwrap();
            assert_eq!(
                std::fs::read_to_string(path.join("SKILL.md")).unwrap(),
                text
            );
            assert_eq!(
                std::fs::read_to_string(path.join("guide.md")).unwrap(),
                guide
            );
        }
    }

    #[test]
    fn global_copy_sync_checks_both_sides_and_keeps_other_placements() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: Test fixture\n---\n",
        )
        .unwrap();
        let source_guide = source.join("guide.md");
        std::fs::write(&source_guide, "original").unwrap();
        let global = Scope::Global(root);
        let client = ProjectClient::Claude;
        for client in [ProjectClient::Codex, client] {
            prepare(&repo, &global, client, "example", Action::Install)
                .unwrap()
                .commit(&repo, &global)
                .unwrap();
        }
        let enrollment = repo.root.join(".sponzey/global-enrollments.json");
        let registration = std::fs::read(&enrollment).unwrap();
        let codex = target(&repo, &global, ProjectClient::Codex).unwrap();
        let claude = target(&repo, &global, client).unwrap();
        let guide = claude.path("example").unwrap().join("guide.md");
        let prepare_sync = || prepare(&repo, &global, client, "example", Action::SyncCopy);
        let state = || repo.inspect(&claude, "example").unwrap().state;
        assert!(prepare_sync().is_err());
        std::fs::write(&guide, "local edit").unwrap();
        let preview = prepare_sync().unwrap();
        assert_eq!(
            preview.source_preview.as_ref().unwrap().state,
            "Copy changed"
        );
        std::fs::write(&guide, "later local edit").unwrap();
        assert!(preview.commit(&repo, &global).is_err());
        assert_eq!(std::fs::read_to_string(&guide).unwrap(), "later local edit");
        prepare_sync().unwrap().commit(&repo, &global).unwrap();
        assert_eq!(state(), "In sync");
        assert_eq!(std::fs::read_to_string(&guide).unwrap(), "original");

        std::fs::write(&guide, "second local edit").unwrap();
        let preview = prepare_sync().unwrap();
        std::fs::write(&source_guide, "new source").unwrap();
        assert!(preview.commit(&repo, &global).is_err());
        assert_eq!(
            std::fs::read_to_string(&guide).unwrap(),
            "second local edit"
        );
        let preview = prepare_sync().unwrap();
        assert_eq!(
            preview.source_preview.as_ref().unwrap().state,
            "Both changed"
        );
        preview.commit(&repo, &global).unwrap();
        assert_eq!(state(), "In sync");
        assert_eq!(std::fs::read_to_string(&guide).unwrap(), "new source");
        assert_eq!(
            std::fs::read_to_string(codex.path("example").unwrap().join("guide.md")).unwrap(),
            "original"
        );
        assert_eq!(std::fs::read(enrollment).unwrap(), registration);
    }

    #[test]
    fn sync_preview_lists_actual_copy_effects_for_each_scope_and_client() {
        use std::{fs, os::unix::fs::symlink};

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let project = root.join("project");
        fs::create_dir(&project).unwrap();
        let scopes = [Scope::Global(root.join("home")), Scope::Project(project)];
        let repo = Repository::at(&root.join("library")).unwrap();
        let name = "guide";
        repo.create(name).unwrap();
        let source = repo.source(name).unwrap();
        let manifest =
            "---\nname: guide\ndescription: Check working notes for release.\n---\n\nOriginal.\n";
        fs::write(source.join("SKILL.md"), manifest).unwrap();
        fs::write(source.join("same.md"), "same").unwrap();

        for scope in &scopes {
            for client in [ProjectClient::Codex, ProjectClient::Claude] {
                prepare(&repo, scope, client, name, Action::Install)
                    .unwrap()
                    .commit(&repo, scope)
                    .unwrap();
            }
        }

        fs::create_dir(source.join("references")).unwrap();
        fs::write(source.join("references/new.md"), "new file").unwrap();
        let expected = [
            "Overwrite · SKILL.md",
            "Delete · notes.md",
            "Add · references/new.md",
        ];
        for scope in &scopes {
            for client in [ProjectClient::Codex, ProjectClient::Claude] {
                let target = target(&repo, scope, client).unwrap();
                let installed = target.path(name).unwrap();
                fs::write(installed.join("SKILL.md"), "local change").unwrap();
                fs::write(installed.join("notes.md"), "local only").unwrap();
                let selection = || Selection::new(&repo, &target, name, name).unwrap();
                let before = selection();
                let preview = || prepare(&repo, scope, client, name, Action::SyncCopy).unwrap();
                let effects = |change: &Change| {
                    change
                        .source_preview
                        .as_ref()
                        .unwrap()
                        .effects
                        .as_ref()
                        .unwrap()
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                };

                let original = preview();
                assert_eq!(effects(&original), expected);
                assert_eq!(selection(), before);
                fs::write(source.join("late.md"), "latest source").unwrap();
                assert!(
                    original
                        .commit(&repo, scope)
                        .unwrap_err()
                        .to_string()
                        .contains("Changed since selection")
                );
                assert_eq!(
                    fs::read_to_string(installed.join("notes.md")).unwrap(),
                    "local only"
                );
                let refreshed = preview();
                assert!(effects(&refreshed).contains(&"Add · late.md".to_string()));
                refreshed.commit(&repo, scope).unwrap();
                assert_eq!(repo.inspect(&target, name).unwrap().state, "In sync");
                assert_eq!(
                    fs::read_to_string(installed.join("SKILL.md")).unwrap(),
                    manifest
                );
                assert_eq!(
                    fs::read_to_string(installed.join("references/new.md")).unwrap(),
                    "new file"
                );
                assert_eq!(
                    fs::read_to_string(installed.join("late.md")).unwrap(),
                    "latest source"
                );
                assert!(!installed.join("notes.md").exists());
                fs::remove_file(source.join("late.md")).unwrap();
            }
        }

        fs::write(source.join("late.md"), "latest source").unwrap();
        let scope = &scopes[1];
        let client = ProjectClient::Codex;
        let installed = target(&repo, scope, client).unwrap().path(name).unwrap();
        symlink("same.md", source.join("alias")).unwrap();
        fs::write(installed.join("alias"), "old regular file").unwrap();
        fs::write(source.join("type-change"), "new regular file").unwrap();
        fs::create_dir(installed.join("type-change")).unwrap();
        fs::write(installed.join("type-change/old.md"), "old child file").unwrap();
        let change = prepare(&repo, scope, client, name, Action::SyncCopy).unwrap();
        let preview = serde_json::to_value(change.source_preview.as_ref().unwrap()).unwrap();
        assert_eq!(
            preview["effects"],
            serde_json::json!([
                {"key": "effect.overwrite", "args": {"path": "alias"}},
                {"key": "effect.overwrite", "args": {"path": "type-change"}},
                {"key": "effect.delete", "args": {"path": "type-change/old.md"}},
            ])
        );
        change.commit(&repo, scope).unwrap();
        assert_eq!(
            fs::read_link(installed.join("alias")).unwrap(),
            Path::new("same.md")
        );
        assert_eq!(
            fs::read_to_string(installed.join("type-change")).unwrap(),
            "new regular file"
        );
    }

    #[test]
    fn global_link_preserves_existing_copy_and_default_mode() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&home.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        let manifest = "---\nname: example\ndescription: Test fixture\n---\n";
        std::fs::write(source.join("SKILL.md"), manifest).unwrap();
        let global = Scope::Global(home);
        let codex = target(&repo, &global, ProjectClient::Codex).unwrap();
        let claude = target(&repo, &global, ProjectClient::Claude).unwrap();
        let enrollment = repo.root.join(".sponzey/global-enrollments.json");
        let record = || {
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&enrollment).unwrap()).unwrap();
            value["enrollments"][0].clone()
        };
        prepare(
            &repo,
            &global,
            ProjectClient::Codex,
            "example",
            Action::Install,
        )
        .unwrap()
        .commit(&repo, &global)
        .unwrap();
        let before = record();
        let link_action = serde_json::from_str(r#""installLink""#).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let records_dir = enrollment.parent().unwrap();
        let permissions = std::fs::metadata(records_dir).unwrap().permissions();
        let attempt = prepare(
            &repo,
            &global,
            ProjectClient::Claude,
            "example",
            link_action,
        )
        .unwrap();
        std::fs::set_permissions(records_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = attempt.commit(&repo, &global);
        std::fs::set_permissions(records_dir, permissions).unwrap();
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Permission denied")
        );
        let linked = claude.path("example").unwrap();
        assert!(linked.symlink_metadata().is_err());
        assert_eq!(record(), before);
        prepare(
            &repo,
            &global,
            ProjectClient::Claude,
            "example",
            link_action,
        )
        .unwrap()
        .commit(&repo, &global)
        .unwrap();
        assert_eq!(std::fs::read_link(&linked).unwrap(), source);
        let after = record();
        assert_eq!(after["defaultApplyMode"], before["defaultApplyMode"]);
        let placements = after["placements"].as_array().unwrap();
        assert!(placements.contains(&before["placements"][0]));
        assert!(
            placements
                .iter()
                .any(|placement| placement["targetId"] == claude.id
                    && placement["applyMode"] == "symlink")
        );
        assert_eq!(
            std::fs::read_to_string(codex.path("example").unwrap().join("SKILL.md")).unwrap(),
            manifest
        );
        prepare(
            &repo,
            &global,
            ProjectClient::Claude,
            "example",
            Action::Remove,
        )
        .unwrap()
        .commit(&repo, &global)
        .unwrap();
        assert!(linked.symlink_metadata().is_err());
        assert_eq!(record(), before);
        assert_eq!(
            std::fs::read_to_string(source.join("SKILL.md")).unwrap(),
            manifest
        );
    }

    #[test]
    fn global_copy_and_registration_are_scoped_to_one_client() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&home.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        let project = home.join("api");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir(&project).unwrap();
        std::fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: Test fixture\n---\n",
        )
        .unwrap();
        std::fs::write(source.join("guide.md"), "companion").unwrap();
        let global = Scope::Global(home.clone());
        let project_scope = Scope::Project(project.clone());
        let codex = home.join(".agents/skills");
        let claude = home.join(".claude/skills");
        let local = project.join(".agents/skills");
        let targets = [
            (&global, ProjectClient::Codex, &codex),
            (&global, ProjectClient::Claude, &claude),
            (&project_scope, ProjectClient::Codex, &local),
        ];
        let enrollment = repo.root.join(".sponzey/global-enrollments.json");
        for (scope, client, path) in targets {
            let inventory = list(&repo, scope, Profile::Work, client).unwrap();
            assert_eq!(Path::new(&inventory.target_path), path);
            assert_eq!(inventory.skills[0].state, "Not installed");
        }
        let records_dir = enrollment.parent().unwrap();
        std::fs::create_dir_all(records_dir).unwrap();
        let permissions = std::fs::metadata(records_dir).unwrap().permissions();
        let attempt = |action| {
            let change = prepare(&repo, &global, ProjectClient::Codex, "example", action).unwrap();
            std::fs::set_permissions(records_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
            let result = change.commit(&repo, &global);
            std::fs::set_permissions(records_dir, permissions.clone()).unwrap();
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("Permission denied")
            );
        };
        attempt(Action::Install);
        assert!(!codex.join("example").exists());
        assert!(!enrollment.exists());
        for (scope, client, path) in targets {
            prepare(&repo, scope, client, "example", Action::Install)
                .unwrap()
                .commit(&repo, scope)
                .unwrap();
            assert_eq!(
                std::fs::read(path.join("example/guide.md")).unwrap(),
                b"companion"
            );
        }
        let records = || std::fs::read_to_string(&enrollment).unwrap();
        let both = records();
        assert!(both.contains(&format!("global:codex:{}", codex.display())));
        assert!(both.contains(&format!("global:claude:{}", claude.display())));
        assert!(!both.contains(&local.display().to_string()));
        attempt(Action::Remove);
        assert_eq!(records(), both);
        assert!(codex.join("example/guide.md").exists());
        prepare(
            &repo,
            &global,
            ProjectClient::Codex,
            "example",
            Action::Remove,
        )
        .unwrap()
        .commit(&repo, &global)
        .unwrap();
        assert!(!codex.join("example").exists());
        assert!(claude.join("example/guide.md").exists());
        assert!(local.join("example/guide.md").exists());
        assert!(!records().contains(&format!("global:codex:{}", codex.display())));
        assert!(records().contains(&format!("global:claude:{}", claude.display())));
    }

    #[test]
    fn global_view_changes_expire_only_the_previous_confirmation() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().canonicalize().unwrap();
        let global = Scope::Global(home.clone());
        let repo = Repository::at(&home.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("SKILL.md"), "---\nname: example\n---\n").unwrap();
        let prepare_global = || {
            prepare(
                &repo,
                &global,
                ProjectClient::Codex,
                "example",
                Action::Install,
            )
            .unwrap()
        };
        let mut state = Workspaces::default();
        let view = state.skill_view(None).unwrap();
        view.advance(1);
        view.pending = Some((1, PendingChange::Placement(prepare_global())));
        view.advance(2);
        assert!(view.take(1).is_none());
        view.advance(3);
        view.pending = Some((2, PendingChange::Placement(prepare_global())));
        view.advance(1);
        assert!(view.check(1).is_err());
        assert!(view.check(3).is_ok());
        assert!(view.take(1).is_none());
        state.apply_skill_revision(1);
        assert!(state.skill_view(None).unwrap().take(2).is_none());
        assert!(!home.join(".agents/skills/example").exists());
    }

    #[test]
    fn profile_switch_saves_before_publishing() {
        let fixture = tempfile::tempdir().unwrap();
        let canonical_home = fixture.path().canonicalize().unwrap();
        let home = canonical_home.as_path();
        let personal = home.join("personal");
        let work = home.join("work");
        Profile::Personal.remember_root(home, &personal).unwrap();
        Profile::Work.remember_root(home, &work).unwrap();
        Profile::Personal.select(home).unwrap();
        let mut state = Workspaces::default();
        let source = personal.join("skills/example");
        let project = home.join("api");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("SKILL.md"), "---\nname: example\n---\n").unwrap();
        std::fs::create_dir(&project).unwrap();
        let repo = Repository::at(&personal).unwrap();
        let change = prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Install,
        )
        .unwrap();
        state.folders.insert(
            1,
            Workspace {
                path: project.clone(),
                shells: Default::default(),
                codex: None,
                intervals: Default::default(),
                editor: Default::default(),
                skills: SkillView {
                    pending: Some((7, PendingChange::Placement(change))),
                    ..SkillView::default()
                },
            },
        );
        let revision = state.skill_repository_revision;
        assert!(
            state
                .switch_profile(Profile::Work, |_| Err("cannot save".into()))
                .is_err()
        );
        assert_eq!(state.profile().unwrap(), Profile::Personal);
        assert_eq!(Profile::last_used(home).unwrap(), Profile::Personal);
        assert!(state.check_skill_revision(revision).is_ok());
        assert!(state.folders[&1].skills.pending.is_some());
        let save = |profile: Profile| profile.select(home).map_err(Text::from_error);
        state.switch_profile(Profile::Work, save).unwrap();
        assert_eq!(state.profile().unwrap(), Profile::Work);
        assert_eq!(Profile::last_used(home).unwrap(), Profile::Work);
        assert!(state.check_skill_revision(revision).is_err());
        assert!(state.folder_mut(1).unwrap().skills.take(7).is_none());
        state.switch_profile(Profile::Personal, save).unwrap();
        assert!(state.check_skill_revision(revision).is_err());
        assert_eq!(Profile::Personal.saved_root(home).unwrap(), personal);
        assert_eq!(Profile::Work.saved_root(home).unwrap(), work);
        assert!(!project.join(".agents/skills/example").exists());
        Profile::Work.remember_root(home, &personal).unwrap();
        let revision = state.skill_repository_revision;
        state.switch_profile(Profile::Work, save).unwrap();
        assert_eq!(Profile::Work.saved_root(home).unwrap(), personal);
        assert!(state.check_skill_revision(revision).is_err());
    }

    #[test]
    fn repository_selection_preserves_the_last_saved_profile_on_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().canonicalize().unwrap();
        let first = home.join("first");
        let second = home.join("second");
        let project = home.join("api");
        let source = first.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("SKILL.md"), "---\nname: example\n---\n").unwrap();
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&second).unwrap();
        Profile::Personal.remember_root(&home, &first).unwrap();
        Profile::Work.remember_root(&home, &first).unwrap();
        let mut workspaces = crate::Workspaces::default();
        let change = prepare(
            &Repository::at(&first).unwrap(),
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Install,
        )
        .unwrap();
        workspaces.folders.insert(
            1,
            Workspace {
                path: project.clone(),
                shells: Default::default(),
                codex: None,
                intervals: Default::default(),
                editor: Default::default(),
                skills: SkillView {
                    pending: Some((1, PendingChange::Placement(change))),
                    ..SkillView::default()
                },
            },
        );
        let failure = workspaces.choose_repository(&second, None, |_| Err("Cannot save".into()));
        assert_eq!(failure.unwrap_err().to_string(), "Cannot save");
        assert_eq!(Profile::Personal.saved_root(&home).unwrap(), first);
        assert!(workspaces.folder_mut(1).unwrap().skills.pending.is_some());
        let change = |workspaces: &mut crate::Workspaces, path: &Path| {
            workspaces.choose_repository(path, None, |repo| {
                Profile::Personal
                    .remember_root(&home, &repo.root)
                    .map_err(Text::from_error)
            })
        };
        change(&mut workspaces, &second).unwrap();
        assert_eq!(Profile::Personal.saved_root(&home).unwrap(), second);
        assert_eq!(Profile::Work.saved_root(&home).unwrap(), first);
        assert!(workspaces.folder_mut(1).unwrap().skills.take(1).is_none());
        change(&mut workspaces, &first).unwrap();
        assert!(workspaces.folder_mut(1).unwrap().skills.take(1).is_none());
        change(&mut workspaces, &second).unwrap();
        let revision = workspaces.skill_repository_revision;
        assert!(
            workspaces
                .choose_repository(&first, None, |_| Err("Cannot save".into()))
                .is_err()
        );
        assert_eq!(workspaces.skill_repository_revision, revision);
        assert_eq!(Profile::Personal.saved_root(&home).unwrap(), second);
    }

    #[test]
    fn project_clients_have_distinct_targets() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let project = root.join("api");
        std::fs::create_dir(&project).unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let codex = target(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
        )
        .unwrap();
        assert!(codex.root.ends_with(".agents/skills"));
        let claude = target(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Claude,
        )
        .unwrap();
        assert!(claude.root.ends_with(".claude/skills"));
        assert!(serde_json::from_str::<ProjectClient>(r#""unknown""#).is_err());
        std::fs::create_dir_all(&codex.root).unwrap();
        std::fs::create_dir(project.join(".claude")).unwrap();
        std::os::unix::fs::symlink(&codex.root, &claude.root).unwrap();
        assert!(
            target(
                &repo,
                &Scope::Project(project.clone()),
                ProjectClient::Claude
            )
            .is_err()
        );
        assert!(
            target(
                &repo,
                &Scope::Project(project.clone()),
                ProjectClient::Codex
            )
            .is_ok()
        );
    }

    #[test]
    fn resolves_installations_by_open_workspace() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let repo = crate::skills::Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: A test skill\n---\n",
        )
        .unwrap();
        let a = root.join("a/api");
        let b = root.join("b/api");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let b = b.canonicalize().unwrap();
        let a = a.canonicalize().unwrap();
        for (project, client) in [(&a, ProjectClient::Codex), (&b, ProjectClient::Claude)] {
            let target = repo.default_project_target(project, client).unwrap();
            let selection = Selection::new(&repo, &target, "example", "example").unwrap();
            repo.apply(&selection, "copy", false).unwrap();
        }

        for (project, client, expected, path) in [
            (&a, ProjectClient::Codex, "In sync", ".agents/skills"),
            (&a, ProjectClient::Claude, "Not installed", ".claude/skills"),
            (&b, ProjectClient::Codex, "Not installed", ".agents/skills"),
            (&b, ProjectClient::Claude, "In sync", ".claude/skills"),
        ] {
            let inventory = list(
                &repo,
                &Scope::Project(project.clone()),
                Profile::Personal,
                client,
            )
            .unwrap();
            assert_eq!(inventory.skills[0].state, expected);
            assert_eq!(Path::new(&inventory.target_path), project.join(path));
            assert_eq!(project.join(path).exists(), expected == "In sync");
        }
    }

    #[test]
    fn confirms_the_original_selection_and_preserves_other_entries() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let source = repo.root.join("skills/example");
        let project = root.join("api");
        let installed = project.join(".agents/skills/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            source.join("SKILL.md"),
            "---\nname: example\ndescription: A test skill\n---\n",
        )
        .unwrap();
        let companion = source.join("guide.md");
        std::fs::write(&companion, "first").unwrap();
        let plan = prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Install,
        )
        .unwrap();
        std::fs::write(&companion, "second").unwrap();
        assert!(
            plan.commit(&repo, &Scope::Project(project.clone()))
                .is_err()
        );
        assert!(!installed.exists());
        prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Install,
        )
        .unwrap()
        .commit(&repo, &Scope::Project(project.clone()))
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(installed.join("guide.md")).unwrap(),
            "second"
        );
        assert!(
            prepare(
                &repo,
                &Scope::Project(project.clone()),
                ProjectClient::Codex,
                "example",
                Action::Install
            )
            .is_err()
        );
        let remove = prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Remove,
        )
        .unwrap();
        std::fs::write(installed.join("guide.md"), "local").unwrap();
        assert!(
            remove
                .commit(&repo, &Scope::Project(project.clone()))
                .is_err()
        );
        prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Codex,
            "example",
            Action::Remove,
        )
        .unwrap()
        .commit(&repo, &Scope::Project(project.clone()))
        .unwrap();
        assert!(!installed.exists());
        assert_eq!(std::fs::read_to_string(companion).unwrap(), "second");
    }

    #[test]
    fn cancelled_confirmation_cannot_be_consumed_again() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let project = root.join("api");
        let source = root.join("library/skills/example");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("SKILL.md"), "---\nname: example\n---\n").unwrap();
        let repo = Repository::at(&root.join("library")).unwrap();
        let change = prepare(
            &repo,
            &Scope::Project(project.clone()),
            ProjectClient::Claude,
            "example",
            Action::Install,
        )
        .unwrap();
        let mut workspace = Workspace {
            path: project.clone(),
            shells: Default::default(),
            codex: None,
            intervals: Default::default(),
            editor: Default::default(),
            skills: SkillView {
                pending: Some((1, PendingChange::Placement(change))),
                ..SkillView::default()
            },
        };
        assert!(workspace.skills.take(2).is_none());
        assert!(workspace.skills.take(1).is_some());
        assert!(workspace.skills.take(1).is_none());
        assert!(!project.join(".claude/skills/example").exists());
    }
}
