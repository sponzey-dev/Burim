use crate::{Desktop, editor};
#[path = "work_review.rs"]
pub(super) mod work_review;
use git2::{Delta, DiffDelta, FileMode, Patch, Repository, StatusOptions};
use std::io::Read;

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Deserialize)]
pub(super) struct Key {
    path: String,
    staged: bool,
}

#[derive(Debug, Serialize)]
struct Entry {
    path: String,
    previous: Option<String>,
    staged: bool,
    status: &'static str,
}

#[derive(Serialize)]
struct Line {
    old: Option<u32>,
    new: Option<u32>,
    text: String,
    ending: &'static str,
}

#[derive(Serialize)]
struct Comparison {
    lines: Vec<Line>,
    base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<[String; 2]>,
}

#[derive(Default, Serialize)]
pub(super) struct Review {
    entries: Vec<Entry>,
    comparison: Option<Result<Comparison, &'static str>>,
}

fn discover(root: &Path) -> Result<Option<Repository>, ()> {
    match Repository::discover(root) {
        Ok(repo) if repo.is_bare() => Ok(None),
        Ok(repo) if repo.workdir().is_some_and(|p| root.starts_with(p)) => Ok(Some(repo)),
        Err(e) if e.code() == git2::ErrorCode::NotFound => Ok(None),
        _ => Err(()),
    }
}

#[tauri::command]
pub(super) async fn git_review(
    desktop: tauri::State<'_, Desktop>,
    id: u32,
    probe: bool,
    selected: Option<Key>,
) -> Result<Option<Review>, ()> {
    let root = desktop
        .workspaces
        .lock()
        .map_err(|_| ())?
        .folder_mut(id)
        .map_err(|_| ())?
        .path
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        if probe {
            return Ok(discover(&root)?.map(|_| Review::default()));
        }
        review(&root, selected.as_ref())
    })
    .await
    .map_err(|_| ())?
}

fn review(root: &Path, selected: Option<&Key>) -> Result<Option<Review>, ()> {
    let Some(repo) = discover(root)? else {
        return Ok(None);
    };
    let prefix = root
        .strip_prefix(repo.workdir().ok_or(())?)
        .map_err(|_| ())?;
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .renames_head_to_index(true)
        .include_unreadable(true)
        .include_ignored(false)
        .update_index(false);
    if !prefix.as_os_str().is_empty() {
        opts.disable_pathspec_match(true).pathspec(prefix);
    }
    let statuses = repo.statuses(Some(&mut opts)).map_err(|_| ())?;
    let mut result = Review::default();
    for row in statuses.iter() {
        // Each side has its own paths, even for a rename followed by an edit.
        for (staged, delta) in [(true, row.head_to_index()), (false, row.index_to_workdir())] {
            let Some(delta) = delta else { continue };
            if row.status().is_conflicted() && staged && row.index_to_workdir().is_some() {
                continue;
            }
            let status = if row.status().is_conflicted() {
                "conflict"
            } else {
                match delta.status() {
                    Delta::Added => "added",
                    Delta::Deleted => "deleted",
                    Delta::Renamed => "renamed",
                    Delta::Untracked => "untracked",
                    Delta::Modified | Delta::Typechange => "modified",
                    Delta::Unreadable => "unreadable",
                    Delta::Conflicted => "conflict",
                    Delta::Copied => "added",
                    Delta::Unmodified | Delta::Ignored => continue,
                }
            };
            let target = if status == "deleted" {
                delta.old_file()
            } else {
                delta.new_file()
            };
            let Some(relative) = target.path().and_then(|p| p.strip_prefix(prefix).ok()) else {
                continue;
            };
            let path = relative.to_str().ok_or(())?.to_owned();
            let previous = if status == "renamed" {
                Some(
                    delta
                        .old_file()
                        .path()
                        .ok_or(())?
                        .strip_prefix(prefix)
                        .map_err(|_| ())?
                        .to_str()
                        .ok_or(())?
                        .to_owned(),
                )
            } else {
                None
            };
            if selected.is_some_and(|k| k.staged == staged && k.path == path) {
                result.comparison = Some(if matches!(status, "conflict" | "unreadable") {
                    Err(status)
                } else {
                    compare(&repo, root, relative, staged, &delta)
                });
            }
            result.entries.push(Entry {
                path,
                previous,
                staged,
                status,
            });
        }
    }
    Ok(Some(result))
}

// Bound each side like workspace text search. Refuse partial output.
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 50_000;
type ReadResult<T> = Result<T, &'static str>;

fn blob(repo: &Repository, file: git2::DiffFile<'_>) -> ReadResult<Vec<u8>> {
    if !matches!(
        file.mode(),
        FileMode::Blob | FileMode::BlobExecutable | FileMode::BlobGroupWritable
    ) {
        return Err("special");
    }
    let (len, _) = repo
        .odb()
        .and_then(|db| db.read_header(file.id()))
        .map_err(|_| "unreadable")?;
    if len > MAX_BYTES {
        return Err("large");
    }
    Ok(repo
        .find_blob(file.id())
        .map_err(|_| "unreadable")?
        .content()
        .to_vec())
}

