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
use serde_json::Value;
pub use sources::ImportSource;
use std::path::{Component, Path, PathBuf};
use std::{env, fs, io};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug)]
pub struct Repository {
    pub root: PathBuf,
}

#[derive(Default)]
pub struct Inventory {
    pub sources: Vec<String>,
    pub diagnostics: Vec<String>,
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
        return Err(format!("Invalid skill name: {name}"));
    }
    Ok(name)
}

/// Resolve existing ancestors too, so a missing destination behind a symlink
/// is compared against the actual install root before creating directories.
pub fn resolved(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(format!(
            "Choose an absolute path without '..': {}",
            path.display()
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(_) => path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| e.to_string())?;
            Ok(resolved(parent)?.join(path.file_name().ok_or("Invalid path")?))
        }
        Err(e) => Err(e.to_string()),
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
            .ok_or_else(|| "Choose a skill repository first.".into())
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
            return Err("An installation target cannot be the main repository.".into());
        }
        if root.exists() && !root.is_dir() {
            return Err("The repository must be a directory.".into());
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
            return Err(format!("Invalid repository entry: {}", relative.display()));
        }
        let path = self.root.join(relative);
        if resolved(&path)? != path {
            return Err(format!(
                "Unexpected link in repository path: {}",
                relative.display()
            ));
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
            Err(e) => return Err(e.to_string()),
        };
        let data: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid repository index: {e}"))?;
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
            return Err("Unrecognized or incomplete repository index.".into());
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
            Err(e) => return Err(e.to_string()),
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
                    return Err("Missing or nonregular manifest".into());
                }
                fs::read_to_string(p).map_err(|e| e.to_string())
            }) {
                Ok(_) => result.sources.push(name),
                Err(e) => result.diagnostics.push(format!("{name}/SKILL.md · {e}")),
            }
        }
        result.sources.sort();
        result.diagnostics.sort();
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
