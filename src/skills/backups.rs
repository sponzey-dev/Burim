use super::{
    Repository, analysis,
    disk::{self, Change, Disk},
    hash::content_hash,
    skill_name,
    targets::{APPLIED, Selection, Target, marker_write},
};
use crate::i18n::Message;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const MARKER: &str = ".sponzey-backup.json";
#[derive(Clone)]
pub struct Snapshot {
    pub name: String,
    pub id: String,
    pub metadata: Value,
    pub(crate) stamp: String,
}
fn location(repo: &Repository, name: &str, id: &str) -> Disk<PathBuf> {
    Ok(repo.child(
        &Path::new("backups")
            .join(skill_name(name)?)
            .join(skill_name(id)?),
    )?)
}
fn payload(repo: &Repository, s: &Selection) -> Disk<PathBuf> {
    s.check(repo)?;
    let path = s.target.path(&s.installed)?;
    if path.symlink_metadata()?.is_symlink() {
        let src = repo
            .inspect(&s.target, &s.installed)?
            .source
            .ok_or(Message::new("skill_error.unmanaged_link"))?;
        let root = repo.source(&src)?;
        if path.canonicalize()? != root {
            return Err(Message::new("skill_error.link_changed").into());
        }
        Ok(root)
    } else {
        Ok(path)
    }
}
fn clean_marker(path: &Path) -> Disk<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn verified_copy(src: &Path, dest: &Path) -> Disk<()> {
    let hash = content_hash(src)?;
    disk::copy_tree(src, dest)?;
    if content_hash(dest)? != hash {
        return Err(Message::new("skill_error.copy_verification").into());
    }
    Ok(())
}

impl Repository {
    pub fn backup_destination(&self, name: &str, id: &str) -> Disk<PathBuf> {
        if id.starts_with(".burim-stage-") {
            return Err(Message::new("skill_error.temporary_name").into());
        }
        location(self, name, id)
    }

    pub fn backup(&self, s: &Selection, id: &str) -> Disk<Snapshot> {
        let src = payload(self, s)?;
        let dest = self.backup_destination(&s.installed, id)?;
        let mut change = Change::new(&dest, None)?;
        let stage = change.staged();
        verified_copy(&src, &stage)?;
        marker_write(
            &stage,
            MARKER,
            &json!({"type":"target-backup","targetId":s.target.id,"targetPath":s.target.path(&s.installed)?,"skillName":s.installed,"snapshotId":id}),
        )?;
        disk::commit_checked(vec![change], || s.check(self))?;
        Snapshot::open(self, &s.installed, id)
    }
    pub fn snapshots(&self) -> Disk<Vec<(String, Disk<Snapshot>)>> {
        let mut list = vec![];
        let root = self.child(Path::new("backups"))?;
        if !root.exists() {
            return Ok(list);
        }
        for skill in disk::children(&root)? {
            if !skill.file_type()?.is_dir() {
                continue;
            }
            let name = skill
                .file_name()
                .into_string()
                .map_err(|_| "Invalid backup directory name")?;
            self.read_snapshots(&name, &skill.path(), &mut list)?;
        }
        Ok(list)
    }
    pub fn snapshots_for(&self, name: &str) -> Disk<Vec<(String, Disk<Snapshot>)>> {
        let mut list = vec![];
        let path = self.child(&Path::new("backups").join(skill_name(name)?))?;
        if !path.exists() {
            return Ok(list);
        }
        self.read_snapshots(name, &path, &mut list)?;
        Ok(list)
    }
    fn read_snapshots(
        &self,
        name: &str,
        path: &Path,
        list: &mut Vec<(String, Disk<Snapshot>)>,
    ) -> Disk<()> {
        for id in disk::children(path)? {
            let id_name = id
                .file_name()
                .into_string()
                .map_err(|_| "Invalid snapshot name")?;
            if id.file_type()?.is_dir() && !id_name.starts_with(".burim-stage-") {
                list.push((
                    format!("{name}/{id_name}"),
                    Snapshot::open(self, name, &id_name),
                ));
            }
        }
        Ok(())
    }
    pub fn transfer_destination(&self, name: &str) -> Disk<PathBuf> {
        if name.starts_with(".burim-stage-") {
            return Err(Message::new("skill_error.temporary_source_name")
                .with("name", name)
                .into());
        }
        Ok(self.source(name)?)
    }

