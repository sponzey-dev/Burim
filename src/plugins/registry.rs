use crate::i18n::Message;
use crate::skills::profiles::Profile;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub hook: String,
    pub executable: PathBuf,
}

impl Manifest {
    fn read(root: &Path) -> Result<Self> {
        let path = root.join("plugin.json");
        let meta = fs::metadata(&path).map_err(|error| {
            Message::new("plugins.read_manifest").with("detail", error.to_string())
        })?;
        if !meta.is_file() || meta.len() > 64 * 1024 {
            return Err(Message::new("plugins.manifest_size").into());
        }
        let manifest: Self = serde_json::from_slice(&fs::read(path)?)?;
        for field in [&manifest.id, &manifest.name, &manifest.description] {
            if field.trim().is_empty() || field.chars().any(char::is_control) {
                return Err(Message::new("plugins.invalid_fields").into());
            }
        }
        Ok(manifest)
    }
    pub fn compatible(&self) -> Result<()> {
        if self.version != 1 || self.hook != "alert-title" {
            return Err(Message::new("plugins.contract")
                .with("hook", &self.hook)
                .with("version", self.version.to_string())
                .into());
        }
        Ok(())
    }
    pub fn program(&self, root: &Path) -> Result<PathBuf> {
        if self
            .executable
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(Message::new("plugins.relative_executable").into());
        }
        let path = root.join(&self.executable).canonicalize()?;
        let meta = fs::metadata(&path)?;
        if !path.starts_with(root) || !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            return Err(Message::new("plugins.executable_required").into());
        }
        Ok(path)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub root: PathBuf,
    pub manifest: Manifest,
    #[serde(deserialize_with = "read_activation")]
    enabled: Activation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Activation {
    personal: bool,
    work: bool,
}

fn read_activation<'de, D: Deserializer<'de>>(
    reader: D,
) -> std::result::Result<Activation, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Legacy(bool),
        Profiles(Activation),
    }
    Ok(match Saved::deserialize(reader)? {
        Saved::Legacy(value) => Activation {
            personal: value,
            work: value,
        },
        Saved::Profiles(values) => values,
    })
}

impl Entry {
    pub fn enabled(&self, profile: Profile) -> bool {
        match profile {
            Profile::Personal => self.enabled.personal,
            Profile::Work => self.enabled.work,
        }
    }
    pub fn verify(&self) -> Result<PathBuf> {
        let current = Manifest::read(&self.root)?;
        current.compatible()?;
        if current != self.manifest {
            return Err(Message::new("plugins.declaration_changed").into());
        }
        current.program(&self.root)
    }
}
#[derive(Default, PartialEq, Eq, Serialize, Deserialize)]
struct Document {
    version: u32,
    plugins: Vec<Entry>,
}

fn read(path: &Path) -> Result<Vec<Entry>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let doc: Document = serde_json::from_slice(&bytes)?;
    if !matches!(doc.version, 1 | 2) {
        return Err(Message::new("plugins.settings_version").into());
    }
    let mut ids = BTreeSet::new();
    if doc
        .plugins
        .iter()
        .any(|e| !e.root.is_absolute() || !ids.insert(&e.manifest.id))
    {
        return Err(Message::new("plugins.invalid_registrations").into());
    }
    Ok(doc.plugins)
}
pub struct Registry {
    path: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    Added,
    AlreadyRegistered,
}

