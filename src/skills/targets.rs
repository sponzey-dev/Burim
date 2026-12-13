use super::{
    Repository, analysis,
    disk::{self, Change, Disk},
    hash::content_hash,
    resolved, skill_name,
};
use crate::i18n::Message;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
pub const APPLIED: &str = ".sponzey-applied.json";
pub(super) const ENROLL: &str = ".sponzey/global-enrollments.json";
const CONFIG: &str = ".sponzey/burim-targets.json";

mod unregistration;
#[allow(
    unused_imports,
    reason = "The desktop serializes and confirms registration removal"
)]
pub use unregistration::{Unregistration, UnregistrationPreview};
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectClient {
    Codex,
    Claude,
}

impl ProjectClient {
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn relative_path(self) -> &'static str {
        match self {
            Self::Codex => ".agents/skills",
            Self::Claude => ".claude/skills",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub client: String,
    pub root: PathBuf,
    pub project: Option<PathBuf>,
}
impl Target {
    pub fn label(&self) -> String {
        format!("{} · {}", self.client, self.root.display())
    }
    fn new(repo: &Repository, client: &str, project: Option<&Path>, path: &Path) -> Disk<Self> {
        let installation_path = installation_path(project, client, path)?;
        let (root, id) = if let Some(p) = project {
            let p = resolved(p)?;
            let root = resolved(&installation_path)?;
            if !root.starts_with(&p) || root == p {
                return Err(Message::new("skill_error.outside_project").into());
            }
            (root, format!("project:{}:{}", p.display(), path.display()))
        } else {
            let root = resolved(path)?;
            let id = format!("global:{client}:{}", root.display());
            (root, id)
        };
        if root.starts_with(&repo.root) || repo.root.starts_with(&root) {
            return Err(Message::new("skill_error.repo_target_overlap").into());
        }
        if root.is_file() {
            return Err(Message::new("skill_error.target_not_directory").into());
        }
        Ok(Self {
            id,
            client: client.into(),
            root,
            project: project.map(PathBuf::from),
        })
    }
    pub fn path(&self, name: &str) -> Disk<PathBuf> {
        if resolved(&self.root)? != self.root {
            return Err(Message::new("skill_error.target_changed").into());
        }
        Ok(self.root.join(skill_name(name)?))
    }
    pub fn names(&self) -> Disk<Vec<String>> {
        if !self.root.exists() {
            return Ok(vec![]);
        }
        let mut names = Vec::new();
        for e in disk::children(&self.root)? {
            let n = e
                .file_name()
                .into_string()
                .map_err(|_| "Non-UTF-8 skill name")?;
            if !n.starts_with(".burim-stage-")
                && (e.file_type()?.is_symlink()
                    || e.file_type()?.is_dir()
                        && e.path().join("SKILL.md").symlink_metadata().is_ok())
            {
                names.push(n)
            }
        }
        Ok(names)
    }
}

fn installation_path(project: Option<&Path>, client: &str, path: &Path) -> Disk<PathBuf> {
    if !matches!(client, "codex" | "claude") {
        return Err(Message::new("skill_error.unknown_client").into());
    }
    if let Some(project) = project {
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(Message::new("skill_error.relative_target").into());
        }
        Ok(project.join(path))
    } else if path.is_absolute() && !path.components().any(|part| part == Component::ParentDir) {
        Ok(path.to_owned())
    } else {
        Err(Message::new("skill_error.target_absolute").into())
    }
}

#[derive(Clone, Debug)]
pub struct RegisteredFolder {
    pub client: String,
    pub path: PathBuf,
    pub project: Option<PathBuf>,
}

impl RegisteredFolder {
    pub fn location(&self) -> PathBuf {
        match &self.project {
            Some(project) => project.join(&self.path),
            None => self.path.clone(),
        }
    }

    #[allow(
        dead_code,
        reason = "The desktop keeps inaccessible registrations selectable"
    )]
    pub fn target(&self, repo: &Repository) -> Disk<Target> {
        let location = installation_path(self.project.as_deref(), &self.client, &self.path)?;
        if resolved(&location)? != location {
            return Err(Message::new("skill_error.target_redirected").into());
        }
        directory_identity(&location)?;
        let target = Target::new(repo, &self.client, self.project.as_deref(), &self.path)?;
        if target.root != location {
            return Err(Message::new("skill_error.target_redirected").into());
        }
        Ok(target)
    }
}
fn read_document(repo: &Repository, rel: &str, key: &str) -> Disk<Value> {
    let p = repo.child(Path::new(rel))?;
    let doc = match fs::read(p) {
        Ok(b) => serde_json::from_slice(&b)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"schemaVersion":1,key:[]}),
        Err(e) => return Err(e.into()),
    };
    if doc["schemaVersion"] != 1 || !doc[key].is_array() {
        return Err(Message::new("skill_error.unrecognized_record")
            .with("path", rel)
            .into());
    }
    Ok(doc)
}

fn matches_project(entry: &Value, project: Option<&Path>) -> bool {
    match project {
        Some(project) => entry["project"].as_str().map(Path::new) == Some(project),
        None => entry["project"].is_null(),
    }
}
// Resolve a relative link against its installation root before comparing
// records. Resolve each ".." through the filesystem so symlinked parents and
// missing intermediate directories cannot create a false match.
fn recorded_destination(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut destination = PathBuf::new();
    for component in path.components() {
        destination.push(component);
        if component == Component::ParentDir {
            destination = destination.canonicalize().ok()?;
        }
    }
    resolved(&destination).ok()
}

