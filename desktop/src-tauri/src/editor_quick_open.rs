use crate::{Desktop, editor::document, i18n::Text, message, terminal_file, tree::Target};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tauri::State;

pub(super) const MENU_ID: &str = "quick-open-file";

#[derive(Default, Serialize)]
pub(super) struct FilePaths {
    paths: Vec<String>,
    skipped: usize,
}

fn collect_paths(root: &Path) -> io::Result<FilePaths> {
    let mut result = FilePaths::default();
    let mut entries = document::files(root, Path::new(""))?;
    while let Some(path) = entries.pop() {
        let Some(label) = path.to_str() else {
            result.skipped += 1;
            continue;
        };
        let full_path = root.join(&path);
        match fs::symlink_metadata(&full_path) {
            Ok(metadata) if metadata.is_file() => result.paths.push(label.to_owned()),
            Ok(metadata) if metadata.is_dir() => match document::resolve(root, &path) {
                Ok(resolved) if resolved == full_path => match document::files(root, &path) {
                    Ok(children) => entries.extend(children),
                    Err(_) => result.skipped += 1,
                },
                _ => result.skipped += 1,
            },
            Ok(_) => {}
            Err(_) => result.skipped += 1,
        }
    }
    Ok(result)
}

#[tauri::command]
pub(super) async fn editor_quick_open_paths(
    state: State<'_, Desktop>,
    id: u32,
) -> Result<FilePaths, Text> {
    let root = state
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || collect_paths(&root).map_err(message))
        .await
        .map_err(message)?
}

#[tauri::command]
pub(super) async fn inspect_workspace_file(
    window: tauri::Window,
    state: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
) -> Result<(Target, terminal_file::Destination), Text> {
    if window.label() != "main" {
        return Err(crate::i18n::Message::new("tree.changed").into());
    }
    let root = state
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || terminal_file::inspect_file(&root, id, path))
        .await
        .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn lists_only_regular_project_paths_and_rechecks_removed_results() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let a = base.join("first/api");
        let b = base.join("second/api");
        fs::create_dir_all(a.join("src/nested")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("src/config.ts"), [0, 0xff]).unwrap();
        fs::write(a.join("src/nested/한글.md"), "text").unwrap();
        fs::write(b.join("private.txt"), "text").unwrap();
        symlink(&b, a.join("outside")).unwrap();
        symlink(b.join("private.txt"), a.join("outside.txt")).unwrap();

        let candidate_exists =
            |root: &Path, path: &Path| terminal_file::inspect_file(root, 1, path.into()).is_ok();
        assert!(!candidate_exists(&a, Path::new("src")));
        let korean_path = document::files(&a, Path::new("src/nested")).unwrap();
        let mut files = collect_paths(&a).unwrap().paths;
        files.sort();
        assert_eq!(files, ["src/config.ts", korean_path[0].to_str().unwrap()]);
        assert!(candidate_exists(&a, Path::new("src/config.ts")));
        assert!(!candidate_exists(&a, Path::new("outside/private.txt")));
        assert!(!candidate_exists(&a, Path::new("outside.txt")));
        fs::rename(a.join("src/config.ts"), a.join("src/other.ts")).unwrap();
        assert!(!candidate_exists(&a, Path::new("src/config.ts")));
        assert!(candidate_exists(&a, Path::new("src/other.ts")));
    }
}