    pub fn transfer(&self, s: &Selection, new: &str, moving: bool) -> Disk<()> {
        self.transfer_destination(new)?;
        let src = payload(self, s)?;
        let mut changes=self.stage_source(new,|stage|{
            verified_copy(&src,stage)?;
            clean_marker(&stage.join(APPLIED))?;
            marker_write(stage,".sponzey-source.json",&json!({"origin":{"type":if moving{"target-move"}else{"target-copy"},"targetId":s.target.id,"targetPath":s.target.path(&s.installed)?}}))
        })?;
        if moving {
            changes.extend(self.remove_changes(s, true)?)
        }
        disk::commit_checked(changes, || s.check(self))
    }
}
impl Snapshot {
    pub fn open(repo: &Repository, name: &str, id: &str) -> Disk<Self> {
        let path = location(repo, name, id)?;
        let stamp = disk::stamp(&path)?.ok_or(Message::new("skill_error.missing_snapshot"))?;
        let marker = path.join(MARKER);
        if !marker.symlink_metadata()?.is_file() {
            return Err(Message::new("skill_error.backup_marker").into());
        }
        let metadata = disk::json_file(&marker)?;
        if metadata["type"] != "target-backup"
            || metadata["skillName"] != name
            || metadata["snapshotId"] != id
            || metadata["targetId"].as_str().is_none()
            || metadata["targetPath"].as_str().is_none()
            || !disk::supported_metadata(&metadata)
        {
            return Err(Message::new("skill_error.backup_format").into());
        }
        Ok(Self {
            name: name.into(),
            id: id.into(),
            metadata,
            stamp,
        })
    }
    fn checked(&self, repo: &Repository) -> Disk<PathBuf> {
        let path = location(repo, &self.name, &self.id)?;
        if disk::stamp(&path)?.as_ref() != Some(&self.stamp) {
            return Err(Message::new("skill_error.backup_changed").into());
        }
        Ok(path)
    }
    pub fn compare(&self, repo: &Repository, s: &Selection) -> Disk<Vec<Message>> {
        let rows = compare_contents(
            &self.checked(repo)?,
            &payload(repo, s)?,
            "effect.only_backup",
        )?;
        self.checked(repo)?;
        s.check(repo)?;
        Ok(rows)
    }
    pub fn matches_target(&self, target: &Target, path: &Path) -> bool {
        self.metadata["targetId"] == target.id
            && self.metadata["targetPath"].as_str().map(Path::new) == Some(path)
    }

    pub fn is_copy_backup(&self, repo: &Repository) -> Disk<bool> {
        Ok(self.copy_metadata(repo)?.is_some())
    }