fn valid_mode(v: &Value) -> bool {
    matches!(v.as_str(), Some("copy" | "symlink"))
}
fn enrollments(repo: &Repository) -> Disk<Value> {
    let doc = read_document(repo, ENROLL, "enrollments")?;
    for e in doc["enrollments"].as_array().unwrap() {
        if e["sourceSkillId"].as_str().is_none_or(str::is_empty)
            || !valid_mode(&e["defaultApplyMode"])
            || !matches!(
                e["lifecycle"].as_str(),
                None | Some("active" | "deletion-pending")
            )
        {
            return Err(Message::new("skill_error.unknown_enrollment").into());
        }
        for k in ["placements", "remainingCleanupPlacements"] {
            if let Some(v) = e.get(k)
                && !v.as_array().is_some_and(|a| {
                    a.iter()
                        .all(|p| valid_mode(&p["applyMode"]) && p["targetId"].as_str().is_some())
                })
            {
                return Err(Message::new("skill_error.invalid_placements").into());
            }
        }
    }
    Ok(doc)
}
fn document_change(
    repo: &Repository,
    rel: &str,
    doc: &Value,
    before: Option<String>,
) -> Disk<Change> {
    let mut c = Change::new(&repo.child(Path::new(rel))?, before)?;
    disk::write_json(&c.staged(), doc)?;
    Ok(c)
}
pub fn marker_write(dir: &Path, file: &str, value: &Value) -> Disk<()> {
    let p = dir.join(file);
    if p.symlink_metadata().is_ok() {
        fs::remove_file(&p)?
    }
    disk::write_json(&p, value)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub target: Target,
    pub installed: String,
    pub source: String,
    pub target_stamp: Option<String>,
    target_directory: Option<(u64, u64)>,
    src_stamp: Option<String>,
    idx_stamp: Option<String>,
    enroll_stamp: Option<String>,
}
impl Selection {
    pub fn new(repo: &Repository, target: &Target, installed: &str, source: &str) -> Disk<Self> {
        Ok(Self {
            target: target.clone(),
            installed: installed.into(),
            source: source.into(),
            target_stamp: disk::stamp(&target.path(installed)?)?,
            target_directory: directory_identity(&target.root)?,
            src_stamp: disk::stamp(&repo.source(source)?)?,
            idx_stamp: disk::stamp(&repo.child(Path::new(".sponzey/index.json"))?)?,
            enroll_stamp: disk::stamp(&repo.child(Path::new(ENROLL))?)?,
        })
    }
    pub fn codex_invocation(&self, repo: &Repository) -> Disk<String> {
        self.check(repo)?;
        let item = repo.inspect(&self.target, &self.installed)?;
        if !item.supports_codex_invocation(&self.target)
            || item.source.as_deref() != Some(&self.source)
        {
            return Err(Message::new("skill_error.choose_global_installation").into());
        }
        let path = self.target.path(&self.installed)?.join("SKILL.md");
        if !path.symlink_metadata()?.is_file() {
            return Err(Message::new("skill_error.installed_manifest_unreadable").into());
        }
        fs::File::open(&path)?;
        self.check(repo)?;
        let path = path
            .to_str()
            .ok_or(Message::new("skill_error.installation_utf8"))?;
        Ok(format!("다음 스킬을 읽고 지침에 따라 작업해줘.\n<{path}>"))
    }
    pub fn check(&self, repo: &Repository) -> Disk<()> {
        let now = Self::new(repo, &self.target, &self.installed, &self.source)?;
        if self.target_directory.is_some() && self.target_directory != now.target_directory {
            return Err(Message::new("skill_error.installation_path_changed").into());
        }
        if (
            self.target_stamp.as_ref(),
            self.src_stamp.as_ref(),
            self.idx_stamp.as_ref(),
            self.enroll_stamp.as_ref(),
        ) != (
            now.target_stamp.as_ref(),
            now.src_stamp.as_ref(),
            now.idx_stamp.as_ref(),
            now.enroll_stamp.as_ref(),
        ) {
            return Err(Message::new("skill_error.installation_records_changed").into());
        }
        Ok(())
    }
}
pub struct Installed {
    pub source: Option<String>,
    pub state: &'static str,
    pub link: Option<LinkDiagnostic>,
    pub metadata: Value,
}

impl Installed {
    pub fn supports_codex_invocation(&self, target: &Target) -> bool {
        target.project.is_none()
            && target.client == "codex"
            && self.source.is_some()
            && self
                .link
                .as_ref()
                .is_none_or(|link| link.target == LinkTarget::Exists)
    }
}

#[derive(PartialEq)]
pub struct LinkCleanup {
    pub destination: PathBuf,
    record: Option<Value>,
}

impl LinkCleanup {
    #[allow(
        dead_code,
        reason = "The desktop previews changes to global placements"
    )]
    pub fn updates_record(&self) -> bool {
        self.record.is_some()
    }
}

pub struct LinkDiagnostic {
    #[allow(
        dead_code,
        reason = "The desktop inventory shows the installation path"
    )]
    pub installation_path: PathBuf,
    pub destination: Option<PathBuf>,
    pub target: LinkTarget,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkTarget {
    Exists,
    Missing,
    Unknown,
}

impl Installed {
    #[allow(
        dead_code,
        reason = "The desktop checks for local edits before applying a pending name"
    )]
    pub fn may_replace_local_edits(&self, path: &Path) -> Disk<bool> {
        if self.link.is_some() {
            return Ok(false);
        }
        match self.metadata["targetHash"].as_str() {
            Some(baseline) => Ok(content_hash(path)? != baseline),
            None => Ok(true),
        }
    }
}

impl Repository {
    pub fn default_project_target(&self, project: &Path, client: ProjectClient) -> Disk<Target> {
        Target::new(
            self,
            client.id(),
            Some(project),
            Path::new(client.relative_path()),
        )
    }

    pub fn default_global_target(&self, home: &Path, client: ProjectClient) -> Disk<Target> {
        Target::new(self, client.id(), None, &home.join(client.relative_path()))
    }

    pub fn targets(&self, project: Option<&Path>) -> Disk<Vec<Target>> {
        let Some(project) = project else {
            return self.global_targets(&Self::skills_home()?);
        };
        let mut targets = Vec::new();
        for client in [ProjectClient::Codex, ProjectClient::Claude] {
            targets.push(self.default_project_target(project, client)?);
        }
        targets.extend(self.registered_targets(Some(project))?);
        Ok(targets)
    }

