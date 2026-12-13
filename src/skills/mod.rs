//! The on-disk library shared with Sponzey Skills Manager.
pub mod analysis;
pub mod backups;
pub mod clipboard;
pub mod disk;
mod hash;
pub mod profiles;
pub mod rename;
mod sources;
pub mod targets;
use crate::i18n::{Message, Text};
use serde_json::Value;
pub use sources::ImportSource;
use std::path::{Component, Path, PathBuf};
use std::{env, fs, io};

pub type Result<T> = std::result::Result<T, Text>;

#[derive(Clone, Debug)]
pub struct Repository {
    pub root: PathBuf,
}

#[derive(Default)]
pub struct Inventory {
    pub sources: Vec<String>,
    pub diagnostics: Vec<Text>,
}

fn installed_path(path: &Path) -> bool {
    path.ancestors()
        .any(|p| p.ends_with(".agents/skills") || p.ends_with(".claude/skills"))
}

pub fn skill_name(name: &str) -> Result<&str> {
    if name.trim().is_empty()
        || name.contains(['/', '\\', '\0'])
        || name.chars().any(char::is_control)
        || !matches!(
            Path::new(name).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        )
    {
        return Err(Message::new("skill_error.invalid_name")
            .with("name", name)
            .into());
    }
    Ok(name)
}

/// Resolve existing ancestors too, so a missing destination behind a symlink
/// is compared against the actual install root before creating directories.
pub fn resolved(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Message::new("skill_error.absolute_path")
            .with("path", path.display().to_string())
            .into());
    }
    match fs::symlink_metadata(path) {
        Ok(_) => path.canonicalize().map_err(|error| {
            Message::new("skill_error.path")
                .with("path", path.display().to_string())
                .with("detail", error.to_string())
                .into()
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| e.to_string())?;
            Ok(resolved(parent)?.join(
                path.file_name()
                    .ok_or(Message::new("skill_error.invalid_path"))?,
            ))
        }
        Err(e) => Err(e.to_string().into()),
    }
}

impl Repository {
    pub fn configured(profile: profiles::Profile) -> Result<Self> {
        Self::at(&Self::configured_path(profile)?)
    }
    pub fn configured_path(profile: profiles::Profile) -> Result<PathBuf> {
        if let Some(path) = env::var_os("BURIM_SKILLS_REPOSITORY") {
            return Ok(PathBuf::from(path));
        }
        profile.saved_root(&Self::skills_home()?)
    }
    pub fn skills_home() -> Result<PathBuf> {
        env::var_os("BURIM_SKILLS_HOME")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
            .ok_or_else(|| Message::new("skill_error.choose_repository").into())
    }
    pub fn remember(&self, profile: profiles::Profile) -> disk::Disk<()> {
        if env::var_os("BURIM_SKILLS_REPOSITORY").is_some() {
            return Ok(());
        }
        profile.remember_root(&Self::skills_home()?, &self.root)
    }

    pub fn at(path: &Path) -> Result<Self> {
        let root = resolved(path)?;
        let home = Self::skills_home()?;
        let encloses_global = [".agents/skills", ".claude/skills"].iter().any(|p| {
            resolved(&home.join(p)).is_ok_and(|p| p.starts_with(&root) || root.starts_with(&p))
        });
        if installed_path(path) || installed_path(&root) || encloses_global {
            return Err(Message::new("skill_error.installation_is_repository").into());
        }
        if root.exists() && !root.is_dir() {
            return Err(Message::new("skill_error.repository_not_directory").into());
        }
        let repo = Self { root };
        for entry in ["skills", "backups", ".sponzey"] {
            repo.child(Path::new(entry))?;
        }
        Ok(repo)
    }

    pub fn child(&self, relative: &Path) -> Result<PathBuf> {
        if relative.is_absolute()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(Message::new("skill_error.invalid_entry")
                .with("path", relative.display().to_string())
                .into());
        }
        let path = self.root.join(relative);
        if resolved(&path)? != path {
            return Err(Message::new("skill_error.unexpected_link")
                .with("path", relative.display().to_string())
                .into());
        }
        Ok(path)
    }

    pub fn source(&self, name: &str) -> Result<PathBuf> {
        self.child(&Path::new("skills").join(skill_name(name)?))
    }

    pub fn index(&self) -> Result<Option<Value>> {
        let path = self.child(Path::new(".sponzey/index.json"))?;
        let bytes = match fs::read(path) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string().into()),
        };
        let data: Value = serde_json::from_slice(&bytes).map_err(|error| {
            Message::new("skill_error.invalid_index").with("detail", error.to_string())
        })?;
        if data["schemaVersion"] != 1
            || data["indexedAt"].as_str().is_none()
            || !data["sources"].as_array().is_some_and(|entries| {
                entries.iter().all(|s| {
                    [
                        "sourceId",
                        "sourceName",
                        "sourcePath",
                        "indexedAt",
                        "indexStatus",
                    ]
                    .iter()
                    .all(|k| s[k].as_str().is_some_and(|v| !v.is_empty()))
                })
            })
        {
            return Err(Message::new("skill_error.incomplete_index").into());
        }
        Ok(Some(data))
    }

    pub fn inventory(&self) -> Result<Inventory> {
        let mut result = Inventory::default();
        self.index()?;
        let dir = self.child(Path::new("skills"))?;
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(result),
            Err(e) => return Err(e.to_string().into()),
        };
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if !kind.is_dir() && !kind.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".burim-stage-") {
                continue;
            }
            let manifest = Path::new("skills").join(&name).join("SKILL.md");
            match self.child(&manifest).and_then(|p| {
                if !p.is_file() {
                    return Err(Message::new("skill_error.missing_manifest").into());
                }
                fs::read_to_string(p).map_err(|e| e.to_string().into())
            }) {
                Ok(_) => result.sources.push(name),
                Err(error) => result.diagnostics.push(
                    Message::new("skill_error.inventory_entry")
                        .with("path", format!("{name}/SKILL.md"))
                        .with_text("detail", error)
                        .into(),
                ),
            }
        }
        result.sources.sort();
        result.diagnostics.sort_by_cached_key(ToString::to_string);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_install_root_and_unreadable_index_before_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("p/.agents/skills");
        assert!(super::Repository::at(&install).is_err());
        assert!(!install.exists());
        let repo = super::Repository::at(tmp.path()).unwrap();
        std::fs::create_dir(repo.root.join(".sponzey")).unwrap();
        let index = repo.root.join(".sponzey/index.json");
        std::fs::write(&index, br#"{"schemaVersion":999,"sources":[]}"#).unwrap();
        assert!(repo.inventory().is_err());
        assert_eq!(
            std::fs::read_to_string(index).unwrap(),
            r#"{"schemaVersion":999,"sources":[]}"#
        );
    }
}

#[cfg(test)]
mod source_tests;
