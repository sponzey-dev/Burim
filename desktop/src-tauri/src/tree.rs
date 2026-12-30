use crate::{
    Desktop,
    i18n::{Message, Text},
    message,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
use tauri::State;

fn changed() -> Text {
    Message::new("tree.changed").into()
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub(crate) struct Target {
    id: u32,
    path: PathBuf,
    directory: bool,
    identity: String,
    parent: String,
    modified: Option<String>,
}

fn identity(meta: &fs::Metadata) -> String {
    format!("{}:{}:{:?}", meta.dev(), meta.ino(), meta.created().ok())
}

impl Target {
    pub(crate) fn read(root: &Path, id: u32, path: PathBuf, directory: bool) -> Result<Self, Text> {
        if !path.components().all(|c| matches!(c, Component::Normal(_)))
            || path.to_str().is_none_or(|s| {
                !s.is_empty() && s.split('/').any(|v| v.is_empty() || v == "." || v == "..")
            })
        {
            return Err(changed());
        }
        let full = root.join(&path);
        if full.canonicalize().map_err(message)? != full {
            return Err(changed());
        }
        let meta = full.symlink_metadata().map_err(message)?;
        if !(if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        }) {
            return Err(changed());
        }
        let parent = if path.as_os_str().is_empty() {
            identity(&meta)
        } else {
            identity(
                &full
                    .parent()
                    .ok_or_else(changed)?
                    .symlink_metadata()
                    .map_err(message)?,
            )
        };
        Ok(Self {
            id,
            path,
            directory,
            identity: identity(&meta),
            modified: if directory {
                None
            } else {
                meta.modified().ok().map(|time| format!("{time:?}"))
            },
            parent,
        })
    }

    pub(crate) fn check(&self, root: &Path, id: u32) -> Result<PathBuf, Text> {
        if self.id != id || *self != Self::read(root, id, self.path.clone(), self.directory)? {
            return Err(changed());
        }
        Ok(root.join(&self.path))
    }

    pub(crate) fn cwd(&self, root: &Path, id: u32) -> Result<PathBuf, Text> {
        let mut full = self.check(root, id)?;
        if !self.directory {
            full.pop();
        }
        Ok(full)
    }
}

// OSC 8 file URLs from local CLIs carry gethostname(), not a DNS lookup.
#[tauri::command]
pub(crate) fn terminal_hostname() -> Option<String> {
    let mut bytes = [0u8; 256];
    // SAFETY: bytes is writable for its full length. Reject a truncated result.
    if unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return None;
    }
    let name = std::ffi::CStr::from_bytes_until_nul(&bytes)
        .ok()?
        .to_str()
        .ok()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[test]
fn terminal_hostname_matches_the_machine_without_network_lookup() {
    let expected = std::process::Command::new("/bin/hostname")
        .output()
        .unwrap();
    assert!(expected.status.success());
    assert_eq!(
        terminal_hostname().as_deref(),
        Some(std::str::from_utf8(&expected.stdout).unwrap().trim())
    );
}

// A terminal may print arbitrary paths. Do not even probe external files on hover.
fn confirmed_external_file(
    root: &Path,
    path: &Path,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<Option<PathBuf>, Text> {
    let invalid = || Message::new("editor.preview_web_blocked");
    let shown = path.to_str().ok_or_else(invalid)?;
    if !path.is_absolute()
        || path.starts_with(root)
        || shown.starts_with("//")
        || shown.split('/').any(|part| matches!(part, "." | ".."))
        || shown.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(invalid().into());
    }
    if !confirm(shown) {
        return Ok(None);
    }
    if !path.symlink_metadata().map_err(message)?.is_file() {
        return Err(invalid().into());
    }
    Ok(Some(path.to_owned()))
}

pub(crate) fn reveal_file(file: &Path) -> Result<(), Text> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(file)
        .status()
        .map_err(message)?;
    if !status.success() {
        return Err(Message::new("editor.reveal_failed").into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn reveal_terminal_file(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    language: State<'_, crate::language::Language>,
    id: u32,
    path: PathBuf,
) -> Result<(), Text> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

    if window.label() != "main" {
        return Err(changed());
    }
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    let locale = language.locale();
    tauri::async_runtime::spawn_blocking(move || {
        let selected = confirmed_external_file(&root, &path, |shown| {
            let question = locale.format("terminal.external_confirm", &[("path", shown)]);
            window
                .dialog()
                .message(question)
                .parent(&window)
                .buttons(MessageDialogButtons::OkCancelCustom(
                    locale.text("editor.reveal_file").into(),
                    locale.text("ui.cancel").into(),
                ))
                .blocking_show()
        })?;
        if let Some(file) = selected {
            reveal_file(&file)?;
        }
        Ok(())
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
#[test]
fn external_link_requires_confirmation_before_finder_selection() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("api");
    fs::create_dir(&root).unwrap();
    let path = base.join("자료 한글.png");
    fs::write(&path, b"fixture").unwrap();
    assert_eq!(
        confirmed_external_file(&root, &path, |_| false).unwrap(),
        None
    );
    let selected = confirmed_external_file(&root, &path, |shown| {
        assert_eq!(shown, path.to_str().unwrap());
        true
    })
    .unwrap();
    assert_eq!(selected.as_deref(), Some(path.as_path()));
    symlink(&path, base.join("link")).unwrap();
    for invalid in [base.clone(), base.join("link"), base.join("missing")] {
        assert!(confirmed_external_file(&root, &invalid, |_| true).is_err());
    }
    for blocked in [
        root.join("file"),
        "foo".into(),
        "/tmp/../file".into(),
        "/tmp/a\nb".into(),
    ] {
        assert!(confirmed_external_file(&root, &blocked, |_| panic!("invalid path")).is_err());
    }
}

#[tauri::command]
pub(crate) fn tree_target(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
    directory: bool,
) -> Result<Target, Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let mut spaces = desktop.workspaces.lock().map_err(message)?;
    Target::read(&spaces.folder_mut(id)?.path, id, path, directory)
}

#[tauri::command]
pub(crate) async fn tree_location(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    target: Target,
    action: String,
) -> Result<(), Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(target.id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let full = target.check(&root, target.id)?;
        let is_root = target.path.as_os_str().is_empty();
        match action.as_str() {
            "absolute" | "relative" => {
                let path = if action == "absolute" {
                    full.as_path()
                } else if is_root {
                    Path::new(".")
                } else {
                    &target.path
                };
                crate::skills::clipboard::copy_text(path.to_str().ok_or_else(changed)?)
                    .map_err(message)
            }
            "reveal" => {
                let mut cmd = std::process::Command::new("/usr/bin/open");
                if !is_root {
                    cmd.arg("-R");
                }
                if !cmd.arg(full).status().map_err(message)?.success() {
                    return Err(Message::new("editor.reveal_failed").into());
                }
                Ok(())
            }
            _ => Err(changed()),
        }
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_validates_project_identity_parent_and_cwd() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let dir = root.join("한글 ' 폴더");
        fs::create_dir(&dir).unwrap();
        let f = dir.join("a");
        fs::write(&f, "a").unwrap();
        let target = Target::read(&root, 1, "한글 ' 폴더/a".into(), false).unwrap();
        assert_eq!(target.cwd(&root, 1).unwrap(), dir);
        assert!(target.cwd(&root, 2).is_err());
        assert_eq!(
            Target::read(&root, 1, "".into(), true)
                .unwrap()
                .cwd(&root, 1)
                .unwrap(),
            root
        );
        fs::rename(&dir, root.join("old")).unwrap();
        fs::create_dir(&dir).unwrap();
        fs::rename(root.join("old/a"), &f).unwrap();
        assert!(target.check(&root, 1).is_err());
        std::os::unix::fs::symlink(&dir, root.join("link")).unwrap();
        assert!(Target::read(&root, 1, "link/a".into(), false).is_err());
        assert!(Target::read(&root, 1, "../".into(), true).is_err());
    }

    #[test]
    fn create_items_only_in_validated_parent() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let target = Target::read(&root, 1, "".into(), true).unwrap();
        for bad in [".", "..", "", "a/b", "/b", "b\0"] {
            assert!(create(&root, &target, bad, false).is_err());
        }
        create(&root, &target, "한글 폴더", true).unwrap();
        let folder = Target::read(&root, 1, "한글 폴더".into(), true).unwrap();
        create(&root, &folder, ".env", false).unwrap();
        let path = root.join("한글 폴더/.env");
        fs::write(&path, "keep").unwrap();
        assert!(create(&root, &folder, ".env", false).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "keep");
        fs::rename(root.join("한글 폴더"), root.join("old")).unwrap();
        fs::create_dir(root.join("한글 폴더")).unwrap();
        assert!(create(&root, &folder, "child", false).is_err());
    }

    #[test]
    fn rename_preserves_open_baselines_and_other_prefixes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut spaces = crate::Workspaces::default();
        let id = spaces.register_path(root.clone()).unwrap().id;
        for (index, name) in [(1, "src"), (2, "src-old")] {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("a"), "original").unwrap();
            let mut e = crate::editor::Editor::default();
            e.open(&root, &Path::new(name).join("a")).unwrap();
            spaces.folder_mut(id).unwrap().editor.insert(index, e);
        }
        let src = Target::read(&root, id, "src".into(), true).unwrap();
        let folder = Target::read(&root, id, "".into(), true).unwrap();
        assert!(relocate(&mut spaces, &src, &folder, "src-old").is_err());
        assert!(relocate(&mut spaces, &folder, &folder, "no").is_err());
        let moved = relocate(&mut spaces, &src, &folder, "한글").unwrap();
        assert_eq!(moved, Path::new("한글"));
        let e = spaces.folder_mut(id).unwrap().editor.get_mut(&1).unwrap();
        e.save(1, "draft", None, false).unwrap();
        let new = root.join("한글/a");
        assert_eq!(fs::read_to_string(&new).unwrap(), "draft");
        assert_eq!(
            fs::read_to_string(root.join("src-old/a")).unwrap(),
            "original"
        );
        fs::write(&new, "external").unwrap();
        assert!(matches!(
            e.save(1, "next", None, false).unwrap(),
            crate::editor::Change::Conflict { .. }
        ));
        assert!(!root.join("src").exists());
    }

    #[test]
    fn copy_is_exclusive_staged_and_confined() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("a/empty")).unwrap();
        fs::write(root.join("a/bin"), [0, 255]).unwrap();
        let folder = Target::read(&root, 1, "".into(), true).unwrap();
        let src = Target::read(&root, 1, "a".into(), true).unwrap();
        let copy = |dest: &Target, name: &str| copy_entry(&root, &src, dest, name);
        assert!(copy(&src, "b").is_err());
        assert!(copy(&folder, "a").is_err());
        assert_eq!(copy(&folder, "b").unwrap(), Path::new("b"));
        assert!(root.join("b/empty").is_dir());
        assert_eq!(fs::read(root.join("b/bin")).unwrap(), [0, 255]);
        assert!(copy(&folder, "b").is_err());
        let other = Target::read(&root, 2, "".into(), true).unwrap();
        assert!(copy(&other, "c").is_err());
        std::os::unix::fs::symlink(&root, root.join("a/cycle")).unwrap();
        let src = Target::read(&root, 1, "a".into(), true).unwrap();
        assert!(copy_entry(&root, &src, &folder, "c").is_err());
        assert_eq!(root.read_dir().unwrap().count(), 2);
    }

    #[test]
    fn trash_checks_target_again_and_never_falls_back_to_unlink() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut spaces = crate::Workspaces::default();
        let id = spaces.register_path(root.clone()).unwrap().id;
        let f = root.join("file");
        fs::write(&f, "original").unwrap();
        let selected = Target::read(&root, id, "file".into(), false).unwrap();
        assert!(trash_with(&mut spaces, &selected, |_| false).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "original");
        fs::rename(&f, root.join("old")).unwrap();
        fs::write(&f, "new").unwrap();
        assert!(trash_with(&mut spaces, &selected, |_| panic!()).is_err());
        let top = Target::read(&root, id, "".into(), true).unwrap();
        assert!(trash_with(&mut spaces, &top, |_| panic!()).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "new");
    }

    #[test]
    fn refuses_move_into_another_open_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("nested")).unwrap();
        fs::write(root.join("file"), "keep").unwrap();
        let mut spaces = crate::Workspaces::default();
        let id = spaces.register_path(root.clone()).unwrap().id;
        spaces.register_path(root.join("nested")).unwrap();
        let src = Target::read(&root, id, "file".into(), false).unwrap();
        let dest = Target::read(&root, id, "nested".into(), true).unwrap();
        assert!(relocate(&mut spaces, &src, &dest, "moved").is_err());
        assert!(trash_with(&mut spaces, &dest, |_| panic!()).is_err());
        assert!(root.join("file").is_file());
    }
}