    pub fn global_targets(&self, home: &Path) -> Disk<Vec<Target>> {
        let mut targets = Vec::new();
        for client in [ProjectClient::Codex, ProjectClient::Claude] {
            targets.push(self.default_global_target(home, client)?);
        }
        targets.extend(self.registered_targets(None)?);
        Ok(targets)
    }

    pub fn registered_targets(&self, project: Option<&Path>) -> Disk<Vec<Target>> {
        self.registered_folders(project)?
            .iter()
            .map(|folder| Target::new(self, &folder.client, project, &folder.path))
            .collect()
    }

    pub fn registered_folders(&self, project: Option<&Path>) -> Disk<Vec<RegisteredFolder>> {
        let doc = read_document(self, CONFIG, "targets")?;
        doc["targets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| matches_project(entry, project))
            .map(|entry| {
                Ok(RegisteredFolder {
                    client: entry["client"]
                        .as_str()
                        .ok_or(Message::new("skill_error.invalid_target_client"))?
                        .into(),
                    path: entry["path"]
                        .as_str()
                        .ok_or(Message::new("skill_error.invalid_target_path"))?
                        .into(),
                    project: project.map(PathBuf::from),
                })
            })
            .collect()
    }
    pub(super) fn disable_enrollment(&self, name: &str) -> Disk<Option<Change>> {
        let id = self.source_id(name)?;
        let before = disk::stamp(&self.child(Path::new(ENROLL))?)?;
        let mut doc = enrollments(self)?;
        let list = doc["enrollments"].as_array_mut().unwrap();
        let old = list.len();
        list.retain(|e| e["sourceSkillId"] != id);
        if list.len() == old {
            Ok(None)
        } else {
            Ok(Some(document_change(self, ENROLL, &doc, before)?))
        }
    }
    pub fn source_id(&self, name: &str) -> Disk<String> {
        Ok(self
            .index()?
            .as_ref()
            .and_then(|i| i["sources"].as_array())
            .and_then(|a| a.iter().find(|s| s["sourceName"] == name))
            .and_then(|s| s["sourceId"].as_str())
            .unwrap_or(name)
            .to_owned())
    }
    pub fn inspect(&self, target: &Target, name: &str) -> Disk<Installed> {
        let path = target.path(name)?;
        let metadata = path.symlink_metadata()?;
        let link = metadata.is_symlink().then(|| {
            let destination = fs::read_link(&path).ok();
            let target = if destination.is_none() {
                LinkTarget::Unknown
            } else {
                match fs::metadata(&path) {
                    Ok(_) => LinkTarget::Exists,
                    Err(err)
                        if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                    {
                        LinkTarget::Missing
                    }
                    Err(_) => LinkTarget::Unknown,
                }
            };
            LinkDiagnostic {
                installation_path: path.clone(),
                destination,
                target,
            }
        });
        let index = self.index()?.unwrap_or_else(|| json!({"sources":[]}));
        let sources = index["sources"].as_array().unwrap();
        let mut meta = Value::Null;
        let mut state = "Unmanaged";
        let mut source = None;
        if let Some(link) = &link {
            if let Some(dest) = &link.destination
                && link.target != LinkTarget::Unknown
            {
                let dest = target.root.join(dest);
                let dest = match link.target {
                    LinkTarget::Exists => dest.canonicalize().unwrap_or(dest),
                    _ => recorded_destination(&dest).unwrap_or(dest),
                };
                if let Some(entry) = sources.iter().find(|s| {
                    s["sourcePath"]
                        .as_str()
                        .is_some_and(|p| resolved(Path::new(p)).is_ok_and(|r| r == dest))
                }) {
                    source = entry["sourceName"].as_str().map(str::to_owned);
                } else if dest.parent() == Some(self.root.join("skills").as_path())
                    && dest.join("SKILL.md").is_file()
                {
                    source = dest.file_name().and_then(|s| s.to_str()).map(str::to_owned)
                } else if let Some(entry) = sources.iter().find(|s| {
                    s["previousSourcePaths"].as_array().is_some_and(|paths| {
                        paths
                            .iter()
                            .any(|v| v.as_str().is_some_and(|p| Path::new(p) == dest))
                    })
                }) {
                    source = entry["sourceName"].as_str().map(str::to_owned);
                }
            }
            state = match link.target {
                LinkTarget::Missing => "Broken link",
                LinkTarget::Unknown => "Link target unverified",
                LinkTarget::Exists if source.is_some() => "Linked",
                LinkTarget::Exists => "Unmanaged",
            };
        } else if metadata.is_dir() {
            let marker = path.join(APPLIED);
            if marker.symlink_metadata().is_ok_and(|m| m.is_file()) {
                meta = disk::json_file(&marker)?;
                if !disk::supported_metadata(&meta) {
                    return Err(Message::new("skill_error.applied_metadata_version").into());
                }
                if meta["applyMode"] == "copy" && meta["targetId"] == target.id {
                    let id = meta["sourceSkillId"]
                        .as_str()
                        .ok_or(Message::new("skill_error.missing_source_id"))?;
                    source = sources
                        .iter()
                        .find(|s| s["sourceId"] == id)
                        .and_then(|s| s["sourceName"].as_str())
                        .map(str::to_owned);
                    if source.is_none()
                        && self.source(id)?.is_dir()
                        && meta["sourcePath"]
                            .as_str()
                            .and_then(|p| resolved(Path::new(p)).ok())
                            == Some(self.source(id)?)
                    {
                        source = Some(id.into())
                    }
                    state = "Missing source";
                    if let Some(n) = &source {
                        let origin = self.source(n)?;
                        if origin.is_dir() {
                            let src = content_hash(&origin)?;
                            let dst = content_hash(&path)?;
                            state = if src == dst {
                                "In sync"
                            } else if let (Some(a), Some(b)) =
                                (meta["sourceHash"].as_str(), meta["targetHash"].as_str())
                            {
                                match (src != a, dst != b) {
                                    (true, true) => "Both changed",
                                    (true, false) => "Source changed",
                                    (false, true) => "Copy changed",
                                    _ => "Contents differ",
                                }
                            } else {
                                "Unknown baseline"
                            }
                        }
                    }
                }
            }
        }
        if state == "Unmanaged" && self.source(name)?.is_dir() {
            state = "Unmanaged · name conflict"
        }
        if source.as_deref().is_some_and(|s| s != name) {
            state = "Name sync pending"
        }
        Ok(Installed {
            source,
            state,
            link,
            metadata: meta,
        })
    }
    fn stage_install(&self, sel: &Selection, mode: &str, high: bool) -> Disk<Vec<Change>> {
        sel.check(self)?;
        let src = self.source(&sel.source)?;
        analysis::analyze(&src, &sel.source)?.gate(high)?;
        let target = &sel.target;
        let path = target.path(&sel.installed)?;
        let mut meta = json!({});
        if sel.target_stamp.is_some() {
            let installed = self.inspect(target, &sel.installed)?;
            if installed.source.as_deref() != Some(&sel.source) {
                return Err(Message::new("skill_error.unmanaged_target").into());
            }
            if installed.metadata.is_object() {
                meta = installed.metadata
            }
        }
        let dest = target.path(&sel.source)?;
        let rename = dest != path;
        let mut change = Change::new(
            &dest,
            if rename {
                None
            } else {
                sel.target_stamp.clone()
            },
        )?;
        let stage = change.staged();
        match mode {
            "symlink" => std::os::unix::fs::symlink(&src, &stage)?,
            "copy" => {
                disk::copy_tree(&src, &stage)?;
                let hash = content_hash(&stage)?;
                meta["sourceSkillId"] = self.source_id(&sel.source)?.into();
                meta["sourcePath"] = json!(src);
                meta["targetId"] = json!(target.id);
                meta["applyMode"] = "copy".into();
                meta["sourceHash"] = hash.clone().into();
                meta["targetHash"] = hash.into();
                marker_write(&stage, APPLIED, &meta)?;
            }
            _ => return Err(Message::new("skill_error.invalid_mode").into()),
        }
        sel.check(self)?;
        let mut changes = vec![change];
        if rename {
            changes.push(Change::new(&path, sel.target_stamp.clone())?)
        }
        Ok(changes)
    }
    pub fn apply(&self, sel: &Selection, mode: &str, high: bool) -> Disk<()> {
        let mut changes = self.stage_install(sel, mode, high)?;
        if let Some(record) = self.mode_record(sel, mode, false)? {
            changes.push(record)
        }
        sel.check(self)?;
        disk::commit(changes)
    }

    #[allow(
        dead_code,
        reason = "The desktop prepares and confirms reconnecting a link"
    )]
    pub fn reconnect_destination(&self, sel: &Selection) -> Disk<PathBuf> {
        sel.check(self)?;
        let item = self.inspect(&sel.target, &sel.installed)?;
        if sel.installed == sel.source
            && item.state == "Broken link"
            && let Some(link) = item.link
            && link.target == LinkTarget::Missing
            && let Some(destination) = link.destination
        {
            return Ok(destination);
        }
        Err(Message::new("skill_error.broken_link_source").into())
    }

    #[allow(dead_code, reason = "The desktop confirms reconnecting a link")]
    pub fn reconnect(&self, sel: &Selection, high: bool) -> Disk<()> {
        self.reconnect_destination(sel)?;
        let source = self.source(&sel.source)?;
        analysis::analyze(&source, &sel.source)?.gate(high)?;
        let dest = sel.target.path(&sel.installed)?;
        let mut replacement = Change::new(&dest, sel.target_stamp.clone())?;
        std::os::unix::fs::symlink(source, replacement.staged())?;
        let mut changes = vec![replacement];
        if sel.target.project.is_none() {
            let id = self.source_id(&sel.source)?;
            let mut doc = enrollments(self)?;
            placement(
                enrollment_entry(&mut doc, &id, "symlink"),
                &sel.target.id,
                Some("symlink"),
            )?;
            changes.push(document_change(
                self,
                ENROLL,
                &doc,
                sel.enroll_stamp.clone(),
            )?);
        }
        disk::commit_checked(changes, || self.reconnect_destination(sel).map(|_| ()))
    }

    #[allow(
        dead_code,
        reason = "The desktop offers cleanup in the Skills inventory"
    )]
    pub fn cleanup_available(&self, name: &str, item: &Installed) -> bool {
        item.state == "Broken link"
            && item.link.as_ref().is_some_and(|link| {
                link.target == LinkTarget::Missing && link.destination.is_some()
            })
            && self.source(name).is_ok_and(|path| {
                path.symlink_metadata()
                    .is_err_and(|e| e.kind() == ErrorKind::NotFound)
            })
    }

    fn cleanup_destination(&self, sel: &Selection) -> Disk<PathBuf> {
        sel.check(self)?;
        let item = self.inspect(&sel.target, &sel.installed)?;
        if sel.installed == sel.source
            && self.cleanup_available(&sel.installed, &item)
            && let Some(destination) = item.link.and_then(|link| link.destination)
        {
            return Ok(destination);
        }
        Err(Message::new("skill_error.cleanup_requires_orphan").into())
    }

    fn cleanup_record(&self, sel: &Selection, destination: &Path) -> Disk<Option<Value>> {
        if sel.target.project.is_some() {
            return Ok(None);
        }
        let Some(index) = self.index()? else {
            return Ok(None);
        };
        let Some(destination) = recorded_destination(&sel.target.root.join(destination)) else {
            return Ok(None);
        };
        let sources = index["sources"].as_array().unwrap();
        let matches_path = |path: &Value| {
            path.as_str()
                .and_then(|path| recorded_destination(Path::new(path)))
                .is_some_and(|path| path == destination)
        };
        let mut matches = sources.iter().filter(|entry| {
            matches_path(&entry["sourcePath"])
                || entry["previousSourcePaths"]
                    .as_array()
                    .is_some_and(|paths| paths.iter().any(matches_path))
        });
        let Some(source) = matches.next() else {
            return Ok(None);
        };
        let id = &source["sourceId"];
        if matches.next().is_some()
            || source["sourceName"] != sel.installed
            || sources
                .iter()
                .filter(|entry| entry["sourceId"] == *id)
                .count()
                != 1
        {
            return Ok(None);
        }
        let mut doc = enrollments(self)?;
        let list = doc["enrollments"].as_array_mut().unwrap();
        let mut matches = list.iter_mut().filter(|e| e["sourceSkillId"] == *id);
        let Some(entry) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() || entry["lifecycle"] == "deletion-pending" {
            return Ok(None);
        }
        let Some(placements) = entry["placements"].as_array() else {
            return Ok(None);
        };
        let mut matching = placements.iter().filter(|p| p["targetId"] == sel.target.id);
        if !matching.next().is_some_and(|p| p["applyMode"] == "symlink")
            || matching.next().is_some()
        {
            return Ok(None);
        }
        placement(entry, &sel.target.id, None)?;
        if entry["placements"].as_array().unwrap().is_empty() {
            list.retain(|e| e["sourceSkillId"] != *id);
        }
        Ok(Some(doc))
    }

    #[allow(dead_code, reason = "The desktop prepares cleanup of a single link")]
    pub fn cleanup_preview(&self, sel: &Selection) -> Disk<LinkCleanup> {
        let destination = self.cleanup_destination(sel)?;
        let record = self.cleanup_record(sel, &destination)?;
        sel.check(self)?;
        Ok(LinkCleanup {
            destination,
            record,
        })
    }

    #[allow(dead_code, reason = "The desktop confirms cleanup of a single link")]
    pub fn cleanup_link(&self, sel: &Selection, preview: &LinkCleanup) -> Disk<()> {
        let validate = || {
            if self.cleanup_preview(sel)? != *preview {
                return Err(Message::new("skill_error.link_placement_changed").into());
            }
            Ok(())
        };
        validate()?;
        let mut changes = vec![Change::new(
            &sel.target.path(&sel.installed)?,
            sel.target_stamp.clone(),
        )?];
        if let Some(record) = &preview.record {
            changes.push(document_change(
                self,
                ENROLL,
                record,
                sel.enroll_stamp.clone(),
            )?);
        }
        disk::commit_checked(changes, validate)
    }

    pub(super) fn mode_record(
        &self,
        sel: &Selection,
        mode: &str,
        create: bool,
    ) -> Disk<Option<Change>> {
        if sel.target.project.is_none() {
            let id = self.source_id(&sel.source)?;
            let mut doc = enrollments(self)?;
            let entry = if create {
                Some(enrollment_entry(&mut doc, &id, mode))
            } else {
                doc["enrollments"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|e| e["sourceSkillId"] == id)
            };
            if let Some(e) = entry {
                placement(e, &sel.target.id, Some(mode))?;
                return Ok(Some(document_change(
                    self,
                    ENROLL,
                    &doc,
                    sel.enroll_stamp.clone(),
                )?));
            }
        }
        Ok(None)
    }
    pub fn remove(&self, sel: &Selection) -> Disk<()> {
        sel.check(self)?;
        let changes = self.remove_changes(sel, false)?;
        sel.check(self)?;
        disk::commit(changes)
    }
    pub(super) fn remove_changes(&self, sel: &Selection, moving: bool) -> Disk<Vec<Change>> {
        sel.check(self)?;
        let installed = self.inspect(&sel.target, &sel.installed)?;
        if installed.source.is_none() && !moving {
            return Err(Message::new("skill_error.unmanaged_cleanup").into());
        }
        let mut changes = vec![Change::new(
            &sel.target.path(&sel.installed)?,
            sel.target_stamp.clone(),
        )?];
        if sel.target.project.is_none() {
            let recorded_id = installed.metadata["sourceSkillId"].as_str().filter(|_| {
                moving
                    && installed.metadata["targetId"] == sel.target.id
                    && installed.metadata["applyMode"] == "copy"
            });
            let id = match recorded_id {
                Some(id) => id.to_owned(),
                None => self.source_id(&sel.source)?,
            };
            let mut doc = enrollments(self)?;
            let list = doc["enrollments"].as_array_mut().unwrap();
            if let Some(e) = list.iter_mut().find(|e| e["sourceSkillId"] == id) {
                placement(e, &sel.target.id, None)?;
                if e["placements"].as_array().unwrap().is_empty() {
                    list.retain(|e| e["sourceSkillId"] != id)
                }
                changes.push(document_change(
                    self,
                    ENROLL,
                    &doc,
                    sel.enroll_stamp.clone(),
                )?)
            }
        }
        sel.check(self)?;
        Ok(changes)
    }
    pub fn enroll(&self, selections: &[Selection], mode: &str, high: bool) -> Disk<()> {
        self.enroll_placements(selections, mode, high, true)
    }
    #[allow(
        dead_code,
        reason = "Only the desktop installs a single placement this way"
    )]
    pub fn enroll_one(&self, selection: &Selection, mode: &str, high: bool) -> Disk<()> {
        self.enroll_placements(std::slice::from_ref(selection), mode, high, false)
    }
    fn enroll_placements(
        &self,
        selections: &[Selection],
        mode: &str,
        high: bool,
        update_default: bool,
    ) -> Disk<()> {
        let first = selections
            .first()
            .ok_or(Message::new("skill_error.no_global_targets"))?;
        let id = self.source_id(&first.source)?;
        let mut doc = enrollments(self)?;
        let e = enrollment_entry(&mut doc, &id, mode);
        if update_default {
            e["defaultApplyMode"] = mode.into();
        }
        let mut changes = Vec::new();
        for sel in selections {
            sel.check(self)?;
            if sel.target_stamp.is_none() {
                changes.extend(self.stage_install(sel, mode, high)?);
                placement(e, &sel.target.id, Some(mode))?
            } else {
                let current = self.inspect(&sel.target, &sel.installed)?;
                if current.source.as_deref() != Some(&first.source) {
                    return Err(Message::new("skill_error.conflicting_global").into());
                }
                placement(
                    e,
                    &sel.target.id,
                    Some(if current.link.is_some() {
                        "symlink"
                    } else {
                        "copy"
                    }),
                )?;
            }
        }
        changes.push(document_change(
            self,
            ENROLL,
            &doc,
            first.enroll_stamp.clone(),
        )?);
        for s in selections {
            s.check(self)?
        }
        disk::commit(changes)
    }
    fn check_target_overlap(&self, target: &Target) -> Disk<()> {
        if self
            .targets(target.project.as_deref())?
            .iter()
            .any(|t| t.root.starts_with(&target.root) || target.root.starts_with(&t.root))
        {
            return Err(Message::new("skill_error.overlapping_targets").into());
        }
        Ok(())
    }

    pub fn registration(
        &self,
        project: Option<&Path>,
        client: &str,
        path: &Path,
    ) -> Disk<Registration> {
        let target = Target::new(self, client, project, path)?;
        let config_stamp = disk::stamp(&self.child(Path::new(CONFIG))?)?;
        self.check_target_overlap(&target)?;
        let mut config = read_document(self, CONFIG, "targets")?;
        let saved_path = if project.is_none() {
            &target.root
        } else {
            path
        };
        config["targets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"client":client,"project":project,"path":saved_path}));
        let enroll_stamp = disk::stamp(&self.child(Path::new(ENROLL))?)?;
        let mut installs = vec![];
        let mut review = Vec::new();
        let mut doc = if project.is_none() {
            enrollments(self)?
        } else {
            json!({"enrollments":[]})
        };
        for e in doc["enrollments"].as_array_mut().unwrap() {
            if e["lifecycle"] == "deletion-pending" {
                continue;
            }
            let id = e["sourceSkillId"].as_str().unwrap();
            let name = self
                .inventory()?
                .sources
                .into_iter()
                .find(|n| self.source_id(n).is_ok_and(|v| v == id))
                .ok_or(Message::new("skill_error.enrolled_source_missing"))?;
            let mode = e["defaultApplyMode"].as_str().unwrap().to_owned();
            let sel = Selection::new(self, &target, &name, &name)?;
            if sel.target_stamp.is_some() {
                return Err(Message::new("skill_error.target_conflict").into());
            }
            let report = analysis::analyze(&self.source(&name)?, &name)?;
            report.gate(true)?;
            if let Err(reason) = report.gate(false) {
                review.push(format!("{name}: {reason}"))
            }
            installs.push((sel, mode.clone()));
            placement(e, &target.id, Some(&mode))?;
        }
        Ok(Registration {
            directory: directory_identity(&target.root)?,
            target,
            requested_path: path.to_owned(),
            config,
            config_stamp,
            doc,
            enroll_stamp,
            installs,
            review,
        })
    }
}

