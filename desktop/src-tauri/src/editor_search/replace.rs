use super::*;
use serde::Deserialize;
use std::os::unix::fs::MetadataExt;

#[derive(Default, Serialize)]
pub(crate) struct Preview {
    pub(super) files: Vec<Candidate>,
    skipped: usize,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Candidate {
    path: String,
    version: String,
    matches: usize,
    pub(super) changes: usize,
    reason: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Difference {
    before: String,
    after: String,
}

fn validate(query: &str, replacement: &str) -> io::Result<()> {
    if query.is_empty() || query.contains(['\r', '\n']) || replacement.contains(['\r', '\n']) {
        return Err(io::Error::other("Invalid replacement"));
    }
    editor::document::validate_text(replacement)
}

fn identity(root: &Path, path: &Path) -> io::Result<String> {
    if path
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(part) if part != ".git"))
    {
        return Err(io::Error::other("Invalid project path"));
    }
    let target = editor::document::resolve(root, path)?;
    let meta = target.symlink_metadata()?;
    if target != root.join(path) || !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("Invalid project file"));
    }
    Ok(format!(
        "{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.mtime(),
        meta.mtime_nsec()
    ))
}

// ASCII folding preserves byte offsets. Never scan inserted text or allocate an
// unbounded expansion when a short query matches most of a large file.
fn transform(
    text: &str,
    query: &str,
    replacement: &str,
    file: &mut Candidate,
    build: bool,
) -> String {
    let mut output = String::new();
    let mut start = 0;
    let mut size = text.len();
    for (offset, _) in text
        .to_ascii_lowercase()
        .match_indices(&query.to_ascii_lowercase())
    {
        file.matches += 1;
        let end = offset + query.len();
        if &text[offset..end] == replacement {
            continue;
        }
        file.changes += 1;
        size = size - query.len() + replacement.len();
        if size > MAX_FILE_BYTES as usize {
            file.reason = Some("large".into());
        } else if build {
            output.push_str(&text[start..offset]);
            output.push_str(replacement);
            start = end;
        }
    }
    if build && file.reason.is_none() {
        output.push_str(&text[start..]);
    }
    output
}

fn inspect(
    root: &Path,
    label: &str,
    query: &str,
    replacement: &str,
    build: bool,
) -> io::Result<(Candidate, Difference)> {
    let path = Path::new(label);
    let stamp = identity(root, path)?;
    let before = read_text(root, path)?.ok_or_else(|| io::Error::other("Not text"))?;
    let mut file = Candidate {
        path: label.into(),
        ..Default::default()
    };
    let after = transform(&before, query, replacement, &mut file, build);
    if file.matches > 0 {
        let spec = format!(
            "{}\0{}\0{}\0{}\0{}",
            root.display(),
            label,
            query.to_ascii_lowercase(),
            replacement,
            editor::digest(&before)
        );
        file.version = format!("{}:{}", stamp, editor::digest(&spec));
        if stamp != identity(root, path)? {
            file.reason = Some("changed".into());
        } else if file.reason.is_none() && root.join(path).metadata()?.permissions().readonly() {
            file.reason = Some("readonly".into());
        }
    }
    Ok((file, Difference { before, after }))
}