impl Registry {
    pub fn open() -> Result<Self> {
        let config = env::var_os("BURIM_PLUGIN_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .map(|h| PathBuf::from(h).join("Library/Application Support/Burim"))
            })
            .ok_or(Message::new("plugins.missing_config"))?;
        Self::open_at(config.join("plugins.json"))
    }

    pub(crate) fn open_at(path: PathBuf) -> Result<Self> {
        Ok(Self {
            entries: read(&path)?,
            path,
        })
    }
    pub fn register(&mut self, folder: &Path) -> Result<Registration> {
        let root = folder.canonicalize()?;
        let manifest = Manifest::read(&root)?;
        if manifest.compatible().is_ok() {
            manifest.program(&root)?;
        }
        if let Some(old) = self.entries.iter().find(|e| e.manifest.id == manifest.id) {
            if old.root == root && old.manifest == manifest {
                return Ok(Registration::AlreadyRegistered);
            }
            return Err(Message::new("plugins.duplicate_id")
                .with("path", old.root.display().to_string())
                .into());
        }
        let mut next = self.entries.clone();
        next.push(Entry {
            root,
            manifest,
            enabled: Activation::default(),
        });
        self.save(next)?;
        Ok(Registration::Added)
    }
    pub fn find(&self, id: &str) -> Result<&Entry> {
        self.entries
            .iter()
            .find(|e| e.manifest.id == id)
            .ok_or_else(|| Message::new("plugins.registration_removed").into())
    }
    pub fn change(&mut self, id: &str, profile: Profile, enabled: Option<bool>) -> Result<()> {
        let mut next = self.entries.clone();
        let pos = next
            .iter()
            .position(|e| e.manifest.id == id)
            .ok_or(Message::new("plugins.registration_removed"))?;
        if let Some(value) = enabled {
            if value {
                next[pos].verify()?;
            }
            match profile {
                Profile::Personal => next[pos].enabled.personal = value,
                Profile::Work => next[pos].enabled.work = value,
            }
        } else {
            next.remove(pos);
        }
        self.save(next)
    }
    fn save(&mut self, next: Vec<Entry>) -> Result<()> {
        let dir = self
            .path
            .parent()
            .ok_or(Message::new("plugins.invalid_config"))?;
        fs::create_dir_all(dir)?;
        let lock = fs::File::open(dir)?;
        lock.lock()?;
        if read(&self.path)? != self.entries {
            return Err(Message::new("plugins.settings_changed").into());
        }
        let mut tmp = NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(
            &mut tmp,
            &Document {
                version: 2,
                plugins: next.clone(),
            },
        )?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path)?;
        self.entries = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(root: &Path, version: u32) {
        fs::create_dir(root).unwrap();
        let executable = root.join("tag");
        fs::write(&executable, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            root.join("plugin.json"),
            serde_json::to_vec(&Manifest {
                id: "test-tags".into(),
                name: "Test tags".into(),
                description: "Test titles".into(),
                version,
                hook: "alert-title".into(),
                executable: "tag".into(),
            })
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn local_package_registration_persists_once_and_reports_reselection() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plugins.json");
        let root = temp.path().join("original");
        let copy = temp.path().join("copy");
        package(&root, 1);
        package(&copy, 1);
        let mut registry = Registry::open_at(path.clone()).unwrap();
        assert_eq!(registry.register(&root).unwrap(), Registration::Added);
        let mut reopened = Registry::open_at(path.clone()).unwrap();
        let entry = reopened.find("test-tags").unwrap();
        assert_eq!(entry.root, root.canonicalize().unwrap());
        assert!(!entry.enabled(Profile::Personal));
        assert!(!entry.enabled(Profile::Work));
        reopened
            .change("test-tags", Profile::Work, Some(true))
            .unwrap();
        let saved = fs::read(&path).unwrap();
        assert_eq!(
            reopened.register(&root).unwrap(),
            Registration::AlreadyRegistered
        );
        assert!(
            reopened
                .register(&copy)
                .unwrap_err()
                .to_string()
                .contains("ID already registered")
        );
        assert!(
            reopened
                .register(temp.path())
                .unwrap_err()
                .to_string()
                .contains("plugin.json")
        );
        assert_eq!(reopened.entries.len(), 1);
        assert!(reopened.find("test-tags").unwrap().enabled(Profile::Work));
        assert_eq!(fs::read(path).unwrap(), saved);
    }
}