pub struct Registration {
    pub target: Target,
    pub review: Vec<String>,
    directory: Option<(u64, u64)>,
    requested_path: PathBuf,
    config: Value,
    config_stamp: Option<String>,
    doc: Value,
    enroll_stamp: Option<String>,
    installs: Vec<(Selection, String)>,
}
fn directory_identity(path: &Path) -> Disk<Option<(u64, u64)>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(Some((metadata.dev(), metadata.ino()))),
        Ok(_) => Err(Message::new("skill_error.target_not_directory").into()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

impl Registration {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn installations(&self) -> Disk<Vec<(&str, &str, PathBuf)>> {
        self.installs
            .iter()
            .map(|(selection, mode)| {
                Ok((
                    selection.installed.as_str(),
                    mode.as_str(),
                    selection.target.path(&selection.installed)?,
                ))
            })
            .collect()
    }

    fn check(&self, repo: &Repository) -> Disk<()> {
        if self.target
            != Target::new(
                repo,
                &self.target.client,
                self.target.project.as_deref(),
                &self.requested_path,
            )?
        {
            return Err(Message::new("skill_error.registration_changed").into());
        }
        if self.directory.is_some() && self.directory != directory_identity(&self.target.root)? {
            return Err(Message::new("skill_error.registration_changed").into());
        }
        if self.target.project.is_none()
            && self.enroll_stamp != disk::stamp(&repo.child(Path::new(ENROLL))?)?
        {
            return Err(Message::new("skill_error.enrollment_changed").into());
        }
        for (selection, _) in &self.installs {
            selection.check(repo)?;
        }
        Ok(())
    }

    pub fn commit(self, repo: &Repository, confirmed: bool) -> Disk<()> {
        if !confirmed && !self.review.is_empty() {
            return Err(Message::new("skill_error.high_risk_confirm").into());
        }
        self.check(repo)?;
        let mut changes = vec![document_change(
            repo,
            CONFIG,
            &self.config,
            self.config_stamp.clone(),
        )?];
        for (s, mode) in &self.installs {
            changes.extend(repo.stage_install(s, mode, confirmed)?)
        }
        if !self.installs.is_empty() {
            changes.push(document_change(
                repo,
                ENROLL,
                &self.doc,
                self.enroll_stamp.clone(),
            )?)
        }
        disk::commit_checked(changes, || {
            self.check(repo)?;
            repo.check_target_overlap(&self.target)
        })
    }
}
#[cfg(test)]
#[test]
fn registration_preview_lists_only_enrolled_skills_without_writing() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("repo")).unwrap();
    let home = temp.path().join("home");
    for name in ["copy-guide", "link-guide", "unused"] {
        repo.create(name).unwrap();
    }
    let default = repo
        .default_global_target(&home, ProjectClient::Codex)
        .unwrap();
    for (name, mode) in [("copy-guide", "copy"), ("link-guide", "symlink")] {
        repo.enroll_one(
            &Selection::new(&repo, &default, name, name).unwrap(),
            mode,
            false,
        )
        .unwrap();
    }
    let path = temp.path().join("개인 스킬/Codex A");
    let before = fs::read(repo.root.join(ENROLL)).unwrap();
    let plan = repo.registration(None, "codex", &path).unwrap();
    assert_eq!(
        plan.installations().unwrap(),
        vec![
            (
                "copy-guide",
                "copy",
                resolved(&path).unwrap().join("copy-guide")
            ),
            (
                "link-guide",
                "symlink",
                resolved(&path).unwrap().join("link-guide")
            ),
        ],
    );
    assert!(!path.exists());
    assert!(!repo.root.join(CONFIG).exists());
    assert_eq!(fs::read(repo.root.join(ENROLL)).unwrap(), before);
    plan.commit(&repo, false).unwrap();
    assert!(path.join("copy-guide/SKILL.md").is_file());
    assert_eq!(
        fs::read_link(path.join("link-guide")).unwrap(),
        repo.source("link-guide").unwrap()
    );
    assert!(!path.join("unused").exists());
}