fn name_part(name: &str) -> Result<&str, Text> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\0']) {
        return Err(Message::new("tree.invalid").into());
    }
    Ok(name)
}

fn failure(error: std::io::Error) -> Text {
    if error.kind() == std::io::ErrorKind::AlreadyExists {
        Message::new("tree.exists").into()
    } else {
        Message::new("tree.failed")
            .with("detail", error.to_string())
            .into()
    }
}

fn create(root: &Path, target: &Target, name: &str, directory: bool) -> Result<PathBuf, Text> {
    let path = target.cwd(root, target.id)?.join(name_part(name)?);
    if directory {
        fs::create_dir(&path).map_err(failure)?;
    } else {
        fs::File::create_new(&path).map_err(failure)?;
    }
    Ok(path.strip_prefix(root).map_err(message)?.to_owned())
}

#[tauri::command]
pub(crate) fn tree_create(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    target: Target,
    name: String,
    directory: bool,
) -> Result<PathBuf, Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let mut spaces = desktop.workspaces.lock().map_err(message)?;
    let root = spaces.folder_mut(target.id)?.path.clone();
    let dest = target.cwd(&root, target.id)?.join(name_part(&name)?);
    protect_destination(&spaces, &root, &dest)?;
    create(&root, &target, &name, directory)
}

