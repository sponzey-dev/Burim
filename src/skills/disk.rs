use crate::i18n::{Message, Text};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::{fs, io};
use tempfile::TempDir;

pub type Disk<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const METADATA: [&str; 3] = [
    ".sponzey-source.json",
    ".sponzey-applied.json",
    ".sponzey-backup.json",
];

pub fn children(path: &Path) -> Disk<Vec<fs::DirEntry>> {
    let mut entries = path.read_dir()?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

pub fn supported_metadata(value: &Value) -> bool {
    value.is_object()
        && value
            .get("schemaVersion")
            .is_none_or(|v| matches!(v.as_u64(), Some(1 | 2)))
}

pub fn json_file(path: &Path) -> Disk<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
pub fn write_json(path: &Path, value: &Value) -> Disk<()> {
    let mut body = serde_json::to_vec_pretty(value)?;
    body.push(b'\n');
    fs::write(path, body)?;
    Ok(())
}

/// Includes metadata, links and empty directories for optimistic write checks.
pub fn stamp(path: &Path) -> Disk<Option<String>> {
    if let Err(e) = path.symlink_metadata() {
        if e.kind() == io::ErrorKind::NotFound {
            return Ok(None);
        }
        return Err(e.into());
    }
    fn visit(hash: &mut Sha256, path: &Path, relative: &Path) -> Disk<()> {
        let meta = path.symlink_metadata()?;
        let kind = meta.file_type();
        hash.update(relative.as_os_str().as_encoded_bytes());
        hash.update([0]);
        if kind.is_symlink() {
            hash.update(b"L");
            hash.update(fs::read_link(path)?.as_os_str().as_encoded_bytes());
        } else if kind.is_file() {
            hash.update(b"F");
            hash.update(meta.len().to_le_bytes());
            io::copy(&mut fs::File::open(path)?, hash)?;
        } else if kind.is_dir() {
            hash.update(b"D");
            for e in children(path)? {
                visit(hash, &e.path(), &relative.join(e.file_name()))?;
            }
        } else {
            return Err(Message::new("skill_error.unsupported_file")
                .with("path", path.display().to_string())
                .into());
        }
        hash.update([0]);
        Ok(())
    }
    let mut hash = Sha256::new();
    visit(&mut hash, path, Path::new(""))?;
    Ok(Some(format!("{:x}", hash.finalize())))
}

pub fn copy_tree(source: &Path, destination: &Path) -> Disk<()> {
    fn copy(root: &Path, src: &Path, dst: &Path) -> Disk<()> {
        let kind = src.symlink_metadata()?.file_type();
        if kind.is_dir() {
            fs::create_dir(dst)?;
            for e in children(src)? {
                copy(root, &e.path(), &dst.join(e.file_name()))?;
            }
        } else if kind.is_file() {
            fs::copy(src, dst)?;
        } else if kind.is_symlink() {
            let target = fs::read_link(src)?;
            if target.is_absolute() || !src.canonicalize()?.starts_with(root) {
                return Err(Message::new("skill_error.link_outside")
                    .with("path", src.display().to_string())
                    .into());
            }
            std::os::unix::fs::symlink(target, dst)?;
        } else {
            return Err(Message::new("skill_error.unsupported_file")
                .with("path", src.display().to_string())
                .into());
        }
        Ok(())
    }
    let root = source.canonicalize()?;
    copy(&root, &root, destination)
}

/// Stage each replacement on the destination volume. Keep the displaced entries
/// until every write succeeds so a later metadata error can restore earlier paths.
pub struct Change {
    dest: PathBuf,
    before: Option<String>,
    work: TempDir,
    install: bool,
    parent: PathBuf,
}

impl Change {
    pub fn new(dest: &Path, before: Option<String>) -> Disk<Self> {
        let parent = dest
            .parent()
            .ok_or(Message::new("skill_error.destination_no_parent"))?;
        fs::create_dir_all(parent)?;
        let work = tempfile::Builder::new()
            .prefix(".burim-stage-")
            .tempdir_in(parent)
            .map_err(|e| {
                Message::new("skill_error.stage_file")
                    .with("path", dest.display().to_string())
                    .with("detail", e.to_string())
            })?;
        Ok(Self {
            dest: dest.into(),
            before,
            work,
            install: false,
            parent: parent.canonicalize()?,
        })
    }
    pub fn staged(&mut self) -> PathBuf {
        self.install = true;
        self.work.path().join("next")
    }
    fn check(&self) -> Disk<()> {
        if self
            .dest
            .parent()
            .ok_or(Message::new("skill_error.parent_missing"))?
            .canonicalize()?
            != self.parent
            || stamp(&self.dest)? != self.before
        {
            return Err(Message::new("skill_error.selection_path_changed")
                .with("path", self.dest.display().to_string())
                .into());
        }
        Ok(())
    }
    fn apply(&self) -> Disk<()> {
        self.check()?;
        let prior = self.work.path().join("prior");
        if self.before.is_some() {
            fs::rename(&self.dest, &prior)?;
            if stamp(&prior)? != self.before {
                return Err(Message::new("skill_error.changed_before_replace")
                    .with("path", self.dest.display().to_string())
                    .into());
            }
        }
        if self.install {
            rename_new(&self.work.path().join("next"), &self.dest)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(from.as_os_str().as_bytes())?;
    let b = CString::new(to.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination appeared",
        ));
    }
    fs::rename(from, to)
}
pub fn commit(changes: Vec<Change>) -> Disk<()> {
    commit_checked(changes, || Ok(()))
}

#[cfg(test)]
type CommitCheckpoint = Box<dyn FnMut(&Path) -> Disk<()>>;

#[cfg(test)]
thread_local! {
    pub(crate) static AFTER_APPLY: std::cell::RefCell<Option<CommitCheckpoint>> = const {
        std::cell::RefCell::new(None)
    };
}

pub fn commit_checked(mut changes: Vec<Change>, validate: impl FnOnce() -> Disk<()>) -> Disk<()> {
    // Serialize Burim commits in canonical parent order across processes.
    #[cfg(target_os = "macos")]
    let _locks = {
        use std::os::fd::AsRawFd;
        let mut locks = vec![];
        for parent in changes
            .iter()
            .map(|c| &c.parent)
            .collect::<std::collections::BTreeSet<_>>()
        {
            let file = fs::File::open(parent)?;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
                return Err(io::Error::last_os_error().into());
            }
            locks.push(file)
        }
        locks
    };
    let expected = changes
        .iter()
        .map(|c| {
            if c.install {
                let staged = stamp(&c.work.path().join("next"))?;
                if staged.is_none() {
                    return Err(Message::new("skill_error.missing_staged_file")
                        .with("path", c.dest.display().to_string())
                        .into());
                }
                Ok(staged)
            } else {
                Ok(None)
            }
        })
        .collect::<Disk<Vec<_>>>()?;

    for c in &changes {
        c.check()?;
    }
    validate()?;
    #[cfg(test)]
    let mut after_apply = AFTER_APPLY.with(|hook| hook.take());
    for index in 0..changes.len() {
        let result = changes[index].apply().and_then(|_| {
            if stamp(&changes[index].dest)? == expected[index] {
                #[cfg(test)]
                if let Some(checkpoint) = &mut after_apply {
                    checkpoint(&changes[index].dest)?;
                }
                Ok(())
            } else {
                Err(Message::new("skill_error.verification_failed").into())
            }
        });
        if let Err(e) = result {
            let mut recover = Vec::new();
            for (i, c) in changes.drain(..=index).enumerate().rev() {
                let prior = c.work.path().join("prior");
                let restore = (|| -> io::Result<()> {
                    if c.install
                        && (i < index || c.work.path().join("next").symlink_metadata().is_err())
                    {
                        if stamp(&c.dest).map_err(io::Error::other)? != expected[i] {
                            return Err(io::Error::other("Installation changed while recovering"));
                        }
                        fs::rename(&c.dest, c.work.path().join("next"))?;
                    }
                    if prior.symlink_metadata().is_ok() {
                        rename_new(&prior, &c.dest)?;
                    }
                    Ok(())
                })();
                if restore.is_err() {
                    recover.push(c.work.keep());
                }
            }
            if !recover.is_empty() {
                return Err(Message::new("skill_error.recover_displaced")
                    .with_text("detail", Text::from(e))
                    .with("paths", format!("{recover:?}"))
                    .into());
            }
            return Err(e);
        }
    }
    Ok(())
}