#[cfg(test)]
#[test]
fn registration_rejects_stale_paths_sources_and_enrollments_and_rolls_back_writes() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("repo")).unwrap();
    let path = resolved(&temp.path().join("client")).unwrap();
    fs::create_dir(&path).unwrap();
    let plan = repo.registration(None, "codex", &path).unwrap();
    assert!(plan.installations().unwrap().is_empty());
    let original = path.with_file_name("original");
    let other = path.with_file_name("other");
    fs::create_dir(&other).unwrap();
    fs::rename(&path, &original).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    assert!(plan.commit(&repo, false).is_err());
    assert!(!repo.root.join(CONFIG).exists());
    fs::remove_file(&path).unwrap();
    fs::rename(&original, &path).unwrap();

    let plan = repo.registration(None, "codex", &path).unwrap();
    repo.create("guide").unwrap();
    let default = repo
        .default_global_target(&temp.path().join("home"), ProjectClient::Codex)
        .unwrap();
    repo.enroll_one(
        &Selection::new(&repo, &default, "guide", "guide").unwrap(),
        "copy",
        false,
    )
    .unwrap();
    assert!(
        plan.commit(&repo, false)
            .unwrap_err()
            .to_string()
            .contains("Enrollment changed")
    );

    let manifest = repo.source("guide").unwrap().join("SKILL.md");
    let good = fs::read(&manifest).unwrap();
    let plan = repo.registration(None, "codex", &path).unwrap();
    fs::write(&manifest, "---\nname: guide\n---\n").unwrap();
    assert!(plan.commit(&repo, false).is_err());
    let high = repo.registration(None, "codex", &path).unwrap();
    assert!(!high.review.is_empty());
    assert!(high.commit(&repo, false).is_err());

    fs::write(&manifest, &good).unwrap();
    let before = fs::read(repo.root.join(ENROLL)).unwrap();
    let plan = repo.registration(None, "codex", &path).unwrap();
    let enrolled = repo.root.join(ENROLL);
    disk::AFTER_APPLY.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |dest| {
            if dest == enrolled {
                return Err("Simulated registration save failure".into());
            }
            Ok(())
        }));
    });
    assert!(
        plan.commit(&repo, false)
            .unwrap_err()
            .to_string()
            .contains("Simulated registration save failure")
    );
    assert!(!repo.root.join(CONFIG).exists());
    assert!(disk::children(&path).unwrap().is_empty());
    assert_eq!(fs::read(repo.root.join(ENROLL)).unwrap(), before);
    assert_eq!(
        fs::read(default.path("guide").unwrap().join("SKILL.md")).unwrap(),
        good
    );

    fs::write(&manifest, "---\nname: guide\n---\n").unwrap();
    repo.registration(None, "codex", &path)
        .unwrap()
        .commit(&repo, true)
        .unwrap();
    assert!(path.join("guide/SKILL.md").exists());
    for overlap in [path.clone(), path.join("child")] {
        assert!(repo.registration(None, "claude", &overlap).is_err());
    }
    fs::write(&manifest, [0xff]).unwrap();
    assert!(repo.registration(None, "codex", &other).is_err());
    assert!(disk::children(&other).unwrap().is_empty());
}