fn in_use() -> Text {
    Message::new("tree.in_use").into()
}

// Parent and nested projects can both be registered. Only the innermost
// workspace owning a destination may write to it.
fn protect_destination(spaces: &crate::Workspaces, root: &Path, dest: &Path) -> Result<(), Text> {
    for space in spaces.folders.values() {
        if space.path != root && space.path.starts_with(root) && dest.starts_with(&space.path) {
            return Err(in_use());
        }
        for (rel, full) in space.editor.values().filter_map(|entry| entry.paths()) {
            if full.starts_with(dest) || space.path.join(rel).starts_with(dest) {
                return Err(in_use());
            }
        }
    }
    Ok(())
}

fn protect(
    spaces: &crate::Workspaces,
    target: &Target,
    from: &Path,
    to: Option<&Path>,
) -> Result<(), Text> {
    if target.path.as_os_str().is_empty() {
        return Err(changed());
    }
    if let Some(dest) = to {
        protect_destination(spaces, &spaces.folders[&target.id].path, dest)?;
    }
    for (&id, space) in &spaces.folders {
        if space.path.starts_with(from)
            || (id != target.id
                && from.starts_with(&space.path)
                && !spaces.folders[&target.id].path.starts_with(&space.path))
        {
            return Err(in_use());
        }
        if target.directory
            && space.shells.values().any(|shell| {
                shell
                    .child
                    .process_id()
                    .and_then(|pid| crate::watch::working_directory(pid as i32))
                    .is_some_and(|cwd| cwd.starts_with(from))
            })
        {
            return Err(in_use());
        }
        for (rel, full) in space.editor.values().filter_map(|e| e.paths()) {
            if full.starts_with(from) || space.path.join(rel).starts_with(from) {
                if id != target.id || full != space.path.join(rel) || !rel.starts_with(&target.path)
                {
                    return Err(in_use());
                }
            }
        }
    }
    Ok(())
}

