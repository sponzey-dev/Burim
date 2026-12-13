use super::disk::{self, Change, Disk};
use super::{Repository, skill_name};
use crate::i18n::Message;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn read_archive(path: &Path) -> Disk<Value> {
    let data = disk::json_file(path)
        .map_err(|err| Message::new("skill_error.read_archive").with_text("detail", err.into()))?;
    if data["format"] != "sponzey-skill-archive-v1" {
        return Err(Message::new("skill_error.archive_format").into());
    }
    Ok(data)
}

impl Repository {
    pub fn source_stamp(&self, name: &str) -> Disk<String> {
        disk::stamp(&self.source(name)?)?.ok_or_else(|| {
            Message::new("skill_error.source_missing")
                .with("name", name)
                .into()
        })
    }

    pub(super) fn index_change(
        &self,
        edit: impl FnOnce(&mut Vec<Value>) -> Disk<()>,
    ) -> Disk<Change> {
        let path = self.child(Path::new(".sponzey/index.json"))?;
        let mut change = Change::new(&path, disk::stamp(&path)?)?;
        let mut index = self
            .index()?
            .unwrap_or_else(|| json!({"schemaVersion":1,"sources":[]}));
        edit(
            index["sources"]
                .as_array_mut()
                .ok_or(Message::new("skill_error.index_entries"))?,
        )?;
        index["indexedAt"] = now().into();
        disk::write_json(&change.staged(), &index)?;
        Ok(change)
    }

    pub(super) fn add_source(&self, name: &str, write: impl FnOnce(&Path) -> Disk<()>) -> Disk<()> {
        disk::commit(self.stage_source(name, write)?)
    }

    pub(super) fn stage_source(
        &self,
        name: &str,
        write: impl FnOnce(&Path) -> Disk<()>,
    ) -> Disk<Vec<Change>> {
        self.index()?;
        let dest = self.source(name)?;
        if dest.symlink_metadata().is_ok() {
            return Err(Message::new("skill_error.source_exists")
                .with("name", name)
                .into());
        }
        let mut change = Change::new(&dest, None)?;
        let staged = change.staged();
        write(&staged)?;
        let manifest = staged.join("SKILL.md");
        if !manifest.symlink_metadata()?.is_file() {
            return Err(Message::new("skill_error.regular_skill_manifest").into());
        }
        fs::read_to_string(manifest)?;
        let hash = super::hash::content_hash(&staged)?;
        let index = self.index_change(|entries| {
            if entries
                .iter()
                .any(|s| s["sourceName"] == name || s["sourceId"] == name)
            {
                return Err(Message::new("skill_error.source_registration_exists")
                    .with("name", name)
                    .into());
            }
            entries.push(json!({
                "sourceId": name, "sourceName": name, "sourcePath": dest,
                "indexedAt": now(), "sourceHash": hash, "indexStatus": "indexed"
            }));
            Ok(())
        })?;
        Ok(vec![change, index])
    }

    pub fn create(&self, name: &str) -> Disk<()> {
        self.add_source(name, |dst| {
            fs::create_dir(dst)?;
            let manifest = format!("---\nname: {name}\ndescription: Describe when to use this skill.\n---\n\n# {name}\n");
            fs::write(dst.join("SKILL.md"), manifest)?;
            Ok(())
        })
    }
    pub fn import_folder(&self, path: &Path, name: &str, origin: &Value) -> Disk<()> {
        let source = path.canonicalize()?;
        if self.source(name)?.starts_with(&source) {
            return Err(Message::new("skill_error.source_contains_destination").into());
        }
        self.add_source(name, |dst| {
            disk::copy_tree(&source, dst)?;
            let marker = dst.join(".sponzey-source.json");
            if marker.symlink_metadata().is_ok() {
                fs::remove_file(&marker)?;
            }
            disk::write_json(&marker, &json!({"origin":origin}))
        })
    }

    pub fn archive_name(path: &Path) -> Disk<String> {
        let data = read_archive(path)?;
        Ok(data["skillName"].as_str().unwrap_or_default().to_owned())
    }

    pub fn import_archive(&self, archive: &Path, name: &str) -> Disk<()> {
        let data = read_archive(archive)?;
        let files = data["files"]
            .as_object()
            .ok_or(Message::new("skill_error.archive_files_missing"))?;
        self.add_source(name, |stage| {
            fs::create_dir(stage)?;
            for (relative, body) in files {
                let relative = relative.replace('\\', "/");
                let path = Path::new(&relative);
                if relative.is_empty()
                    || path
                        .components()
                        .any(|part| !matches!(part, Component::Normal(_)))
                {
                    return Err(Message::new("skill_error.invalid_archive_entry").into());
                }
                let dest = stage.join(path);
                fs::create_dir_all(dest.parent().unwrap())?;
                let mut out = fs::File::create_new(dest)?;
                std::io::Write::write_all(
                    &mut out,
                    body.as_str()
                        .ok_or(Message::new("skill_error.archive_requires_text"))?
                        .as_bytes(),
                )?;
            }
            super::targets::marker_write(
                stage,
                ".sponzey-source.json",
                &json!({
                    "origin": {"type": "archive", "archivePath": archive}
                }),
            )
        })
    }