#[cfg(test)]
#[test]
fn project_registration_rolls_back_without_changing_global_installations() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let repo = Repository::at(&root.join("repo")).unwrap();
    let global = repo
        .default_global_target(&root.join("home"), ProjectClient::Codex)
        .unwrap();
    repo.create("guide").unwrap();
    repo.enroll_one(
        &Selection::new(&repo, &global, "guide", "guide").unwrap(),
        "copy",
        false,
    )
    .unwrap();
    let enrolled = fs::read(repo.root.join(ENROLL)).unwrap();
    let global_file = global.path("guide").unwrap().join("SKILL.md");
    let installed = fs::read(&global_file).unwrap();

    let project = root.join("api");
    let relative = Path::new("tools/team skills");
    let target = project.join(relative);
    fs::create_dir_all(&target).unwrap();
    repo.registration(Some(&project), "claude", Path::new("other"))
        .unwrap()
        .commit(&repo, false)
        .unwrap();
    let config = repo.root.join(CONFIG);
    let before = fs::read(&config).unwrap();
    let plan = repo
        .registration(Some(&project), "codex", relative)
        .unwrap();
    assert!(plan.installations().unwrap().is_empty());
    disk::AFTER_APPLY.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |dest| {
            if dest == config {
                return Err("Simulated project registration save failure".into());
            }
            Ok(())
        }));
    });
    assert!(
        plan.commit(&repo, true)
            .unwrap_err()
            .to_string()
            .contains("Simulated project registration save failure")
    );
    assert_eq!(fs::read(repo.root.join(CONFIG)).unwrap(), before);
    assert_eq!(fs::read(repo.root.join(ENROLL)).unwrap(), enrolled);
    assert_eq!(fs::read(&global_file).unwrap(), installed);
    assert!(disk::children(&target).unwrap().is_empty());
    repo.registration(Some(&project), "codex", relative)
        .unwrap()
        .commit(&repo, true)
        .unwrap();
    assert_eq!(repo.targets(Some(&project)).unwrap().len(), 4);
    assert!(disk::children(&target).unwrap().is_empty());
}

