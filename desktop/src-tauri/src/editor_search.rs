use crate::{Desktop, editor, i18n::Text, message};
use serde::Serialize;
use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};
use tauri::{AppHandle, Manager, State};

pub(super) mod replace;

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RESULTS: usize = 200;
const EXCERPT_CONTEXT: usize = 72;

#[derive(Serialize)]
struct Hit {
    path: String,
    line: usize,
    column: usize,
    excerpt: String,
    base: String,
}

#[derive(Default, Serialize)]
pub(super) struct SearchResults {
    hits: Vec<Hit>,
    skipped: usize,
    limited: bool,
}

fn read_text(root: &Path, path: &Path) -> io::Result<Option<String>> {
    let target = editor::document::resolve(root, path)?;
    if target != root.join(path) {
        return Ok(None);
    }
    let file = editor::open_project_file(&target)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("The file is too large to search."));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other("The file is too large to search."));
    }
    Ok(String::from_utf8(bytes)
        .ok()
        .filter(|text| editor::document::validate_text(text).is_ok()))
}

fn excerpt(line: &str, column: usize) -> String {
    let start = line[..column]
        .char_indices()
        .rev()
        .nth(EXCERPT_CONTEXT - 1)
        .map_or(0, |(offset, _)| offset);
    let end = line[column..]
        .char_indices()
        .nth(EXCERPT_CONTEXT)
        .map_or(line.len(), |(offset, _)| column + offset);
    format!(
        "{}{}{}",
        if start == 0 { "" } else { "…" },
        &line[start..end],
        if end == line.len() { "" } else { "…" },
    )
}

fn walk_files(
    root: &Path,
    current: &impl Fn() -> bool,
    mut visit: impl FnMut(&str) -> io::Result<bool>,
) -> io::Result<usize> {
    let mut skipped = 0;
    let mut directories = vec![fs::read_dir(root)?];
    while let Some(entries) = directories.last_mut() {
        if !current() {
            break;
        }
        let Some(entry) = entries.next() else {
            directories.pop();
            continue;
        };
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        if entry.file_name() == ".git" {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            skipped += 1;
            continue;
        };
        let full_path = entry.path();
        let path = full_path
            .strip_prefix(root)
            .expect("entry under search root");
        let Some(label) = path.to_str() else {
            skipped += 1;
            continue;
        };
        if kind.is_dir() {
            match editor::document::resolve(root, path) {
                Ok(resolved) if resolved == full_path => match fs::read_dir(resolved) {
                    Ok(children) => directories.push(children),
                    Err(_) => skipped += 1,
                },
                _ => skipped += 1,
            }
        } else if kind.is_file() {
            match visit(label) {
                Ok(true) => (),
                Ok(false) => break,
                Err(_) => skipped += 1,
            }
        }
    }
    Ok(skipped)
}

fn search(root: &Path, query: &str, current: impl Fn() -> bool) -> io::Result<SearchResults> {
    let mut result = SearchResults::default();
    if query.is_empty() || !current() {
        return Ok(result);
    }
    let query = query.to_ascii_lowercase();
    result.skipped = walk_files(root, &current, |label| {
        let Some(text) = read_text(root, Path::new(label))? else {
            return Ok(true);
        };
        let mut base = None;
        for (line_number, line) in text.lines().enumerate() {
            if !current() {
                return Ok(false);
            }
            let lower = line.to_ascii_lowercase();
            let Some(offset) = lower.find(&query) else {
                continue;
            };
            if result.hits.len() == MAX_RESULTS {
                result.limited = true;
                return Ok(false);
            }
            result.hits.push(Hit {
                path: label.to_owned(),
                line: line_number + 1,
                column: line[..offset].encode_utf16().count(),
                excerpt: excerpt(line, offset),
                base: base.get_or_insert_with(|| editor::digest(&text)).clone(),
            });
        }
        Ok(true)
    })?;
    if !current() {
        return Ok(SearchResults::default());
    }
    result
        .hits
        .sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Ok(result)
}

fn matches_snapshot(root: &Path, path: &Path, base: &str) -> io::Result<bool> {
    Ok(read_text(root, path)?.is_some_and(|text| editor::digest(&text) == base))
}