fn publish(from: &Path, to: &Path) -> Result<(), Text> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(from.as_os_str().as_bytes()).map_err(message)?;
    let b = CString::new(to.as_os_str().as_bytes()).map_err(message)?;
    // Both strings remain live for the call. Never replace a concurrent destination.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(failure(std::io::Error::last_os_error()));
    }
    Ok(())
}

fn relocate(
    spaces: &mut crate::Workspaces,
    src: &Target,
    dest: &Target,
    name: &str,
) -> Result<PathBuf, Text> {
    let root = spaces.folder_mut(src.id)?.path.clone();
    let from = src.check(&root, src.id)?;
    let to = dest.cwd(&root, src.id)?.join(name_part(name)?);
    if to.starts_with(&from) {
        return Err(changed());
    }
    let result = to.strip_prefix(&root).map_err(message)?.to_path_buf();
    protect(spaces, src, &from, Some(&to))?;
    src.check(&root, src.id)?;
    dest.check(&root, src.id)?;
    publish(&from, &to)?;
    for entry in spaces.folder_mut(src.id)?.editor.values_mut() {
        entry.moved(&src.path, &result);
    }
    Ok(result)
}

#[tauri::command]
pub(crate) fn tree_move(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    target: Target,
    destination: Option<Target>,
    name: String,
) -> Result<PathBuf, Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let mut spaces = desktop.workspaces.lock().map_err(message)?;
    let dest = match destination {
        Some(dest) => dest,
        None => Target::read(
            &spaces.folder_mut(target.id)?.path,
            target.id,
            target.path.parent().ok_or_else(changed)?.into(),
            true,
        )?,
    };
    relocate(&mut spaces, &target, &dest, &name)
}