#[cfg(test)]
#[test]
fn invocation_points_to_selected_custom_target_and_project_pattern_is_scoped() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let global = Target::new(&repo, "codex", None, &tmp.path().join("client")).unwrap();
    let sel = Selection::new(&repo, &global, "guide", "guide").unwrap();
    repo.apply(&sel, "symlink", false).unwrap();
    let installed = Selection::new(&repo, &global, "guide", "guide").unwrap();
    assert!(
        installed
            .codex_invocation(&repo)
            .unwrap()
            .ends_with(&format!("<{}/guide/SKILL.md>", global.root.display()))
    );
    let origin = repo.source("guide").unwrap();
    let moved = origin.with_file_name("offline");
    fs::rename(&origin, &moved).unwrap();
    let broken = Selection::new(&repo, &global, "guide", "guide").unwrap();
    assert!(
        broken
            .codex_invocation(&repo)
            .unwrap_err()
            .to_string()
            .contains("managed global Codex installation")
    );
    fs::rename(&moved, &origin).unwrap();
    let project = tmp.path().join("a/api");
    repo.registration(Some(&project), "claude", Path::new("local/skills"))
        .unwrap()
        .commit(&repo, false)
        .unwrap();
    assert_eq!(repo.targets(Some(&project)).unwrap().len(), 3);
    assert_eq!(
        repo.targets(Some(&tmp.path().join("b/api"))).unwrap().len(),
        2
    );
    assert!(
        repo.registration(Some(&project), "claude", Path::new("../escape"))
            .is_err()
    );
}
fn enrollment_entry<'a>(doc: &'a mut Value, source_id: &str, default_mode: &str) -> &'a mut Value {
    let list = doc["enrollments"].as_array_mut().unwrap();
    let index = list
        .iter()
        .position(|entry| entry["sourceSkillId"] == source_id)
        .unwrap_or_else(|| {
            list.push(json!({
                "sourceSkillId": source_id,
                "placements": [],
                "lifecycle": "active",
                "remainingCleanupPlacements": [],
                "defaultApplyMode": default_mode,
            }));
            list.len() - 1
        });
    &mut list[index]
}

