//! Saved arrangements refer to tabs. They cannot restore content or launch a shell.
use crate::{
    Desktop, Repository, Text, Workspaces, agent_launch::Agent, i18n::Message, message,
    skills::profiles::Profile, workspace_session::session_lock,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

#[derive(Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Tab {
    File {
        path: PathBuf,
        target: PathBuf,
    },
    Chat {
        agent: Agent,
        cwd: PathBuf,
        id: String,
    },
    Temporary {
        token: String,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Layout {
    Split {
        axis: String,
        ratio: f64,
        first: Box<Layout>,
        second: Box<Layout>,
    },
    Pane {
        items: Vec<Tab>,
        active: Option<usize>,
        focused: bool,
    },
}
fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|v| matches!(v, Component::Normal(_)))
}
impl Layout {
    fn valid(&self) -> bool {
        fn check<'a>(node: &'a Layout, seen: &mut HashSet<&'a Tab>, focus: &mut bool) -> bool {
            match node {
                Layout::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => {
                    matches!(axis.as_str(), "x" | "y")
                        && *ratio > 0.
                        && *ratio < 1.
                        && check(first, seen, focus)
                        && check(second, seen, focus)
                }
                Layout::Pane {
                    items,
                    active,
                    focused,
                } => {
                    if (*focused && *focus) || !active.map_or(items.is_empty(), |i| i < items.len())
                    {
                        return false;
                    }
                    *focus |= *focused;
                    items.iter().all(|item| {
                        seen.insert(item)
                            && match item {
                                Tab::File { path, target } => relative(path) && relative(target),
                                Tab::Chat { cwd, id, .. } => {
                                    (cwd.as_os_str().is_empty() || relative(cwd)) && !id.is_empty()
                                }
                                Tab::Temporary { token } => !token.is_empty(),
                            }
                    })
                }
            }
        }
        let mut focus = false;
        let mut seen = HashSet::new();
        check(self, &mut seen, &mut focus) && focus && !seen.is_empty()
    }
}
type List = BTreeMap<String, Layout>;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    revision: u64,
    projects: BTreeMap<PathBuf, List>,
}
#[derive(Deserialize)]
pub(super) struct Change {
    name: String,
    layout: Option<Layout>,
}
fn location(home: &Path, profile: Profile) -> PathBuf {
    home.join("Library/Application Support/Burim")
        .join(format!("layouts-{}.json", profile.label()))
}
fn invalid() -> Text {
    Message::new("preset.invalid").into()
}
fn stale() -> Text {
    Message::new("preset.stale").into()
}
fn disk(_: io::Error) -> Text {
    Message::new("preset.disk").into()
}

fn update(
    path: &Path,
    root: &Path,
    expected: Option<u64>,
    change: Option<Change>,
) -> Result<(u64, List), Text> {
    // Serialize read/modify/replace with other windows, separately from session saves.
    let _lock = change
        .as_ref()
        .map(|_| session_lock(path))
        .transpose()
        .map_err(disk)?;
    let mut store: Store = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| invalid())?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Store {
            version: 1,
            revision: 0,
            projects: BTreeMap::new(),
        },
        Err(e) => return Err(disk(e)),
    };
    if store.version != 1
        || store
            .projects
            .values()
            .any(|list| list.iter().any(|(n, t)| n.trim().is_empty() || !t.valid()))
    {
        return Err(invalid());
    }
    if expected.is_some_and(|rev| rev != store.revision) || (change.is_some() && expected.is_none())
    {
        return Err(stale());
    }
    if let Some(change) = change {
        let name = change.name.trim();
        if name.is_empty() {
            return Err(invalid());
        }
        let list = store.projects.entry(root.into()).or_default();
        match change.layout {
            Some(tree) if tree.valid() => {
                list.insert(name.into(), tree);
            }
            Some(_) => return Err(invalid()),
            None => {
                list.remove(name).ok_or_else(stale)?;
                if list.is_empty() {
                    store.projects.remove(root);
                }
            }
        }
        store.revision = store.revision.checked_add(1).ok_or_else(invalid)?;
        let mut next = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(disk)?;
        let bytes = serde_json::to_vec(&store).map_err(|_| invalid())?;
        // Never commit a tree deeper than the reader supports.
        serde_json::from_slice::<Store>(&bytes).map_err(|_| invalid())?;
        next.write_all(&bytes).map_err(disk)?;
        next.as_file().sync_all().map_err(disk)?;
        next.persist(path).map_err(|e| disk(e.error))?;
    }
    Ok((
        store.revision,
        store.projects.remove(root).unwrap_or_default(),
    ))
}