    pub fn export(&self, name: &str, archive: &Path) -> Disk<()> {
        let root = self.source(name)?;
        if !archive.is_absolute() || super::resolved(archive)?.starts_with(&root) {
            return Err(Message::new("skill_error.export_outside_skill").into());
        }
        match archive.symlink_metadata() {
            Ok(_) => {
                return Err(Message::new("skill_error.archive_exists")
                    .with("path", archive.display().to_string())
                    .into());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let before = self.source_stamp(name)?;
        fn files(root: &Path, dir: &Path, map: &mut serde_json::Map<String, Value>) -> Disk<()> {
            for e in disk::children(dir)? {
                let path = e.path();
                let kind = e.file_type()?;
                if kind.is_dir() {
                    files(root, &path, map)?;
                } else if kind.is_file() {
                    let key = path
                        .strip_prefix(root)?
                        .to_str()
                        .ok_or(Message::new("skill_error.archive_utf8"))?;
                    let body = fs::read_to_string(&path).map_err(|error| {
                        Message::new("skill_error.archive_read_entry")
                            .with("path", key)
                            .with("detail", error.to_string())
                    })?;
                    map.insert(key.to_owned(), body.into());
                } else {
                    return Err(Message::new("skill_error.archive_unsupported_entry")
                        .with("path", path.display().to_string())
                        .into());
                }
            }
            Ok(())
        }
        let mut entries = serde_json::Map::new();
        files(&root, &root, &mut entries)?;
        if self.source_stamp(name)? != before {
            return Err(Message::new("skill_error.source_changed_export").into());
        }
        let mut change = Change::new(archive, None)?;
        disk::write_json(
            &change.staged(),
            &json!({"format":"sponzey-skill-archive-v1","skillName":name,"files":entries}),
        )?;
        disk::commit(vec![change])
    }

    pub fn deletion_stamp(&self, name: &str) -> Disk<String> {
        Ok(format!(
            "{}:{:?}:{:?}",
            self.source_stamp(name)?,
            disk::stamp(&self.child(Path::new(".sponzey/index.json"))?)?,
            disk::stamp(&self.child(Path::new(".sponzey/global-enrollments.json"))?)?
        ))
    }
    pub fn delete_source(&self, name: &str, observed: &str) -> Disk<()> {
        if self.deletion_stamp(name)? != observed {
            return Err(Message::new("skill_error.remove_source_review").into());
        }
        let dest = self.source(name)?;
        let change = Change::new(&dest, Some(self.source_stamp(name)?))?;
        let index = self.index_change(|entries| {
            entries.retain(|s| s["sourceName"] != name);
            Ok(())
        })?;
        let mut changes = vec![change, index];
        if let Some(record) = self.disable_enrollment(name)? {
            changes.push(record)
        }
        if self.deletion_stamp(name)? != observed {
            return Err(Message::new("skill_error.source_changed_deletion").into());
        }
        disk::commit(changes)
    }
}

pub struct ImportSource {
    _checkout: Option<TempDir>,
    pub candidates: Vec<(String, PathBuf)>,
    pub origin: Value,
}

impl ImportSource {
    pub fn discover(input: &str) -> Disk<Self> {
        let (checkout, root, origin) =
            if let Some(github) = input.strip_prefix("https://github.com/") {
                let parts: Vec<_> = github.trim_end_matches('/').split('/').collect();
                if parts.len() < 2
                    || parts.iter().any(|s| {
                        skill_name(s).is_err() || s.starts_with('-') || s.contains(['?', '#'])
                    })
                {
                    return Err(Message::new("skill_error.github_url").into());
                }
                if parts.len() > 2 && (parts[2] != "tree" || parts.len() < 4) {
                    return Err(Message::new("skill_error.github_tree").into());
                }
                let url = format!(
                    "https://github.com/{}/{}.git",
                    parts[0],
                    parts[1].trim_end_matches(".git")
                );
                let checkout = tempfile::tempdir()?;
                let cloned = checkout
                    .path()
                    .join(skill_name(parts[1].trim_end_matches(".git"))?);
                let mut git = Command::new("git");
                git.args(["clone", "--quiet", "--depth", "1"]);
                if parts.len() > 3 {
                    git.args(["--branch", parts[3]]);
                }
                let status = git
                    .arg("--")
                    .arg(url)
                    .arg(&cloned)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .output()?;
                if !status.status.success() {
                    return Err(Message::new("skill_error.github_clone").into());
                }
                fs::remove_dir_all(cloned.join(".git"))?;
                let sub = parts.get(4..).unwrap_or(&[]).join("/");
                let root = cloned.join(sub).canonicalize()?;
                if !root.starts_with(cloned.canonicalize()?) {
                    return Err(Message::new("skill_error.github_directory").into());
                }
                (
                    Some(checkout),
                    root,
                    json!({"type":"github","reference":input}),
                )
            } else {
                let root = Path::new(input).canonicalize()?;
                (
                    None,
                    root.clone(),
                    json!({"type":"local","sourcePath":root}),
                )
            };
        fn find(root: &Path, dir: &Path, list: &mut Vec<(String, PathBuf)>) -> Disk<()> {
            if dir
                .join("SKILL.md")
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
            {
                let label = if dir == root {
                    dir.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    dir.strip_prefix(root)?.display().to_string()
                };
                list.push((label, dir.into()));
                return Ok(());
            }
            for e in disk::children(dir)? {
                if e.file_type()?.is_dir() && e.file_name() != ".git" {
                    find(root, &e.path(), list)?;
                }
            }
            Ok(())
        }
        let mut candidates = Vec::new();
        find(&root, &root, &mut candidates)?;
        if candidates.is_empty() {
            return Err(Message::new("skill_error.readable_source").into());
        }
        Ok(Self {
            _checkout: checkout,
            candidates,
            origin,
        })
    }
}