fn copy_contents(src: &Path, dst: &Path) -> Result<(), Text> {
    let before = src.symlink_metadata().map_err(failure)?;
    if before.is_dir() {
        fs::create_dir(dst).map_err(failure)?;
        for child in src.read_dir().map_err(failure)? {
            let child = child.map_err(failure)?;
            copy_contents(&child.path(), &dst.join(child.file_name()))?;
        }
    } else if before.is_file() {
        let mut input = crate::editor::open_project_file(src).map_err(failure)?;
        let mut output = fs::File::create_new(dst).map_err(failure)?;
        let count = std::io::copy(&mut input, &mut output).map_err(failure)?;
        if count != before.len() {
            return Err(changed());
        }
        output
            .set_permissions(before.permissions())
            .map_err(failure)?;
    } else {
        return Err(Message::new("tree.unsupported").into());
    }
    let after = src.symlink_metadata().map_err(failure)?;
    if identity(&before) != identity(&after) || before.modified().ok() != after.modified().ok() {
        return Err(changed());
    }
    Ok(())
}

fn copy_entry(root: &Path, src: &Target, dest: &Target, name: &str) -> Result<PathBuf, Text> {
    let from = src.check(root, dest.id)?;
    let dir = dest.cwd(root, src.id)?;
    let to = dir.join(name_part(name)?);
    if dir.starts_with(&from) || src.path.as_os_str().is_empty() {
        return Err(changed());
    }
    if to.try_exists().map_err(failure)? {
        return Err(Message::new("tree.exists").into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".burim-copy-")
        .tempdir_in(&dir)
        .map_err(failure)?;
    let next = stage.path().join("item");
    copy_contents(&from, &next)?;
    src.check(root, dest.id)?;
    dest.check(root, src.id)?;
    publish(&next, &to)?;
    Ok(to.strip_prefix(root).map_err(message)?.into())
}

#[tauri::command]
pub(crate) async fn tree_copy(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    target: Target,
    destination: Target,
    name: String,
) -> Result<PathBuf, Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let root = {
        let mut spaces = desktop.workspaces.lock().map_err(message)?;
        let root = spaces.folder_mut(target.id)?.path.clone();
        let dest = destination.cwd(&root, target.id)?.join(name_part(&name)?);
        protect_destination(&spaces, &root, &dest)?;
        root
    };
    tauri::async_runtime::spawn_blocking(move || copy_entry(&root, &target, &destination, &name))
        .await
        .map_err(message)?
}

fn trash_with(
    spaces: &mut crate::Workspaces,
    target: &Target,
    send: impl FnOnce(&Path) -> bool,
) -> Result<(), Text> {
    let root = spaces.folder_mut(target.id)?.path.clone();
    let path = target.check(&root, target.id)?;
    protect(spaces, target, &path, None)?;
    target.check(&root, target.id)?;
    if !send(&path) {
        return Err(Message::new("tree.trash_failed").into());
    }
    spaces.folder_mut(target.id)?.editor.retain(|_, e| {
        !e.paths()
            .is_some_and(|(rel, _)| rel.starts_with(&target.path))
    });
    Ok(())
}

#[tauri::command]
pub(crate) fn tree_trash(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    target: Target,
) -> Result<(), Text> {
    if window.label() != "main" {
        return Err(changed());
    }
    let mut spaces = desktop.workspaces.lock().map_err(message)?;
    trash_with(&mut spaces, &target, |path| {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        unsafe extern "C" {
            fn burim_tree_trash(path: *const libc::c_char) -> libc::c_int;
        }
        let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // Foundation consumes the NUL-terminated string synchronously.
        unsafe { burim_tree_trash(name.as_ptr()) != 0 }
    })
}