#[derive(Serialize, Deserialize)]
pub(super) struct Stamp {
    profile: Profile,
    generation: u32,
    revision: u64,
}
#[derive(Serialize)]
pub(super) struct Catalog {
    stamp: Stamp,
    layouts: List,
    chats: BTreeMap<u32, Tab>,
    files: BTreeMap<PathBuf, PathBuf>,
}

// A saved sidebar label may outlive the foreground process or a conversation switch.
fn confirmed_chat(
    shell: &crate::Shell,
    terminal: u32,
    runtime: Option<&crate::agent_launch::Runtime>,
    root: &Path,
    projects: &[PathBuf],
) -> Option<Tab> {
    let observed = shell.agent.as_ref()?;
    let (agent, cwd, id) = observed.conversation.as_ref()?;
    let (now, _) = shell.save_observation(terminal, observed.pid, *agent, runtime, root);
    if now != observed.conversation || !crate::conversation_recovery::belongs(root, cwd, projects) {
        return None;
    }
    Some(Tab::Chat {
        agent: *agent,
        cwd: cwd.strip_prefix(root).ok()?.into(),
        id: id.clone(),
    })
}

#[cfg(test)]
pub(super) fn confirmed_id(
    shell: &crate::Shell,
    runtime: &crate::agent_launch::Runtime,
    root: &Path,
) -> Option<String> {
    match confirmed_chat(shell, 1, Some(runtime), root, &[])? {
        Tab::Chat { id, .. } => Some(id),
        _ => None,
    }
}