fn placement(e: &mut Value, id: &str, mode: Option<&str>) -> Disk<()> {
    if e["lifecycle"] == "deletion-pending" {
        return Err(Message::new("skill_error.enrollment_pending_deletion").into());
    }
    if e.get("placements").is_none() {
        e["placements"] = json!([])
    }
    let list = e["placements"]
        .as_array_mut()
        .ok_or(Message::new("skill_error.invalid_installation_placements"))?;
    match mode {
        Some(mode) => {
            if let Some(p) = list.iter_mut().find(|p| p["targetId"] == id) {
                p["applyMode"] = mode.into()
            } else {
                list.push(json!({"targetId":id,"applyMode":mode}))
            }
        }
        None => list.retain(|p| p["targetId"] != id),
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn unregisters_only_selected_global_placements_and_preserves_disk_contents() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let repo = Repository::at(&base.join("repo")).unwrap();
    let home = base.join("home");
    let extra = base.join("additional");
    repo.registration(None, "codex", &extra)
        .unwrap()
        .commit(&repo, false)
        .unwrap();
    let default = repo
        .default_global_target(&home, ProjectClient::Codex)
        .unwrap();
    let target = Target::new(&repo, "codex", None, &extra).unwrap();
    for (name, mode) in [("shared", "copy"), ("only", "symlink")] {
        repo.create(name).unwrap();
        repo.enroll_one(
            &Selection::new(&repo, &target, name, name).unwrap(),
            mode,
            false,
        )
        .unwrap();
        if name == "shared" {
            repo.enroll_one(
                &Selection::new(&repo, &default, name, name).unwrap(),
                mode,
                false,
            )
            .unwrap();
        }
    }
    fs::write(extra.join("shared/notes.md"), "keep this").unwrap();
    let disk_before = disk::stamp(&extra).unwrap();
    let cfg_before = fs::read(repo.root.join(CONFIG)).unwrap();
    let enroll_before = fs::read(repo.root.join(ENROLL)).unwrap();
    let plan = repo
        .unregistration(&home, None, ProjectClient::Codex, &extra)
        .unwrap();
    assert_eq!(
        plan.preview
            .installations
            .as_ref()
            .unwrap()
            .iter()
            .map(|item| (item.name.as_str(), item.mode))
            .collect::<Vec<_>>(),
        vec![("only", "symlink"), ("shared", "copy")]
    );
    assert!(
        plan.preview
            .placements
            .iter()
            .any(|p| p.name == "only" && p.stops_enrollment)
    );
    assert!(
        plan.preview
            .placements
            .iter()
            .any(|p| p.name == "shared" && !p.stops_enrollment)
    );
    assert_eq!(fs::read(repo.root.join(CONFIG)).unwrap(), cfg_before);
    assert_eq!(fs::read(repo.root.join(ENROLL)).unwrap(), enroll_before);
    plan.commit(&repo, &home).unwrap();
    assert!(repo.registered_targets(None).unwrap().is_empty());
    assert_eq!(disk::stamp(&extra).unwrap(), disk_before);
    assert!(default.path("shared").unwrap().is_dir());
    let record = enrollments(&repo).unwrap();
    assert_eq!(record["enrollments"].as_array().unwrap().len(), 1);
    assert_eq!(record["enrollments"][0]["sourceSkillId"], "shared");
    assert_eq!(
        record["enrollments"][0]["placements"][0]["targetId"],
        default.id
    );
}
