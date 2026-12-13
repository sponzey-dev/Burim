use super::{Result, disk};
use crate::i18n::Message;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Personal,
    Work,
}

impl Profile {
    pub fn label(self) -> &'static str {
        match self {
            Self::Personal => "Personal",
            Self::Work => "Work",
        }
    }

    fn repository_file(self, home: &Path) -> PathBuf {
        let name = match self {
            // Keep the previous format and location for existing users.
            Self::Personal => "skills-repository.json",
            Self::Work => "work-skills-repository.json",
        };
        home.join("Library/Application Support/Burim").join(name)
    }

    fn active_file(home: &Path) -> PathBuf {
        home.join("Library/Application Support/Burim/active-profile.json")
    }

    pub fn last_used(home: &Path) -> Result<Self> {
        Ok(read_setting(&Self::active_file(home))?.unwrap_or_default())
    }

    pub fn select(self, home: &Path) -> disk::Disk<()> {
        write_setting(&Self::active_file(home), &self)
    }

    pub fn saved_root(self, home: &Path) -> Result<PathBuf> {
        Ok(
            read_setting(&self.repository_file(home))?
                .unwrap_or_else(|| home.join("SponzeySkills")),
        )
    }

    pub fn remember_root(self, home: &Path, root: &Path) -> disk::Disk<()> {
        write_setting(&self.repository_file(home), &root)
    }

    fn recent_file(self, home: &Path) -> PathBuf {
        home.join("Library/Application Support/Burim")
            .join(match self {
                Self::Personal => "personal-recent-folders.json",
                Self::Work => "work-recent-folders.json",
            })
    }

    pub fn recent_folders(self, home: &Path) -> Result<Vec<PathBuf>> {
        Ok(read_setting(&self.recent_file(home))?.unwrap_or_default())
    }

    pub fn remember_folder(self, home: &Path, folder: &Path) -> disk::Disk<()> {
        self.update_recent_folders(home, |folders| {
            if folders.first().is_some_and(|first| first == folder) {
                return false;
            }
            folders.retain(|previous| previous != folder);
            folders.insert(0, folder.to_owned());
            true
        })?;
        Ok(())
    }

    pub fn forget_folder(self, home: &Path, folder: &Path) -> disk::Disk<Vec<PathBuf>> {
        self.update_recent_folders(home, |folders| {
            let previous_len = folders.len();
            folders.retain(|previous| previous != folder);
            folders.len() != previous_len
        })
    }

    fn update_recent_folders(
        self,
        home: &Path,
        update: impl FnOnce(&mut Vec<PathBuf>) -> bool,
    ) -> disk::Disk<Vec<PathBuf>> {
        let path = self.recent_file(home);
        let directory = path
            .parent()
            .ok_or(Message::new("skill_error.missing_settings_directory"))?;
        fs::create_dir_all(directory)?;
        // Merge with the list last committed by any other window of this profile.
        let lock = fs::File::open(directory)?;
        lock.lock()?;
        let mut folders = self.recent_folders(home)?;
        if update(&mut folders) {
            stage_setting(directory, &folders)?.persist(path)?;
        }
        Ok(folders)
    }
}

fn read_setting<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| {
            Message::new("skill_error.invalid_setting")
                .with("path", path.display().to_string())
                .with("detail", error.to_string())
                .into()
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Message::new("skill_error.read_setting")
            .with("path", path.display().to_string())
            .with("detail", error.to_string())
            .into()),
    }
}

fn stage_setting(directory: &Path, value: &impl Serialize) -> disk::Disk<NamedTempFile> {
    let mut next = NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut next, value)?;
    next.write_all(b"\n")?;
    next.as_file().sync_all()?;
    Ok(next)
}

fn write_setting(path: &Path, value: &impl Serialize) -> disk::Disk<()> {
    let directory = path
        .parent()
        .ok_or(Message::new("skill_error.missing_settings_directory"))?;
    fs::create_dir_all(directory)?;
    let before = disk::stamp(path)?;
    let next = stage_setting(directory, value)?;
    let lock = fs::File::open(directory)?;
    lock.lock()?;
    if before != disk::stamp(path)? {
        return Err(Message::new("skill_error.changed_setting").into());
    }
    next.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_only_the_saved_path_in_the_selected_profile() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let a = home.join("first/api");
        let b = home.join("second/api");
        let c = home.join("third/api");
        fs::create_dir_all(&b).unwrap();
        for folder in [&c, &b, &a] {
            Profile::Work.remember_folder(home, folder).unwrap();
        }
        Profile::Personal.remember_folder(home, &b).unwrap();
        fs::rename(&b, home.join("moved")).unwrap();

        let remaining = vec![a, c];
        assert_eq!(Profile::Work.forget_folder(home, &b).unwrap(), remaining);
        assert_eq!(Profile::Work.recent_folders(home).unwrap(), remaining);
        assert_eq!(Profile::Personal.recent_folders(home).unwrap(), vec![b]);
    }

    #[test]
    fn restores_legacy_personal_and_independent_work_settings() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let default = home.join("SponzeySkills");
        assert_eq!(Profile::last_used(home).unwrap(), Profile::Personal);
        for profile in [Profile::Personal, Profile::Work] {
            assert_eq!(profile.saved_root(home).unwrap(), default);
        }
        let settings = home.join("Library/Application Support/Burim");
        fs::create_dir_all(&settings).unwrap();
        fs::write(settings.join("skills-repository.json"), br#""/legacy""#).unwrap();
        assert_eq!(
            Profile::Personal.saved_root(home).unwrap(),
            Path::new("/legacy")
        );
        assert_eq!(Profile::Work.saved_root(home).unwrap(), default);
        Profile::Work
            .remember_root(home, Path::new("/work"))
            .unwrap();
        Profile::Work.select(home).unwrap();
        assert_eq!(Profile::last_used(home).unwrap(), Profile::Work);
        assert_eq!(Profile::Work.saved_root(home).unwrap(), Path::new("/work"));
        assert_eq!(
            Profile::Personal.saved_root(home).unwrap(),
            Path::new("/legacy")
        );
    }
}