fn catalog(
    desktop: &Desktop,
    spaces: &Workspaces,
    home: &Path,
    id: u32,
    expected: Option<Stamp>,
    change: Option<Change>,
    paths: Vec<PathBuf>,
) -> Result<Catalog, Text> {
    let profile = spaces.profile()?;
    let generation = spaces.skill_repository_revision;
    if expected
        .as_ref()
        .is_some_and(|s| s.profile != profile || s.generation != generation)
    {
        return Err(stale());
    }
    let workspace = spaces.folders.get(&id).ok_or_else(stale)?;
    let root = &workspace.path;
    let mut chats = BTreeMap::new();
    let mut files = BTreeMap::new();
    // Resolve only currently open files supplied by the view, never paths from disk presets.
    for path in paths {
        if relative(&path)
            && let Ok(target) = root.join(&path).canonicalize()
            && target.is_file()
            && let Ok(target) = target.strip_prefix(root)
        {
            files.insert(path, target.to_owned());
        }
    }
    if change.is_none() && expected.is_some() {
        let runtime = desktop.agent_launch.lock().map_err(message)?;
        let projects = spaces
            .folders
            .values()
            .map(|w| w.path.clone())
            .collect::<Vec<_>>();
        for (&terminal, shell) in &workspace.shells {
            if let Some(tab) = confirmed_chat(shell, terminal, runtime.as_ref(), root, &projects) {
                chats.insert(terminal, tab);
            }
        }
    }
    let (revision, layouts) = update(
        &location(home, profile),
        root,
        expected.map(|s| s.revision),
        change,
    )?;
    Ok(Catalog {
        stamp: Stamp {
            profile,
            generation,
            revision,
        },
        layouts,
        chats,
        files,
    })
}
#[tauri::command]
pub(super) async fn layout_presets(
    window: tauri::Window,
    desktop: tauri::State<'_, Desktop>,
    id: u32,
    expected: Option<Stamp>,
    change: Option<Change>,
    paths: Vec<PathBuf>,
) -> Result<Catalog, Text> {
    if window.label() != "main" {
        return Err(invalid());
    }
    let home = Repository::skills_home()?;
    let spaces = desktop.workspaces.lock().map_err(message)?;
    catalog(&desktop, &spaces, &home, id, expected, change, paths)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn save(name: &str, ratio: f64) -> Change {
        serde_json::from_value(json!({"name":name, "layout":{
            "kind":"split","axis":"x","ratio":ratio,
            "first":{"kind":"pane","items":[{"kind":"file","path":"a","target":"a"}],"active":0,"focused":true},
            "second":{"kind":"pane","items":[],"active":null,"focused":false}
        }})).unwrap()
    }
    #[test]
    fn profile_switch_file_retarget_and_failed_write_do_not_replace_a_preset() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let root = home.join("api");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a"), "local").unwrap();
        fs::write(home.join("a"), "outside").unwrap();
        std::os::unix::fs::symlink(home.join("a"), root.join("outside")).unwrap();
        let desktop = Desktop::default();
        let mut spaces = desktop.workspaces.lock().unwrap();
        let id = spaces.register_path(root.clone()).unwrap().id;
        let read = |w: &Workspaces| {
            catalog(
                &desktop,
                w,
                &home,
                id,
                None,
                None,
                vec!["a".into(), "outside".into(), "../a".into()],
            )
            .unwrap()
        };
        let first = read(&spaces);
        assert_eq!(first.files.len(), 1);
        let saved = catalog(
            &desktop,
            &spaces,
            &home,
            id,
            Some(first.stamp),
            Some(save("test", 0.5)),
            vec![],
        )
        .unwrap();
        let path = location(&home, Profile::Personal);
        let bytes = fs::read(&path).unwrap();
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::create_dir(path.with_extension("lock")).unwrap();
        assert!(
            update(
                &path,
                &root,
                Some(saved.stamp.revision),
                Some(save("test", 0.8))
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        spaces.switch_profile(Profile::Work, |_| Ok(())).unwrap();
        assert!(read(&spaces).layouts.is_empty());
        assert!(
            catalog(
                &desktop,
                &spaces,
                &home,
                id,
                Some(saved.stamp),
                None,
                vec![]
            )
            .is_err()
        );
        let user = read(&spaces);
        catalog(
            &desktop,
            &spaces,
            &home,
            id,
            Some(user.stamp),
            Some(save("test", 0.8)),
            vec![],
        )
        .unwrap();
        assert_eq!(json!(read(&spaces).layouts["test"])["ratio"], 0.8);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn named_layouts_are_scoped_and_protect_the_last_save() {
        let temp = tempfile::tempdir().unwrap();
        let path = location(temp.path(), Profile::Personal);
        let a = temp.path().join("a/api");
        let b = temp.path().join("b/api");
        let session = path.with_file_name("workspace-session.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&session, b"prior").unwrap();
        let edit = |root: &Path, rev, ch| update(&path, root, Some(rev), Some(ch));
        edit(&a, 0, save(" 개발 ", 0.3)).unwrap();
        edit(&a, 1, save("검토", 0.4)).unwrap();
        edit(&b, 2, save("개발", 0.7)).unwrap();
        let normal = fs::read(&path).unwrap();
        assert!(edit(&a, 1, save("개발", 0.5)).is_err());
        assert!(edit(&a, 3, save(" ", 0.5)).is_err());
        assert!(edit(&a, 3, save("개발", 1.0)).is_err());
        assert_eq!(fs::read(&path).unwrap(), normal);
        let (_, list) = update(&path, &a, None, None).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(json!(list["개발"])["ratio"], 0.3);
        assert!(
            update(&location(temp.path(), Profile::Work), &a, None, None)
                .unwrap()
                .1
                .is_empty()
        );
        edit(&a, 3, save("개발", 0.5)).unwrap();
        edit(
            &a,
            4,
            Change {
                name: "검토".into(),
                layout: None,
            },
        )
        .unwrap();
        let (_, list) = update(&path, &a, None, None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(json!(list["개발"])["ratio"], 0.5);
        assert_eq!(
            json!(update(&path, &b, None, None).unwrap().1["개발"])["ratio"],
            0.7
        );
        for broken in ["{", r#"{"version":9,"revision":0,"projects":{}}"#] {
            fs::write(&path, broken).unwrap();
            assert!(edit(&a, 0, save("개발", 0.5)).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        }
        assert_eq!(fs::read(&session).unwrap(), b"prior");
    }
}
