use crate::{
    Desktop,
    i18n::{Message, Text},
    message,
    skills::Repository,
    workspace_session::Draft,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tauri::State;

#[derive(Serialize, Deserialize)]
struct Record {
    root: PathBuf,
    path: PathBuf,
    draft: Draft,
}

// Keep the file locked from before publication until removal or process exit.
// Each open editor owns a different slot, even across instances of Burim.
struct Slot {
    path: PathBuf,
    file: File,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Closing alone can leave the lock held by an inherited descriptor.
        let _ = self.file.unlock();
    }
}

#[derive(Default)]
pub(super) struct Store {
    live: BTreeMap<u32, Slot>,
    pending: BTreeMap<String, Slot>,
}

fn directory() -> Result<PathBuf, Text> {
    Ok(Repository::skills_home()?.join("Library/Application Support/Burim/recovery"))
}

fn private(meta: &fs::Metadata) -> bool {
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
}

fn check_directory(dir: &Path) -> io::Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || !private(&meta) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

impl Store {
    pub(super) fn finish(&mut self, ids: impl IntoIterator<Item = u32>) -> Result<(), Text> {
        for id in ids {
            self.clear(id).map_err(message)?;
        }
        Ok(())
    }

    fn write(&mut self, dir: &Path, id: u32, record: &Record) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        check_directory(dir)?;
        let mut next = tempfile::Builder::new()
            .prefix("writing-")
            .tempfile_in(dir)?;
        next.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        next.as_file().try_lock().map_err(io::Error::from)?;
        serde_json::to_writer(&mut next, record)?;
        next.flush()?;
        next.as_file().sync_all()?;
        let (path, file) = if let Some(slot) = self.live.get(&id) {
            let path = slot.path.clone();
            let file = next.persist(&path)?;
            (path, file)
        } else {
            let path = next.path().with_extension("draft");
            let file = next.persist_noclobber(&path)?;
            (path, file)
        };
        self.live.insert(id, Slot { path, file });
        Ok(())
    }

    fn clear(&mut self, id: u32) -> io::Result<()> {
        if let Some(slot) = self.live.get(&id) {
            slot.remove()?;
            self.live.remove(&id);
        }
        Ok(())
    }
}

impl Slot {
    fn remove(&self) -> io::Result<()> {
        // An interrupted unlink must not leave a recoverable discarded body.
        self.file.set_len(0)?;
        self.file.sync_all()?;
        fs::remove_file(&self.path)
    }
}

