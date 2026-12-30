use crate::i18n::{Message, Text};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_target_is_a_current_regular_file_in_the_requested_workspace() {
        use std::{fs, os::unix::fs::symlink};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let mut spaces = crate::Workspaces::default();
        fn reveal_target(
            spaces: &mut crate::Workspaces,
            id: u32,
            path: &Path,
        ) -> Result<PathBuf, Text> {
            let root = &spaces.folder_mut(id)?.path;
            crate::tree::Target::read(root, id, path.into(), false)?.check(root, id)
        }
        let relative = Path::new("자료/한글 샘플 #1.py");
        let mut ids = Vec::new();
        for dir in ["a/api", "b/api"] {
            let project = root.join(dir);
            let target = project.join(relative);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(&target, [0xff]).unwrap();
            let id = spaces.register_path(project).unwrap().id;
            ids.push(id);
            assert_eq!(reveal_target(&mut spaces, id, relative).unwrap(), target);
        }
        let id = ids[0];
        let a = root.join("a/api");
        let b = root.join("b/api");
        symlink(b.join(relative), a.join("outside")).unwrap();
        symlink(a.join(relative), a.join("alias")).unwrap();
        symlink(a.join("자료"), a.join("redirect")).unwrap();
        for path in [
            "",
            "자료",
            "자료/../자료/한글 샘플 #1.py",
            "../../b/api/자료/한글 샘플 #1.py",
            "outside",
            "alias",
            "redirect/한글 샘플 #1.py",
        ] {
            assert!(
                reveal_target(&mut spaces, id, Path::new(path)).is_err(),
                "{path}"
            );
        }
        assert!(reveal_target(&mut spaces, id, &a.join(relative)).is_err());
        fs::remove_file(a.join(relative)).unwrap();
        assert!(reveal_target(&mut spaces, id, relative).is_err());
        spaces.folders.remove(&ids[1]);
        assert!(reveal_target(&mut spaces, ids[1], relative).is_err());
    }

    #[test]
    fn restored_draft_uses_original_disk_baseline_and_rejects_retargeted_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().canonicalize().unwrap();
        let file = Path::new("README.md");
        let target = folder.join(file);
        std::fs::write(&target, "original\r\n").unwrap();
        let first = Editor::default().open(&folder, file).unwrap();
        std::fs::write(&target, "external\r\n").unwrap();
        let mut restored = Editor::default();
        assert!(
            restored
                .open_document(
                    &folder,
                    file,
                    1,
                    Some((&folder.join("elsewhere"), &first.base))
                )
                .is_err()
        );
        let doc = restored
            .open_document(&folder, file, 2, Some((&target, &first.base)))
            .unwrap();
        assert_eq!(serde_json::to_value(&doc).unwrap()["baseMatches"], false);
        assert_eq!(serde_json::to_value(&first).unwrap()["baseMatches"], true);
        assert!(
            matches!(restored.save(doc.id, "draft\n", None, false).unwrap(), Change::Conflict { disk } if disk == "external\r\n")
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "external\r\n");
        assert!(matches!(
            restored
                .save(doc.id, "draft\n", Some("external\r\n"), false)
                .unwrap(),
            Change::Saved { .. }
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "draft\r\n");
    }

    #[test]
    fn closed_document_error_is_localized_at_the_presentation_boundary() {
        let error = match Editor::default().save(1, "draft", None, false) {
            Err(error) => error,
            Ok(_) => panic!("a closed document cannot be saved"),
        };
        assert_eq!(error.render(crate::i18n::Locale::Ko), "파일이 닫혔습니다.");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            serde_json::json!({ "key": "error.file_closed", "args": {} })
        );
    }

    #[test]
    fn opens_and_saves_the_selected_workspace_file() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a/api");
        let b = tmp.path().join("b/api");
        for folder in [&a, &b] {
            std::fs::create_dir_all(folder.join("docs")).unwrap();
        }
        let a = a.canonicalize().unwrap();
        let b = b.canonicalize().unwrap();
        let file = std::path::Path::new("docs/README.md");
        std::fs::write(a.join(file), "첫 줄\r\n둘째 줄\r\n").unwrap();
        std::fs::write(b.join(file), "B\n").unwrap();
        let mut left = Editor::default();
        let mut right = Editor::default();
        let old = left.open(&a, file).unwrap();
        assert_eq!(right.open(&b, file).unwrap().text, "B\n");
        assert!(
            left.open(&a, std::path::Path::new("../../b/api/docs/README.md"))
                .is_err()
        );
        std::fs::write(a.join("binary"), b"\0").unwrap();
        assert!(left.open(&a, std::path::Path::new("binary")).is_err());
        let current = left.open(&a, file).unwrap();
        assert!(left.save(old.id, "stale", None, false).is_err());
        assert!(matches!(
            left.save(current.id, "첫 줄\n새 줄\n", None, false)
                .unwrap(),
            Change::Saved { .. }
        ));
        assert_eq!(
            std::fs::read_to_string(a.join(file)).unwrap(),
            "첫 줄\r\n새 줄\r\n"
        );
        assert_eq!(std::fs::read_to_string(b.join(file)).unwrap(), "B\n");
    }

    #[test]
    fn refresh_and_late_results_preserve_the_displayed_disk_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let name = Path::new("README.md");
        let file = root.join(name);
        std::fs::write(&file, "before\n").unwrap();
        let mut editor = Editor::default();
        let opened = editor.open(&root, name).unwrap();
        std::fs::write(&file, "updated\r\n").unwrap();
        let base = digest("updated\r\n");
        assert!(
            matches!(disk_version(&root,name,&file,&opened.base),Disk::Changed { text,base: b } if text=="updated\n" && b==base)
        );
        assert!(matches!(
            disk_version(&root, name, &file, &base),
            Disk::Unchanged
        ));
        // The response might arrive after the user starts typing.
        assert!(matches!(
            editor
                .save_visible(opened.id, "draft", &opened.base, None, false)
                .unwrap(),
            Change::Conflict { .. }
        ));
        assert!(matches!(
            editor
                .save_visible(opened.id, "updated\nnext\n", &base, None, false)
                .unwrap(),
            Change::Saved { .. }
        ));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "updated\r\nnext\r\n"
        );
        std::fs::write(&file, "newer").unwrap();
        assert!(
            matches!(editor.save_visible(opened.id,"late",&base,None,false).unwrap(), Change::Conflict { disk } if disk=="newer")
        );
    }

    #[test]
    fn reviews_the_latest_disk_version_and_can_retry_a_failed_save() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().canonicalize().unwrap();
        let file = std::path::Path::new("README.md");
        let path = folder.join(file);
        std::fs::write(&path, "original\n").unwrap();
        let mut editor = Editor::default();
        let opened = editor.open(&folder, file).unwrap();
        std::fs::write(&path, "external\n").unwrap();
        let save = |editor: &mut Editor, reviewed, disk| {
            editor.save(opened.id, "edited\n", reviewed, disk)
        };
        assert!(
            matches!(save(&mut editor, None, false).unwrap(), Change::Conflict { disk } if disk == "external\n")
        );
        std::fs::write(&path, "latest\n").unwrap();
        assert!(
            matches!(save(&mut editor, Some("external\n"), false).unwrap(), Change::Conflict { disk } if disk == "latest\n")
        );
        assert!(
            matches!(save(&mut editor, Some("latest\n"), true).unwrap(), Change::Saved { text, .. } if text == "latest\n")
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(save(&mut editor, None, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "latest\n");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            matches!(save(&mut editor, None, false).unwrap(), Change::Saved { text, .. } if text == "edited\n")
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "edited\n");
    }
}
use std::path::{Path, PathBuf};
use std::{fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::State;

use super::{Desktop, message};

// The terminal editor also uses cursor operations from this shared module.
#[allow(dead_code)]
#[path = "../../../src/workspace/editor/document.rs"]
pub(super) mod document;
use document::{Document, SaveResult};

#[derive(Default)]
pub(super) struct Editor {
    next_id: u32,
    current: Option<Document>,
    restored_base: Option<String>,
    original_base: String,
}

#[derive(Serialize)]
pub(super) struct Opened {
    pub(super) id: u32,
    path: PathBuf,
    pub(super) text: String,
    target: PathBuf,
    #[serde(rename = "baseMatches")]
    base_matches: bool,
    base: String,
}

#[derive(Deserialize)]
pub(super) struct DraftBase {
    target: PathBuf,
    base: String,
}

#[derive(Serialize)]
pub(super) struct Entry {
    path: PathBuf,
    directory: bool,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub(super) enum Change {
    Saved { text: String, base: String },
    Conflict { disk: String },
}

pub(super) fn save_replacement(
    root: &Path,
    path: &Path,
    before: &str,
    after: String,
    same_file: impl Fn() -> bool,
) -> std::io::Result<bool> {
    let mut document = Document::open(root, path)?;
    if document.text != before || !same_file() {
        return Ok(false);
    }
    // Replacements preserve each original line ending, including mixed files.
    document.text = after;
    Ok(matches!(
        document.save_checked(None, same_file)?,
        SaveResult::Saved
    ))
}

pub(super) fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

impl Editor {
    pub(super) fn open(&mut self, folder: &Path, path: &Path) -> Result<Opened, Text> {
        self.open_document(folder, path, self.next_id + 1, None)
    }

    fn open_document(
        &mut self,
        folder: &Path,
        path: &Path,
        id: u32,
        draft_base: Option<(&Path, &str)>,
    ) -> Result<Opened, Text> {
        let document = Document::open(folder, path).map_err(message)?;
        if draft_base.is_some_and(|(target, _)| target != document.path) {
            return Err(Message::new("workspace_restore.path_changed").into());
        }
        self.next_id = id;
        self.restored_base = draft_base.map(|(_, base)| base.to_owned());
        self.original_base = digest(&document.text);
        let result = Opened {
            id: self.next_id,
            path: document.relative.clone(),
            text: document.text.replace("\r\n", "\n"),
            target: document.path.clone(),
            base_matches: self
                .restored_base
                .as_ref()
                .is_none_or(|base| base == &self.original_base),
            base: self
                .restored_base
                .clone()
                .unwrap_or_else(|| self.original_base.clone()),
        };
        self.current = Some(document);
        Ok(result)
    }

    fn save_visible(
        &mut self,
        id: u32,
        text: &str,
        base: &str,
        reviewed: Option<&str>,
        load_disk: bool,
    ) -> Result<Change, Text> {
        // Only adopt a refreshed baseline that the user actually saw. If
        // the disk changed again, retain the ordinary conflict workflow.
        if reviewed.is_none() && !load_disk && base != self.original_base {
            let doc = self
                .current
                .as_mut()
                .filter(|_| self.next_id == id)
                .ok_or(Message::new("error.file_closed"))?;
            let disk = doc.current().map_err(message)?;
            if digest(&disk) != base {
                return Ok(Change::Conflict { disk });
            }
            if let SaveResult::Conflict(disk) = doc.use_disk(&disk).map_err(message)? {
                return Ok(Change::Conflict { disk });
            }
            self.original_base = base.to_owned();
            self.restored_base = None;
        }
        self.save(id, text, reviewed, load_disk)
    }

    pub(super) fn save(
        &mut self,
        document_id: u32,
        text: &str,
        reviewed: Option<&str>,
        load_disk: bool,
    ) -> Result<Change, Text> {
        let current = self
            .current
            .as_mut()
            .filter(|_| document_id == self.next_id)
            .ok_or(Message::new("error.file_closed"))?;
        let result = if load_disk {
            current.use_disk(reviewed.ok_or(Message::new("error.review_disk"))?)
        } else {
            let disk;
            let reviewed = match (reviewed, &self.restored_base) {
                (None, Some(base)) => {
                    disk = current.current().map_err(message)?;
                    if &digest(&disk) != base {
                        return Ok(Change::Conflict { disk });
                    }
                    Some(disk.as_str())
                }
                _ => reviewed,
            };
            current.replace_text(text);
            current.save(reviewed)
        };
        Ok(match result.map_err(message)? {
            SaveResult::Saved => {
                self.restored_base = None;
                self.original_base = digest(&current.text);
                Change::Saved {
                    text: current.text.replace("\r\n", "\n"),
                    base: self.original_base.clone(),
                }
            }
            SaveResult::Conflict(disk) => Change::Conflict { disk },
        })
    }
}

#[tauri::command]
pub(super) fn editor_list(
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
) -> Result<Vec<Entry>, Text> {
    if cfg!(debug_assertions) && std::env::var_os("BURIM_FILE_WATCH_PROBE").is_some() {
        eprintln!(
            "file-tree-list {id} {}",
            if path.as_os_str().is_empty() {
                "root"
            } else {
                "branch"
            }
        );
    }
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let folder = &workspaces.folder_mut(id)?.path;
    document::files(folder, &path)
        .map_err(message)?
        .into_iter()
        .filter(|path| path.to_str().is_some())
        .map(|path| {
            let directory = folder
                .join(&path)
                .symlink_metadata()
                .map_err(message)?
                .is_dir();
            Ok(Entry { path, directory })
        })
        .collect()
}

pub(super) fn open_project_file(target: &Path) -> std::io::Result<std::fs::File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(target)?;
    #[cfg(target_os = "macos")]
    {
        use std::{ffi::CStr, os::fd::AsRawFd, os::unix::ffi::OsStrExt};
        let mut actual = [0; libc::MAXPATHLEN as usize];
        // Confirm the open descriptor still refers to the resolved file before reading bytes.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, actual.as_mut_ptr()) } == -1
            || CStr::from_bytes_until_nul(&actual).map(CStr::to_bytes).ok()
                != Some(target.as_os_str().as_bytes())
        {
            return Err(std::io::Error::other("The opened file path changed."));
        }
    }
    Ok(file)
}

fn image_data(root: &Path, path: &Path) -> Option<String> {
    const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
    let target = document::resolve(root, path).ok()?;
    let file = open_project_file(&target).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[cfg(test)]
#[test]
fn preview_image_checks_workspace_and_image_bytes() {
    use std::{fs, os::unix::fs::symlink};

    let workspace = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let png = b"\x89PNG\r\n\x1a\n";
    fs::write(root.join("valid.png"), png).unwrap();
    fs::write(root.join("html.png"), "<img>").unwrap();
    fs::write(outside.path().join("external.png"), png).unwrap();
    symlink(outside.path().join("external.png"), root.join("link.png")).unwrap();
    assert!(
        image_data(&root, Path::new("valid.png"))
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert!(image_data(&root, Path::new("html.png")).is_none());
    assert!(image_data(&root, Path::new("link.png")).is_none());
    assert!(image_data(&root, &outside.path().join("external.png")).is_none());
}

#[cfg(target_os = "macos")]
fn pdf_page(root: &Path, path: &Path, number: u32) -> Option<(String, u32)> {
    const MAX_PDF: u64 = 32 * 1024 * 1024;
    let target = document::resolve(root, path).ok()?;
    let file = open_project_file(&target).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PDF || number == 0 {
        return None;
    }
    let mut data = Vec::new();
    file.take(MAX_PDF + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > MAX_PDF || !data.starts_with(b"%PDF-") {
        return None;
    }
    unsafe extern "C" {
        fn burim_pdf_page(
            data: *const u8,
            size: usize,
            page: u32,
            out: *mut *mut u8,
            count: *mut u32,
        ) -> usize;
    }
    let mut out = std::ptr::null_mut();
    let mut count = 0;
    // Core Graphics uses the borrowed slice synchronously. Only the malloc'ed
    // PNG crosses the boundary, and is freed before returning to the webview.
    unsafe {
        let len = burim_pdf_page(data.as_ptr(), data.len(), number, &mut out, &mut count);
        if len == 0 || out.is_null() {
            return None;
        }
        let encoded = STANDARD.encode(std::slice::from_raw_parts(out, len));
        libc::free(out.cast());
        Some((format!("data:image/png;base64,{encoded}"), count))
    }
}

#[tauri::command]
pub(super) async fn editor_pdf_page(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
    page: u32,
) -> Result<Option<(String, u32)>, Text> {
    if window.label() != "main" {
        return Ok(None);
    }
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    #[cfg(target_os = "macos")]
    return tauri::async_runtime::spawn_blocking(move || pdf_page(&root, &path, page))
        .await
        .map_err(message);
    #[cfg(not(target_os = "macos"))]
    Ok(None)
}

fn stylesheet(root: &Path, path: &Path) -> Option<String> {
    const MAX_CSS: u64 = 1024 * 1024;
    let target = document::resolve(root, path).ok()?;
    if target != root.join(path) || !target.extension()?.eq_ignore_ascii_case("css") {
        return None;
    }
    let file = open_project_file(&target).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut css = String::new();
    file.take(MAX_CSS + 1).read_to_string(&mut css).ok()?;
    (css.len() as u64 <= MAX_CSS && document::validate_text(&css).is_ok()).then_some(css)
}

#[test]
fn html_stylesheets_are_bounded_project_css() {
    use std::{fs, os::unix::fs::symlink};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("page.CSS"), "body{}").unwrap();
    assert_eq!(
        stylesheet(&root, Path::new("page.CSS")).as_deref(),
        Some("body{}")
    );
    fs::write(root.join("other.txt"), "body{}").unwrap();
    symlink(root.join("other.txt"), root.join("alias.css")).unwrap();
    fs::File::create(root.join("large.css"))
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    for path in ["other.txt", "alias.css", "large.css"] {
        assert!(stylesheet(&root, Path::new(path)).is_none());
    }
}

#[tauri::command]
pub(super) async fn editor_preview_css(
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
) -> Result<Option<String>, Text> {
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || stylesheet(&root, &path))
        .await
        .map_err(message)
}

#[tauri::command]
pub(super) async fn editor_open_html(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
    base: String,
) -> Result<(), Text> {
    if window.label() != "main" {
        return Err(Message::new("editor.preview_web_blocked").into());
    }
    let (root, path) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let doc = workspaces
            .folder_mut(id)?
            .editor
            .get(&document_id)
            .and_then(|editor| editor.current.as_ref())
            .ok_or(Message::new("error.file_closed"))?;
        (doc.folder.clone(), doc.relative.clone())
    };
    tauri::async_runtime::spawn_blocking(move || {
        crate::terminal_file::open_html(&root, id, path, &base)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub(super) async fn editor_preview_image(
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
) -> Result<Option<String>, Text> {
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || image_data(&root, &path))
        .await
        .map_err(message)
}

fn preview_web_url(raw: &str) -> Option<String> {
    let (_, address) = raw.split_once("://")?;
    if address.starts_with('/') || raw.contains('\\') || raw.chars().any(char::is_control) {
        return None;
    }
    let url = tauri::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

#[test]
fn preview_web_preserves_http_destination_and_rejects_ambiguous_urls() {
    let address = "https://example.org/a(b)?q=1#part";
    assert_eq!(preview_web_url(address).as_deref(), Some(address));
    for invalid in [
        "https://user:pass@example.org/",
        "https:///missing",
        "https://example.org/\npage",
        "file:///tmp/a",
    ] {
        assert_eq!(preview_web_url(invalid), None);
    }
}

#[tauri::command]
pub(super) async fn editor_preview_open_web(url: String) -> Result<(), Text> {
    let web = preview_web_url(&url)
        .ok_or_else(|| Message::new("editor.preview_web_blocked"))?;
    super::about::open_in_browser(web).await
}

#[tauri::command]
pub(super) fn editor_open(
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
    draft_base: Option<DraftBase>,
) -> Result<Opened, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let next = workspaces.allocate_item();
    let folder = workspaces.folder_mut(id)?;
    let mut editor = Editor::default();
    let draft_base = draft_base
        .as_ref()
        .map(|draft| (draft.target.as_path(), draft.base.as_str()));
    let opened = editor.open_document(&folder.path, &path, next, draft_base)?;
    folder.editor.insert(opened.id, editor);
    Ok(opened)
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub(super) enum Disk {
    Unchanged,
    Changed { text: String, base: String },
    Missing,
    Retargeted,
    Unavailable,
}

// This probe must not advance the document baseline. Input can change
// while the file is being read or while the webview receives the result.
fn disk_version(root: &Path, relative: &Path, target: &Path, base: &str) -> Disk {
    let read = || -> std::io::Result<Disk> {
        let resolved = root.join(relative).canonicalize()?;
        if resolved != target || !resolved.starts_with(root) {
            return Ok(Disk::Retargeted);
        }
        let mut file = open_project_file(&resolved)?;
        if !file.metadata()?.is_file() {
            return Ok(Disk::Unavailable);
        }
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        document::validate_text(&text)?;
        let hash = digest(&text);
        Ok(if hash == base {
            Disk::Unchanged
        } else {
            Disk::Changed {
                text: text.replace("\r\n", "\n"),
                base: hash,
            }
        })
    };
    match read() {
        Ok(result) => result,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Disk::Missing,
        Err(_) => Disk::Unavailable,
    }
}

#[tauri::command]
pub(super) async fn editor_disk(
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
    base: String,
) -> Result<Disk, Text> {
    let (root, relative, target) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let doc = workspaces
            .folder_mut(id)?
            .editor
            .get(&document_id)
            .and_then(|editor| editor.current.as_ref())
            .ok_or(Message::new("error.file_closed"))?;
        (doc.folder.clone(), doc.relative.clone(), doc.path.clone())
    };
    tauri::async_runtime::spawn_blocking(move || disk_version(&root, &relative, &target, &base))
        .await
        .map_err(message)
}

#[tauri::command]
pub(super) fn editor_save(
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
    text: String,
    base: String,
    reviewed: Option<String>,
    load_disk: bool,
) -> Result<Change, Text> {
    desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .editor
        .get_mut(&document_id)
        .ok_or(Message::new("error.file_closed"))?
        .save_visible(document_id, &text, &base, reviewed.as_deref(), load_disk)
}

#[tauri::command]
pub(super) fn editor_close(
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let editor = &mut workspaces.folder_mut(id)?.editor;
    if editor.contains_key(&document_id) {
        desktop.recovery.lock().map_err(message)?.finish([document_id])?;
    }
    editor
        .remove(&document_id)
        .ok_or(Message::new("error.file_closed"))?;
    Ok(())
}

impl Editor {
    pub(super) fn paths(&self) -> Option<(&Path, &Path)> {
        self.current
            .as_ref()
            .map(|doc| (doc.relative.as_path(), doc.path.as_path()))
    }

    pub(super) fn moved(&mut self, from: &Path, to: &Path) {
        let Some(doc) = self.current.as_mut() else {
            return;
        };
        let Ok(tail) = doc.relative.strip_prefix(from) else {
            return;
        };
        let mut next = to.to_path_buf();
        if !tail.as_os_str().is_empty() {
            next.push(tail);
        }
        doc.path = doc.folder.join(&next);
        doc.relative = next;
    }
}
