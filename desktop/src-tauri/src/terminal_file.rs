use crate::{
    Desktop, editor,
    i18n::{Message, Text},
    message,
    tree::Target,
};
use serde::Serialize;
use std::{
    ffi::{CStr, CString},
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tauri::State;

unsafe extern "C" {
    fn burim_terminal_file_kind(path: *const libc::c_char) -> libc::c_int;
    fn burim_open_html_page(path: *const libc::c_char) -> libc::c_int;
    fn burim_open_terminal_document(path: *const libc::c_char) -> libc::c_int;
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Destination {
    Editor,
    Application,
    Finder,
}

fn blocked() -> Text {
    Message::new("editor.preview_web_blocked").into()
}

fn destination(path: &Path, name: &CStr) -> Result<Destination, Text> {
    let meta = path.symlink_metadata().map_err(message)?;
    if meta.is_dir() || meta.permissions().mode() & 0o111 != 0 {
        return Ok(Destination::Finder);
    }
    // SAFETY: the native functions synchronously consume the checked UTF-8 path.
    match unsafe { burim_terminal_file_kind(name.as_ptr()) } {
        1 => return Ok(Destination::Editor),
        2 => return Ok(Destination::Application),
        3 => (),
        _ => return Ok(Destination::Finder),
    }

    // Extensionless files and unknown types may be ordinary project text.
    // Bound the probe, allowing a partial UTF-8 character or CRLF at its end.
    let mut bytes = Vec::new();
    editor::open_project_file(path)
        .map_err(message)?
        .take(8192)
        .read_to_end(&mut bytes)
        .map_err(message)?;
    let partial = meta.len() > bytes.len() as u64;
    let sample = match std::str::from_utf8(&bytes) {
        Ok(s) => s,
        Err(e) if partial && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap()
        }
        Err(_) => return Ok(Destination::Application),
    };
    let sample = if partial {
        sample.strip_suffix('\r').unwrap_or(sample)
    } else {
        sample
    };
    Ok(if editor::document::validate_text(sample).is_ok() {
        Destination::Editor
    } else {
        Destination::Application
    })
}

// Inspection cannot open another app. The picker may close while this work runs.
fn inspect(
    root: &Path,
    id: u32,
    path: PathBuf,
    allow_directory: bool,
) -> Result<(Target, Destination, CString), Text> {
    if path.as_os_str().is_empty()
        || path
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
    {
        return Err(blocked());
    }
    let target = match Target::read(root, id, path.clone(), false) {
        Err(_) if allow_directory => Target::read(root, id, path.clone(), true)?,
        result => result?,
    };
    let full = root.join(path);
    let name = CString::new(full.to_str().ok_or_else(blocked)?).map_err(message)?;
    let dest = destination(&full, &name)?;
    target.check(root, id)?;
    Ok((target, dest, name))
}

pub(crate) fn inspect_file(
    root: &Path,
    id: u32,
    path: PathBuf,
) -> Result<(Target, Destination), Text> {
    let (target, dest, _) = inspect(root, id, path, false)?;
    Ok((target, dest))
}

pub(crate) fn open_html(root: &Path, id: u32, path: PathBuf, base: &str) -> Result<(), Text> {
    let name = checked_html(root, id, path, base)?;
    // SAFETY: name owns the validated UTF-8 file path until open returns.
    if unsafe { burim_open_html_page(name.as_ptr()) } == 0 {
        return Err(Message::new("editor.html_open_failed").into());
    }
    Ok(())
}

fn checked_html(root: &Path, id: u32, path: PathBuf, base: &str) -> Result<CString, Text> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
    {
        return Err(blocked());
    }
    let (target, dest, name) = inspect(root, id, path, false)?;
    if dest != Destination::Editor {
        return Err(blocked());
    }
    let full = target.check(root, id)?;
    let text = editor::document::read_text(&full).map_err(message)?;
    if editor::digest(&text) != base {
        return Err(Message::new("editor.html_changed").into());
    }
    target.check(root, id)?;
    Ok(name)
}

fn route(
    root: &Path,
    id: u32,
    path: PathBuf,
    expected: Option<Target>,
    open: impl FnOnce(&CStr) -> bool,
    reveal: impl FnOnce(&Path) -> Result<(), Text>,
) -> Result<Destination, Text> {
    let (target, dest, name) = inspect(root, id, path, expected.is_none())?;
    if expected.is_some_and(|previous| previous != target) {
        return Err(blocked());
    }
    if dest == Destination::Editor {
        return Ok(dest);
    }
    if dest == Destination::Application && open(&name) {
        return Ok(dest);
    }
    reveal(&target.check(root, id)?)?;
    Ok(Destination::Finder)
}