#[tauri::command]
pub(super) async fn checkpoint_editor(
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
    draft: Option<Draft>,
) -> Result<(), Text> {
    let record = {
        let mut spaces = desktop.workspaces.lock().map_err(message)?;
        let workspace = spaces.folder_mut(id)?;
        let (path, target) = workspace
            .editor
            .get(&document_id)
            .and_then(|e| e.paths())
            .ok_or(Message::new("error.file_closed"))?;
        if draft.as_ref().is_some_and(|d| d.target != target) {
            return Err(Message::new("workspace_restore.path_changed").into());
        }
        draft.map(|draft| Record {
            root: workspace.path.clone(),
            path: path.to_owned(),
            draft,
        })
    };
    let dir = directory()?;
    let recovery = desktop.recovery.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = recovery.lock().map_err(message)?;
        match record {
            Some(record) => store.write(&dir, document_id, &record),
            None => store.clear(document_id),
        }
        .map_err(message)
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_one_project_or_quitting_retires_only_its_active_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private");
        let mut store = Store::default();
        let record: Record = serde_json::from_value(serde_json::json!({
            "root":tmp.path(),"path":"x","draft":{"target":tmp.path().join("x"),
            "base":"old","text":"temp","selectionStart":1,"selectionEnd":1}
        }))
        .unwrap();
        store.write(&dir, 3, &record).unwrap();
        drop(store);
        let mut store = Store::default();
        assert_eq!(store.scan(&dir).unwrap().entries.len(), 1);
        store.write(&dir, 4, &record).unwrap();
        store.write(&dir, 5, &record).unwrap();
        store.finish([4]).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(store.live.contains_key(&5));
        store.finish([5]).unwrap();
        drop(store);
        assert_eq!(Store::default().scan(&dir).unwrap().entries.len(), 1);
    }

    #[test]
    fn only_abandoned_records_can_be_claimed() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let dir = home.path().join("records");
        let mut writer = Store::default();
        let mut reader = Store::default();
        let record: Record = serde_json::from_value(serde_json::json!({
            "root":root,"path":"config.ts",
            "draft":{"base":"old","target":root.join("config.ts"),"text":"draft",
                     "selectionStart":2,"selectionEnd":4}
        }))
        .unwrap();
        writer.write(&dir, 1, &record).unwrap();
        assert!(reader.scan(&dir).unwrap().entries.is_empty());
        drop(writer);
        let broken = dir.join("broken.draft");
        fs::write(&broken, b"{").unwrap();
        fs::set_permissions(&broken, fs::Permissions::from_mode(0o600)).unwrap();
        let found = reader.scan(&dir).unwrap();
        assert!(found.unreadable);
        assert_eq!(found.entries.len(), 1);
        let token = &found.entries[0].token;
        assert!(Store::default().scan(&dir).unwrap().entries.is_empty());
        assert!(
            reader
                .attach(
                    token,
                    8,
                    Path::new("/other"),
                    &record.path,
                    &record.draft.target
                )
                .is_err()
        );
        assert!(
            reader
                .attach(token, 8, &record.root, &record.path, &record.draft.target)
                .is_err()
        );
        fs::write(&record.draft.target, "external").unwrap();
        reader
            .attach(token, 8, &record.root, &record.path, &record.draft.target)
            .unwrap();
        // A concurrent PTY child can still have the descriptor between fork and exec.
        let inherited = reader.live[&8].file.try_clone().unwrap();
        assert!(Store::default().scan(&dir).unwrap().entries.is_empty());
        drop(reader);
        let mut next = Store::default();
        assert_eq!(next.scan(&dir).unwrap().entries.len(), 1);
        drop(inherited);
        next.discard(token).unwrap();
        assert!(Store::default().scan(&dir).unwrap().entries.is_empty());
        assert_eq!(fs::read(&record.draft.target).unwrap(), b"external");
    }

    #[test]
    fn last_successful_checkpoint_survives_without_normal_quit() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let folder = home.join("a/api");
        fs::create_dir_all(&folder).unwrap();
        let target = folder.join("file.txt");
        let session = home.join("workspace-session.json");
        fs::write(&session, "previous").unwrap();
        fs::write(&target, "original").unwrap();
        let dir = home.join("recovery");
        let mut store = Store::default();
        let mut entry = Record {
            root: folder,
            path: "file.txt".into(),
            draft: serde_json::from_value(serde_json::json!({
                "target":target,"base":"digest","text":"one","selectionStart":2,"selectionEnd":3
            }))
            .unwrap(),
        };
        store.write(&dir, 1, &entry).unwrap();
        let file = store.live[&1].path.clone();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let first = fs::read(&file).unwrap();
        entry.draft.text = "two".into();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        assert!(store.write(&dir, 1, &entry).is_err());
        assert_eq!(fs::read(&file).unwrap(), first);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        store.write(&dir, 1, &entry).unwrap();
        drop(store);
        let stored: Record = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!(stored.draft.text, "two");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        assert_eq!(fs::read(target).unwrap(), b"original");
        assert_eq!(fs::read(session).unwrap(), b"previous");
    }
}

#[derive(Default, Serialize)]
pub(super) struct Inventory {
    entries: Vec<Entry>,
    unreadable: bool,
}

#[derive(Serialize)]
struct Entry {
    token: String,
    #[serde(flatten)]
    record: Record,
}