    fn copy_metadata(&self, repo: &Repository) -> Disk<Option<Value>> {
        let root = self.checked(repo)?;
        let marker = root.join(APPLIED);
        match marker.symlink_metadata() {
            Ok(entry) if entry.is_file() => {}
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let meta = disk::json_file(&marker)?;
        let managed_copy = disk::supported_metadata(&meta)
            && meta["applyMode"] == "copy"
            && meta["targetId"] == self.metadata["targetId"];
        Ok(managed_copy.then_some(meta))
    }

    pub fn recovery_selection(&self, repo: &Repository, target: &Target) -> Disk<Selection> {
        let destination = target.path(&self.name)?;
        if !self.matches_target(target, &destination) {
            return Err(Message::new("skill_error.backup_other").into());
        }
        super::rename::require_vacant(&destination)?;
        let metadata = self
            .copy_metadata(repo)?
            .ok_or(Message::new("skill_error.choose_copy_backup"))?;
        let id = metadata["sourceSkillId"]
            .as_str()
            .ok_or(Message::new("skill_error.backup_identity"))?;
        let recorded = metadata["sourcePath"]
            .as_str()
            .ok_or(Message::new("skill_error.backup_path"))?;
        let index = repo.index()?;
        let mut matches = index
            .iter()
            .flat_map(|doc| doc["sources"].as_array().unwrap())
            .filter(|entry| entry["sourceId"] == id);
        let source = if let Some(entry) = matches.next() {
            let same_path = entry["sourcePath"] == recorded
                || entry["previousSourcePaths"]
                    .as_array()
                    .is_some_and(|paths| paths.iter().any(|path| path == recorded));
            if matches.next().is_some() || !same_path {
                return Err(Message::new("skill_error.identify_source").into());
            }
            entry["sourceName"].as_str().unwrap()
        } else if repo.source(id)? == Path::new(recorded) {
            id
        } else {
            return Err(Message::new("skill_error.identify_source").into());
        };
        if !repo.source(source)?.join("SKILL.md").is_file() || repo.source_id(source)? != id {
            return Err(Message::new("skill_error.identify_source").into());
        }
        let selection = Selection::new(repo, target, &self.name, source)?;
        if selection.target_stamp.is_some() {
            return Err(Message::new("skill_error.restore_path_occupied").into());
        }
        Ok(selection)
    }

    #[allow(dead_code)] // Used by the desktop's restore confirmation.
    pub fn restore_preview(
        &self,
        repo: &Repository,
        s: &Selection,
    ) -> Disk<(Vec<Message>, Option<Message>)> {
        let root = self.checked(repo)?;
        let report = analysis::analyze(&root, &self.name)?;
        report.gate(true)?;
        let current = s
            .target_stamp
            .as_ref()
            .map(|_| payload(repo, s))
            .transpose()?;
        let effects = compare_entries(
            &root,
            current.as_deref(),
            ["effect.overwrite", "effect.restore", "effect.delete"],
            Comparison::Tree,
        )?;
        self.checked(repo)?;
        s.check(repo)?;
        Ok((effects, report.warning(false)))
    }
    pub fn restore(&self, repo: &Repository, s: &Selection, confirmed: bool) -> Disk<()> {
        self.restore_copy(repo, s, confirmed, false)
    }

    pub fn recover_copy(&self, repo: &Repository, s: &Selection, confirmed: bool) -> Disk<()> {
        if self.recovery_selection(repo, &s.target)? != *s {
            return Err(Message::new("skill_error.restore_changed").into());
        }
        self.restore_copy(repo, s, confirmed, true)
    }

    fn restore_copy(
        &self,
        repo: &Repository,
        s: &Selection,
        confirmed: bool,
        recovering: bool,
    ) -> Disk<()> {
        let root = self.checked(repo)?;
        s.check(repo)?;
        if s.installed != self.name {
            return Err(Message::new("skill_error.backup_name_mismatch").into());
        }
        analysis::analyze(&root, &self.name)?.gate(confirmed)?;
        let dest = s.target.path(&self.name)?;
        let mut change = Change::new(&dest, s.target_stamp.clone())?;
        let staged = change.staged();
        verified_copy(&root, &staged)?;
        clean_marker(&staged.join(MARKER))?;
        let marker = staged.join(APPLIED);
        let mut meta = if marker.symlink_metadata().is_ok() {
            if !marker.symlink_metadata()?.is_file() {
                return Err(Message::new("skill_error.applied_metadata_link").into());
            }
            disk::json_file(&marker)?
        } else {
            Value::Null
        };
        if !meta.is_null() && !disk::supported_metadata(&meta) {
            return Err(Message::new("skill_error.applied_metadata_unsupported").into());
        }
        if repo.source(&s.source)?.is_dir() || meta.is_object() {
            if !meta.is_object() {
                meta = json!({"sourceSkillId":repo.source_id(&s.source)?,"sourcePath":repo.source(&s.source)?})
            }
            meta["applyMode"] = "copy".into();
            meta["targetId"] = s.target.id.clone().into();
            if recovering {
                meta["sourcePath"] = json!(repo.source(&s.source)?);
            }
            if s.target_stamp.is_some() {
                let current = repo.inspect(&s.target, &s.installed)?.metadata;
                if let Some(fields) = current.as_object() {
                    for (key, value) in fields {
                        if !matches!(
                            key.as_str(),
                            "sourceSkillId"
                                | "sourcePath"
                                | "targetId"
                                | "applyMode"
                                | "sourceHash"
                                | "targetHash"
                        ) {
                            meta[key] = value.clone();
                        }
                    }
                }
            }
            marker_write(&staged, APPLIED, &meta)?;
        }
        self.checked(repo)?;
        s.check(repo)?;
        let mut changes = vec![change];
        if let Some(record) = repo.mode_record(s, "copy", recovering)? {
            changes.push(record)
        }
        disk::commit_checked(changes, || {
            self.checked(repo)?;
            s.check(repo)
        })
    }
    pub fn promote(&self, repo: &Repository, name: &str) -> Disk<()> {
        if name.starts_with(".burim-stage-") {
            return Err(Message::new("skill_error.temporary_source_name")
                .with("name", name)
                .into());
        }
        let root = self.checked(repo)?;
        let changes = repo.stage_source(name, |s| {
            verified_copy(&root, s)?;
            clean_marker(&s.join(MARKER))?;
            clean_marker(&s.join(APPLIED))?;
            marker_write(
                s,
                ".sponzey-source.json",
                &json!({"origin":{"type":"backup-promoted","backupPath":root}}),
            )
        })?;
        disk::commit_checked(changes, || self.checked(repo).map(|_| ()))
    }
    pub fn delete(self, repo: &Repository) -> Disk<()> {
        let path = self.checked(repo)?;
        disk::commit(vec![Change::new(&path, Some(self.stamp))?])
    }
}

pub fn compare_contents(
    reference: &Path,
    target: &Path,
    reference_only: &'static str,
) -> Disk<Vec<Message>> {
    compare_entries(
        reference,
        Some(target),
        [
            "effect.modified",
            reference_only,
            "effect.only_installation",
        ],
        Comparison::Files,
    )
}

#[allow(dead_code)] // Used by the desktop's copy sync confirmation.
pub fn sync_copy_effects(source: &Path, installation: &Path) -> Disk<Vec<Message>> {
    compare_entries(
        source,
        Some(installation),
        ["effect.overwrite", "effect.add", "effect.delete"],
        Comparison::SyncCopy,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Files,
    Tree,
    SyncCopy,
}

fn compare_entries(
    reference: &Path,
    target: Option<&Path>,
    [modified, reference_only, target_only]: [&'static str; 3],
    comparison: Comparison,
) -> Disk<Vec<Message>> {
    fn map(
        root: &Path,
        dir: &Path,
        files: &mut BTreeMap<PathBuf, String>,
        include_links_and_dirs: bool,
    ) -> Disk<()> {
        for e in disk::children(dir)? {
            let p = e.path();
            let kind = e.file_type()?;
            let relative = p.strip_prefix(root)?;
            if kind.is_dir() {
                if include_links_and_dirs {
                    files.insert(relative.into(), "directory".into());
                }
                map(root, &p, files, include_links_and_dirs)?;
            } else if (kind.is_file() || include_links_and_dirs && kind.is_symlink())
                && !disk::METADATA.contains(&e.file_name().to_str().unwrap_or(""))
            {
                files.insert(
                    relative.into(),
                    disk::stamp(&p)?.ok_or(Message::new("skill_error.file_disappeared"))?,
                );
            }
        }
        Ok(())
    }
    let include_links_and_dirs = comparison != Comparison::Files;
    let mut a = BTreeMap::new();
    let mut b = BTreeMap::new();
    map(reference, reference, &mut a, include_links_and_dirs)?;
    if let Some(target) = target {
        map(target, target, &mut b, include_links_and_dirs)?;
    }
    fn covered_by_children(entries: &BTreeMap<PathBuf, String>, path: &Path, value: &str) -> bool {
        use std::ops::Bound::{Excluded, Unbounded};
        value == "directory"
            && entries
                .range::<Path, _>((Excluded(path), Unbounded))
                .next()
                .is_some_and(|(next, _)| next.starts_with(path))
    }

    let mut rows = vec![];
    for p in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let state = match (a.get(p), b.get(p)) {
            (Some(x), Some(y)) if x == y => continue,
            (Some(_), Some(_)) => modified,
            (Some(value), None) => {
                if comparison == Comparison::SyncCopy && covered_by_children(&a, p, value) {
                    continue;
                }
                reference_only
            }
            (None, Some(value)) => {
                if comparison == Comparison::SyncCopy && covered_by_children(&b, p, value) {
                    continue;
                }
                target_only
            }
            (None, None) => unreachable!(),
        };
        rows.push(Message::new(state).with("path", p.display().to_string()))
    }
    Ok(rows)
}