#[tauri::command]
pub(super) async fn editor_search(
    app: AppHandle,
    id: u32,
    query: String,
    request: u64,
) -> Result<SearchResults, Text> {
    let state = app.state::<Desktop>();
    let root = state
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    state.editor_search_request.fetch_max(request, Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Desktop>();
        search(&root, &query, || {
            state.editor_search_request.load(Relaxed) == request
        })
        .map_err(message)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub(super) fn editor_cancel_search(state: State<'_, Desktop>, request: u64) {
    state.editor_search_request.fetch_max(request, Relaxed);
}

#[tauri::command]
pub(super) async fn editor_check_search_result(
    state: State<'_, Desktop>,
    id: u32,
    path: PathBuf,
    base: String,
) -> Result<bool, Text> {
    let root = state
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        matches_snapshot(&root, &path, &base).map_err(message)
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn reads_only_saved_project_text_and_reports_utf16_locations() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let a = root.join("a/workspace");
        let b = root.join("b/workspace");
        fs::create_dir_all(a.join("nested")).unwrap();
        fs::create_dir_all(a.join(".git")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(
            a.join("nested/shared.md"),
            "Heading\r\n🙂한글 a.b Foo\r\nfoo again",
        )
        .unwrap();
        fs::write(a.join("shared.md"), "한글 at root\n").unwrap();
        fs::write(a.join(".git/config"), "한글 foo").unwrap();
        fs::write(a.join("binary"), b"foo\0binary").unwrap();
        fs::write(b.join("shared.md"), "한글 foo outside").unwrap();
        symlink(&b, a.join("other")).unwrap();
        symlink(b.join("shared.md"), a.join("linked.md")).unwrap();

        let korean = search(&a, "한글", || true).unwrap();
        assert_eq!(korean.hits.len(), 2);
        assert_eq!(korean.hits[0].path, "nested/shared.md");
        assert_eq!((korean.hits[0].line, korean.hits[0].column), (2, 2));
        assert_eq!(korean.hits[0].excerpt, "🙂한글 a.b Foo");
        assert_eq!(korean.hits[1].path, "shared.md");
        let ascii = search(&a, "fOo", || true).unwrap();
        assert_eq!(
            ascii.hits.iter().map(|hit| hit.line).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(search(&a, "a.b", || true).unwrap().hits.len(), 1);
        assert!(search(&a, "outside", || true).unwrap().hits.is_empty());
        assert!(search(&a, "", || true).unwrap().hits.is_empty());
        assert!(search(&a, "foo", || false).unwrap().hits.is_empty());
        assert!(matches_snapshot(&a, Path::new("nested/shared.md"), &ascii.hits[0].base).unwrap());
        fs::write(a.join("nested/shared.md"), "new disk content").unwrap();
        assert!(!matches_snapshot(&a, Path::new("nested/shared.md"), &ascii.hits[0].base).unwrap());
    }

    #[test]
    fn reports_limits_without_discarding_valid_matches() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        fs::write(root.join("many.txt"), "match\n".repeat(MAX_RESULTS + 1)).unwrap();
        let big = fs::File::create(root.join("huge.txt")).unwrap();
        big.set_len(MAX_FILE_BYTES + 1).unwrap();
        let result = search(&root, "match", || true).unwrap();
        assert_eq!(result.hits.len(), MAX_RESULTS);
        assert!(result.limited);
        // Scan to completion to test reporting of an unread file.
        let result = search(&root, "missing", || true).unwrap();
        assert_eq!(result.skipped, 1);
        assert!(result.hits.is_empty());
    }

    #[test]
    fn preview_counts_every_occurrence() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let original = format!("foo foo\n{}", "foo\n".repeat(200));
        fs::write(root.join("many.txt"), &original).unwrap();
        let ordinary = search(&root, "foo", || true).unwrap();
        assert!(ordinary.limited);
        assert_eq!(ordinary.hits.len(), 200);
        let result = replace::preview(&root, "foo", "bar", None, || true).unwrap();
        assert_eq!(result.files[0].changes, 202);
        assert_eq!(fs::read_to_string(root.join("many.txt")).unwrap(), original);
    }
}