impl Slot {
    fn abandoned(path: PathBuf) -> io::Result<Option<Self>> {
        let file = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || !private(&meta) || meta.nlink() != 1 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        match file.try_lock() {
            Ok(()) => (),
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
        // A writer may have replaced the pathname between open and lock.
        let now = path.symlink_metadata()?;
        if (now.dev(), now.ino()) != (meta.dev(), meta.ino()) {
            return Ok(None);
        }
        if meta.len() == 0 || path.extension().is_none() {
            fs::remove_file(path)?;
            return Ok(None);
        }
        Ok(Some(Self { path, file }))
    }

    fn read(&mut self) -> io::Result<Record> {
        use std::io::Seek;
        self.file.rewind()?;
        let record: Record = serde_json::from_reader(io::BufReader::new(&self.file))?;
        if !record.root.is_absolute()
            || record.path.as_os_str().is_empty()
            || !record
                .path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            || !record.draft.target.starts_with(&record.root)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(record)
    }
}

impl Store {
    fn scan(&mut self, dir: &Path) -> io::Result<Inventory> {
        let mut found = Inventory::default();
        match check_directory(dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
            other => other?,
        }
        for item in fs::read_dir(dir)? {
            let result = (|| -> io::Result<()> {
                let path = item?.path();
                let token = path.file_name().unwrap().to_string_lossy().into_owned();
                if !token.ends_with(".draft")
                    && !(token.starts_with("writing-") && path.extension().is_none())
                {
                    return Ok(());
                }
                if let Some(mut slot) = Slot::abandoned(path)? {
                    let record = slot.read()?;
                    self.pending.insert(token.clone(), slot);
                    found.entries.push(Entry { token, record });
                }
                Ok(())
            })();
            if let Err(error) = result {
                found.unreadable |= error.kind() != io::ErrorKind::NotFound;
            }
        }
        Ok(found)
    }

    fn discard(&mut self, token: &str) -> io::Result<()> {
        self.pending
            .get(token)
            .ok_or(io::ErrorKind::NotFound)?
            .remove()?;
        self.pending.remove(token);
        Ok(())
    }

    fn attach(
        &mut self,
        token: &str,
        id: u32,
        root: &Path,
        path: &Path,
        target: &Path,
    ) -> io::Result<()> {
        let record = self
            .pending
            .get_mut(token)
            .ok_or(io::ErrorKind::NotFound)?
            .read()?;
        if self.live.contains_key(&id)
            || record.root != root
            || record.path != path
            || record.draft.target != target
            || root.join(path).canonicalize()? != target
            || !target.is_file()
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.live.insert(id, self.pending.remove(token).unwrap());
        Ok(())
    }
}

#[tauri::command]
pub(super) async fn load_recovery(desktop: State<'_, Desktop>) -> Result<Inventory, Text> {
    let store = desktop.recovery.clone();
    let dir = directory()?;
    tauri::async_runtime::spawn_blocking(move || {
        store.lock().map_err(message)?.scan(&dir).map_err(message)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub(super) fn discard_recovery(desktop: State<'_, Desktop>, token: String) -> Result<(), Text> {
    desktop
        .recovery
        .lock()
        .map_err(message)?
        .discard(&token)
        .map_err(message)
}

#[tauri::command]
pub(super) fn attach_recovery(
    desktop: State<'_, Desktop>,
    token: String,
    id: u32,
    document_id: u32,
) -> Result<(), Text> {
    let mut spaces = desktop.workspaces.lock().map_err(message)?;
    let workspace = spaces.folder_mut(id)?;
    let (path, target) = workspace
        .editor
        .get(&document_id)
        .and_then(|e| e.paths())
        .ok_or(Message::new("error.file_closed"))?;
    desktop
        .recovery
        .lock()
        .map_err(message)?
        .attach(&token, document_id, &workspace.path, path, target)
        .map_err(|_| Message::new("workspace_restore.path_changed").into())
}