fn disk(root: &Path, relative: &Path) -> ReadResult<Vec<u8>> {
    let path = editor::document::resolve(root, relative).map_err(|_| "unreadable")?;
    if path != root.join(relative) {
        return Err("special");
    }
    let file = editor::open_project_file(&path).map_err(|_| "unreadable")?;
    let meta = file.metadata().map_err(|_| "unreadable")?;
    if !meta.is_file() {
        return Err("special");
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err("large");
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "unreadable")?;
    if bytes.len() > MAX_BYTES {
        return Err("large");
    }
    Ok(bytes)
}

fn compare(
    repo: &Repository,
    root: &Path,
    path: &Path,
    staged: bool,
    delta: &DiffDelta<'_>,
) -> ReadResult<Comparison> {
    let before = match delta.status() {
        Delta::Added | Delta::Untracked => Vec::new(),
        _ => blob(repo, delta.old_file())?,
    };
    let deleted = delta.status() == Delta::Deleted;
    let after = if deleted {
        Vec::new()
    } else if staged {
        blob(repo, delta.new_file())?
    } else {
        disk(root, path)?
    };
    let validate = |text: &str| editor::document::validate_text(text).map_err(|_| "binary");
    validate(std::str::from_utf8(&before).map_err(|_| "encoding")?)?;
    let new_text = std::str::from_utf8(&after).map_err(|_| "encoding")?;
    validate(new_text)?;
    // A line number in the index is not necessarily a disk line number.
    let current = !deleted && (!staged || disk(root, path).is_ok_and(|d| d == after));
    let base = current.then(|| editor::digest(new_text));
    let mut comparison = compare_buffers(&before, &after, base)?;
    // Only the selected Git file needs parser context outside patch hunks.
    // Reuse the exact validated buffers, including the index when disk differs.
    if !comparison.lines.is_empty() {
        comparison.sources = Some([
            String::from_utf8(before).map_err(|_| "encoding")?,
            String::from_utf8(after).map_err(|_| "encoding")?,
        ]);
    }
    Ok(comparison)
}