#[tauri::command]
pub(crate) async fn open_terminal_file(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
    expected: Option<Target>,
) -> Result<Destination, Text> {
    if window.label() != "main" {
        return Err(blocked());
    }
    let root = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        route(
            &root,
            id,
            path,
            expected,
            |name| {
                // SAFETY: the path remains valid for the synchronous Launch Services request.
                unsafe { burim_open_terminal_document(name.as_ptr()) != 0 }
            },
            crate::tree::reveal_file,
        )
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn html_page_uses_only_the_current_saved_project_document() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let text = "<p>한글</p>";
        let check = |path: &str| checked_html(&root, 1, path.into(), &editor::digest(text));
        for name in ["page #1.html", "한글.HTM", "other.txt"] {
            fs::write(root.join(name), text).unwrap();
        }
        assert!(check("page #1.html").is_ok());
        assert!(check("한글.HTM").is_ok());
        assert!(check("other.txt").is_err());
        symlink(root.join("other.txt"), root.join("alias.html")).unwrap();
        assert!(check("alias.html").is_err());
        fs::write(root.join("page #1.html"), "changed").unwrap();
        assert!(check("page #1.html").is_err());
        fs::set_permissions(root.join("한글.HTM"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check("한글.HTM").is_err());
    }

    #[test]
    fn terminal_files_use_the_editor_application_or_finder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let link = |path: &str, accepted: bool| {
            let full = root.join(path);
            let (mut opened, mut revealed) = (false, false);
            let result = route(
                &root,
                1,
                path.into(),
                None,
                |name| {
                    assert_eq!(name.to_str().unwrap(), full.to_str().unwrap());
                    opened = true;
                    accepted
                },
                |file| {
                    assert_eq!(file, full);
                    revealed = true;
                    Ok(())
                },
            )
            .unwrap();
            (result, opened, revealed)
        };
        for path in [
            "노트 (2).md",
            "log.txt",
            "SHA256SUMS",
            ".env",
            "main.rs",
            "file.sh",
            "sample.xyzabc",
        ] {
            fs::write(root.join(path), "한글\n").unwrap();
            assert_eq!(
                link(path, true),
                (Destination::Editor, false, false),
                "{path}"
            );
        }
        for path in [
            "Burim_0.3.2_macos_arm64.dmg",
            "보고서.PDF",
            "a.png",
            "a.svg",
            "a.zip",
            "data.unknownext",
        ] {
            fs::write(root.join(path), b"\x00\xff").unwrap();
            assert_eq!(
                link(path, true),
                (Destination::Application, true, false),
                "{path}"
            );
            assert_eq!(
                link(path, false),
                (Destination::Finder, true, true),
                "{path}"
            );
        }
        for path in ["Test.app", "assets"] {
            fs::create_dir(root.join(path)).unwrap();
            assert_eq!(link(path, true), (Destination::Finder, false, true));
        }
        for path in [
            "Install.PKG",
            "script.command",
            "redirect.webloc",
            "terminal.terminal",
            "run",
        ] {
            let file = root.join(path);
            fs::write(&file, b"\0").unwrap();
            if path == "run" {
                fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
            }
            assert_eq!(
                link(path, true),
                (Destination::Finder, false, true),
                "{path}"
            );
        }
    }

    #[test]
    fn terminal_files_reject_escapes_and_replaced_targets_before_finder_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("disk.dmg");
        fs::write(&file, b"disk").unwrap();
        symlink(&file, root.join("link")).unwrap();
        let (original, kind) = inspect_file(&root, 1, "disk.dmg".into()).unwrap();
        assert_eq!(kind, Destination::Application);
        fs::rename(&file, root.join("old")).unwrap();
        fs::write(&file, b"new file at same path").unwrap();
        assert!(
            route(
                &root,
                1,
                "disk.dmg".into(),
                Some(original),
                |_| panic!("opened replacement"),
                |_| panic!("revealed replacement")
            )
            .is_err()
        );
        for bad in [
            "",
            "../disk.dmg",
            "/tmp/test",
            "link",
            "missing",
            "./disk.dmg",
        ] {
            assert!(
                route(
                    &root,
                    1,
                    bad.into(),
                    None,
                    |_| panic!("opened"),
                    |_| panic!("revealed")
                )
                .is_err()
            );
        }
        assert!(
            route(
                &root,
                1,
                "disk.dmg".into(),
                None,
                |_| {
                    fs::rename(&file, root.join("moved")).unwrap();
                    fs::write(&file, b"replacement").unwrap();
                    false
                },
                |_| panic!("replacement revealed")
            )
            .is_err()
        );
    }
}