pub(super) fn preview(
    root: &Path,
    query: &str,
    replacement: &str,
    paths: Option<Vec<String>>,
    current: impl Fn() -> bool,
) -> io::Result<Preview> {
    validate(query, replacement)?;
    let mut result = Preview::default();
    if let Some(paths) = paths {
        for path in paths {
            if !current() {
                return Ok(Preview::default());
            }
            let file = inspect(root, &path, query, replacement, false)
                .map(|v| v.0)
                .unwrap_or_else(|_| Candidate {
                    path,
                    reason: Some("unavailable".into()),
                    ..Default::default()
                });
            result.files.push(file);
        }
    } else {
        result.skipped = walk_files(root, &current, |label| {
            let (file, _) = inspect(root, label, query, replacement, false)?;
            if file.matches > 0 {
                result.files.push(file);
            }
            Ok(true)
        })?;
    }
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

fn checked(root: &Path, file: &Candidate, query: &str, replacement: &str) -> Option<Difference> {
    validate(query, replacement).ok()?;
    let (now, diff) = inspect(root, &file.path, query, replacement, true).ok()?;
    (now.version == file.version
        && now.matches == file.matches
        && now.changes == file.changes
        && now.changes > 0
        && now.reason.as_deref().is_none_or(|r| r == "readonly"))
    .then_some(diff)
}

fn project(state: &Desktop, id: u32) -> Result<PathBuf, Text> {
    Ok(state
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone())
}

#[tauri::command]
pub(crate) async fn editor_replace_preview(
    app: AppHandle,
    id: u32,
    query: String,
    replacement: String,
    paths: Option<Vec<String>>,
    request: u64,
) -> Result<Preview, Text> {
    let state = app.state::<Desktop>();
    let root = project(&state, id)?;
    state.editor_search_request.fetch_max(request, Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Desktop>();
        preview(&root, &query, &replacement, paths, || {
            state.editor_search_request.load(Relaxed) == request
        })
        .map_err(message)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub(crate) async fn editor_replace_detail(
    state: State<'_, Desktop>,
    id: u32,
    file: Candidate,
    query: String,
    replacement: String,
) -> Result<Option<Difference>, Text> {
    let root = project(&state, id)?;
    tauri::async_runtime::spawn_blocking(move || checked(&root, &file, &query, &replacement))
        .await
        .map_err(message)
}

fn apply(root: &Path, file: &Candidate, query: &str, replacement: &str) -> &'static str {
    let Some(diff) = checked(root, file, query, replacement) else {
        return "changed";
    };
    let path = Path::new(&file.path);
    let stamp = file.version.rsplit_once(':').unwrap().0;
    let same = || identity(root, path).is_ok_and(|now| now == stamp);
    match editor::save_replacement(root, path, &diff.before, diff.after, same) {
        Ok(true) => "saved",
        Ok(false) => "changed",
        Err(_) if !same() => "changed",
        Err(_) => "failed",
    }
}

#[tauri::command]
pub(crate) async fn editor_replace_file(
    state: State<'_, Desktop>,
    id: u32,
    file: Candidate,
    query: String,
    replacement: String,
) -> Result<&'static str, Text> {
    let root = project(&state, id)?;
    tauri::async_runtime::spawn_blocking(move || apply(&root, &file, &query, &replacement))
        .await
        .map_err(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn literal_preview_respects_boundaries_and_counts_only_real_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let a = root.join("a/api");
        let b = root.join("b/api");
        for folder in [&a, &b] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::create_dir(a.join(".git")).unwrap();
        fs::write(a.join(".git/config"), "foo").unwrap();
        fs::write(a.join("invalid"), b"foo\x00").unwrap();
        fs::File::create(a.join("large"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let original = "🙂한글 foo Foo FOO\r\n한글🙂\n";
        fs::write(a.join("shared"), original).unwrap();
        fs::write(b.join("shared"), "foo").unwrap();
        symlink(b.join("shared"), a.join("link")).unwrap();
        assert!(preview(&a, "", "", None, || true).is_err());
        let found = preview(&a, "FOO", "foo", None, || true).unwrap();
        assert_eq!((found.files.len(), found.skipped), (1, 2));
        let f = &found.files[0];
        assert_eq!((f.matches, f.changes), (3, 2));
        let diff = checked(&a, f, "foo", "foo").unwrap();
        assert_eq!(diff.after, "🙂한글 foo foo foo\r\n한글🙂\n");
        let deleted = preview(&a, "한글", "", None, || true).unwrap();
        assert_eq!(
            checked(&a, &deleted.files[0], "한글", "").unwrap().after,
            "🙂 foo Foo FOO\r\n🙂\n"
        );
        assert_eq!(
            transform("aaa", "aa", "aaaa", &mut Candidate::default(), true),
            "aaaaa"
        );
        assert_eq!(fs::read_to_string(a.join("shared")).unwrap(), original);
        assert_eq!(fs::read_to_string(b.join("shared")).unwrap(), "foo");
    }

    #[test]
    fn only_verified_files_are_saved_and_retry_is_scoped() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let a = root.join("a/api");
        let b = root.join("b/api");
        for dir in [&a, &b] {
            fs::create_dir_all(dir).unwrap();
        }
        let initial = "🙂foo\r\nFoo\n";
        for path in [
            "ok",
            "stale",
            "write",
            "replaced",
            "link",
            "gone",
            "untouched",
        ] {
            fs::write(a.join(path), initial).unwrap();
        }
        fs::write(b.join("ok"), initial).unwrap();
        let mode = |path: &str, bits| {
            fs::set_permissions(a.join(path), fs::Permissions::from_mode(bits)).unwrap()
        };
        mode("ok", 0o750);
        let plan = preview(&a, "foo", "bar", None, || true).unwrap();
        let file = |name: &str| plan.files.iter().find(|f| f.path == name).unwrap();
        fs::write(a.join("stale"), "foo!").unwrap();
        mode("write", 0o444);
        fs::write(a.join("new"), initial).unwrap();
        fs::rename(a.join("new"), a.join("replaced")).unwrap();
        for path in ["link", "gone"] {
            fs::remove_file(a.join(path)).unwrap();
        }
        symlink(b.join("ok"), a.join("link")).unwrap();
        let save = |path| apply(&a, file(path), "foo", "bar");
        assert_eq!(apply(&b, file("ok"), "foo", "bar"), "changed");
        assert_eq!(apply(&a, file("ok"), "foo", "other"), "changed");
        assert_eq!(
            [save("ok"), save("stale"), save("write")],
            ["saved", "changed", "failed"]
        );
        assert_eq!(save("ok"), "changed");
        for path in ["replaced", "link", "gone"] {
            assert_eq!(save(path), "changed");
        }
        let read = |path: &str| fs::read_to_string(a.join(path)).unwrap();
        assert_eq!(read("ok"), "🙂bar\r\nbar\n");
        assert_eq!(a.join("ok").metadata().unwrap().mode() & 0o777, 0o750);
        for path in ["write", "untouched", "replaced", "link"] {
            assert_eq!(read(path), initial);
        }
        assert_eq!(read("stale"), "foo!");
        assert!(!a.join("gone").exists());
        mode("write", 0o644);
        let retry = preview(
            &a,
            "foo",
            "bar",
            Some(vec!["stale".into(), "write".into()]),
            || true,
        )
        .unwrap();
        assert_eq!(retry.files.len(), 2);
        assert_eq!(apply(&a, &retry.files[0], "foo", "bar"), "saved");
        assert_eq!(read("stale"), "bar!");
        assert_eq!(read("write"), initial);
        assert_eq!(fs::read_to_string(b.join("ok")).unwrap(), initial);
    }
}