fn compare_buffers(before: &[u8], after: &[u8], base: Option<String>) -> ReadResult<Comparison> {
    let patch = Patch::from_buffers(
        before,
        None,
        after,
        None,
        Some(git2::DiffOptions::new().force_text(true)),
    )
    .map_err(|_| "unreadable")?;
    let mut lines = Vec::new();
    for h in 0..patch.num_hunks() {
        let (_, count) = patch.hunk(h).map_err(|_| "unreadable")?;
        if lines.len() + count > MAX_LINES {
            return Err("large");
        }
        for i in 0..count {
            let l = patch.line_in_hunk(h, i).map_err(|_| "unreadable")?;
            if !matches!(l.origin(), '+' | '-' | ' ') {
                continue;
            }
            let raw = std::str::from_utf8(l.content()).map_err(|_| "encoding")?;
            let (text, ending) = if let Some(t) = raw.strip_suffix("\r\n") {
                (t, "CRLF")
            } else if let Some(t) = raw.strip_suffix('\n') {
                (t, "LF")
            } else {
                (raw, "none")
            };
            lines.push(Line {
                old: l.old_lineno(),
                new: l.new_lineno(),
                text: text.into(),
                ending,
            });
        }
    }
    Ok(Comparison {
        lines,
        base,
        sources: None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    fn git(root: &Path, args: &[&str]) -> String {
        let out = Command::new("/usr/bin/git")
            .current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root.parent().unwrap())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "--no-optional-locks",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=qa@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn separate_versions_and_project_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let root = base.join("a/api");
        let b = base.join("b/api");
        let sub = root.join("src");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&b).unwrap();
        assert!(review(&b, None).unwrap().is_none());
        git(&b, &["init", "-q"]);
        git(&root, &["init", "-q"]);
        let name = "config 한글.ts";
        let file = sub.join(name);
        fs::write(&file, "A\n").unwrap();
        fs::write(sub.join("old"), "rename\n").unwrap();
        fs::write(root.join(".gitignore"), "ignored\n").unwrap();
        git(&root, &["add", "."]);
        assert_eq!(review(&root, None).unwrap().unwrap().entries.len(), 3);
        git(&root, &["commit", "-qm", "base"]);
        let work = base.join("linked");
        git(
            &root,
            &["worktree", "add", "-q", "--detach", work.to_str().unwrap()],
        );
        fs::write(work.join("new"), "linked").unwrap();
        assert_eq!(review(&work, None).unwrap().unwrap().entries.len(), 1);
        fs::write(&file, "B\n").unwrap();
        git(&sub, &["mv", "old", "renamed"]);
        git(&sub, &["add", name]);
        fs::write(&file, "A\n").unwrap();
        fs::write(sub.join("-untracked #"), "new\n").unwrap();
        fs::write(sub.join("ignored"), "hidden").unwrap();
        fs::write(root.join("outside"), "other").unwrap();
        let status = git(
            &sub,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--",
                ".",
            ],
        );
        assert!(
            status.contains("1 MM ")
                && status.contains("2 R. ")
                && status.contains("? src/-untracked #")
        );
        let index = fs::read(root.join(".git/index")).unwrap();
        let entries = review(&sub, None).unwrap().unwrap().entries;
        assert_eq!(entries.len(), 4, "{entries:?}");
        assert!(
            entries
                .iter()
                .any(|e| e.path == "renamed" && e.previous.as_deref() == Some("old"))
        );
        assert!(
            entries
                .iter()
                .any(|e| e.path == "-untracked #" && e.status == "untracked")
        );
        for staged in [true, false] {
            let key = Key {
                path: name.into(),
                staged,
            };
            let cmp = review(&sub, Some(&key))
                .unwrap()
                .unwrap()
                .comparison
                .unwrap()
                .unwrap();
            let lines: Vec<_> = cmp.lines.iter().map(|l| l.text.as_str()).collect();
            assert_eq!(lines, if staged { ["A", "B"] } else { ["B", "A"] });
            assert_eq!(cmp.base.is_some(), !staged);
            let [old, new] = cmp.sources.unwrap();
            assert_eq!(old, if staged { "A\n" } else { "B\n" });
            assert_eq!(new, if staged { "B\n" } else { "A\n" });
            let args = if staged {
                vec![
                    "diff",
                    "--cached",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--",
                    ".",
                ]
            } else {
                vec!["diff", "--no-ext-diff", "--no-textconv", "--", "."]
            };
            assert!(git(&sub, &args).contains(if staged { "-A\n+B" } else { "-B\n+A" }));
        }
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read_to_string(&file).unwrap(), "A\n");
        assert_eq!(
            git(
                &sub,
                &[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--untracked-files=all",
                    "--",
                    "."
                ]
            ),
            status
        );
        assert!(review(&b, None).unwrap().unwrap().entries.is_empty());
    }

    #[test]
    fn partial_project_text_limits_and_read_only_status() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        let sub = root.join("app");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("delete"), "old\n").unwrap();
        fs::write(sub.join("old"), "move\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "initial"]);
        git(&root, &["mv", "app/old", "private"]);
        fs::remove_file(sub.join("delete")).unwrap();
        fs::write(sub.join("한글.txt"), "한글\r\nend").unwrap();
        fs::write(sub.join("binary"), [0, 1, 2]).unwrap();
        fs::write(sub.join("encoding"), [255]).unwrap();
        fs::File::create(sub.join("large"))
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        std::os::unix::fs::symlink(root.join("private"), sub.join("link")).unwrap();
        git(&root, &["config", "diff.external", "touch external-ran"]);
        fs::write(root.join("app-sibling"), "not visible").unwrap();
        let changes = review(&sub, None).unwrap().unwrap().entries;
        assert!(
            changes
                .iter()
                .any(|e| e.path == "old" && e.status == "deleted" && e.previous.is_none()),
            "{changes:?}"
        );
        assert!(
            !changes
                .iter()
                .any(|e| e.path.contains("private") || e.path.contains("sibling"))
        );
        let read = |name: &str| {
            review(
                &sub,
                Some(&Key {
                    staged: false,
                    path: name.into(),
                }),
            )
            .unwrap()
            .unwrap()
            .comparison
            .unwrap()
        };
        let removed = read("delete").unwrap();
        assert_eq!(removed.lines[0].text, "old");
        assert_eq!(removed.lines[0].new, None);
        assert!(!sub.join("delete").exists());
        let added = read("한글.txt").unwrap();
        assert_eq!(added.lines[0].ending, "CRLF");
        assert_eq!(added.lines[1].ending, "none");
        assert_eq!(added.lines[1].new, Some(2));
        for (name, reason) in [
            ("binary", "binary"),
            ("encoding", "encoding"),
            ("large", "large"),
            ("link", "unreadable"),
        ] {
            assert_eq!(read(name).err(), Some(reason), "{name}");
        }
        assert!(!root.join("external-ran").exists());
        assert!(!sub.join("external-ran").exists());
    }

    #[test]
    fn unresolved_merge_and_broken_index_are_not_clean() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        for text in ["base", "ours", "theirs"] {
            fs::write(root.join("file"), text).unwrap();
            git(&root, &["add", "file"]);
            git(&root, &["commit", "-qm", text]);
        }
        git(&root, &["read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1"]);
        let result = review(
            &root,
            Some(&Key {
                path: "file".into(),
                staged: false,
            }),
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.entries.len(), 1, "{:?}", result.entries);
        assert_eq!(result.entries[0].status, "conflict");
        assert_eq!(result.comparison.unwrap().err(), Some("conflict"));
        fs::write(root.join(".git/index"), "broken").unwrap();
        assert!(review(&root, None).is_err());
    }
}
