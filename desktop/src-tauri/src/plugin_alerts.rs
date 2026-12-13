use super::{Desktop, Workspaces, message};
use crate::i18n::{Message, Text};
use crate::{
    plugins::{
        Plugins,
        registry::{Entry, Registration},
    },
    skills::profiles::Profile,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};

const CHANGED: &str = "plugin-activity-changed";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(super) struct RequestKey {
    pub(super) workspace: u32,
    pub(super) session: u32,
    pub(super) request: u64,
}

#[derive(Default)]
struct AlertIds {
    active: BTreeMap<RequestKey, usize>,
    next: usize,
}

impl AlertIds {
    fn update(&mut self, requests: &[RequestKey]) -> bool {
        let keys = requests.iter().copied().collect::<BTreeSet<_>>();
        let before = self.active.len();
        self.active.retain(|key, _| keys.contains(key));
        let mut changed = before != self.active.len();
        for key in keys {
            self.active.entry(key).or_insert_with(|| {
                let id = self.next;
                self.next += 1;
                changed = true;
                id
            });
        }
        changed
    }
}

#[derive(Default)]
pub(super) struct PluginAlerts {
    profile: Option<Profile>,
    registry: Option<Result<Plugins, Text>>,
    ids: AlertIds,
}

#[derive(Serialize)]
pub(super) struct Activity {
    profile: &'static str,
    revision: u32,
    plugins: Vec<PluginRow>,
    titles: Vec<AlertTitle>,
    error: Option<Text>,
}

#[derive(Serialize)]
struct PluginRow {
    entry: Entry,
    enabled: bool,
    error: Option<Text>,
}

#[derive(Serialize)]
struct AlertTitle {
    #[serde(flatten)]
    key: RequestKey,
    prefix: String,
}

struct Pending<'a> {
    key: RequestKey,
    path: &'a Path,
    kind: &'static str,
}

impl PluginAlerts {
    pub(super) fn profile_changed(&mut self) {
        self.profile = None;
        self.registry = None;
    }

    fn select(&mut self, profile: Profile) -> bool {
        if self.profile == Some(profile) {
            return false;
        }
        self.profile = Some(profile);
        // Each profile starts with a fresh execution cache.
        self.registry = Some(Plugins::open().map_err(|detail| {
            Message::new("error.plugin_list")
                .with_text("detail", detail.into())
                .into()
        }));
        true
    }

    fn refresh(&mut self, profile: Profile) {
        if !self.select(profile) {
            match &mut self.registry {
                Some(Ok(plugins)) => {
                    if let Err(error) = plugins.refresh(profile) {
                        self.registry = Some(Err(Message::new("error.plugin_list")
                            .with_text("detail", error.into())
                            .into()));
                    }
                }
                _ => {
                    self.registry = Some(Plugins::open().map_err(|detail| {
                        Message::new("error.plugin_list")
                            .with_text("detail", detail.into())
                            .into()
                    }))
                }
            }
        }
    }

    fn change(&mut self, profile: Profile, id: &str, enabled: bool) -> Result<(), Text> {
        self.plugins(profile)?
            .change(id, profile, Some(enabled))
            .map_err(|detail| {
                Message::new("error.plugin_change")
                    .with_text("detail", detail.into())
                    .into()
            })
    }

    fn plugins(&mut self, profile: Profile) -> Result<&mut Plugins, Text> {
        self.select(profile);
        self.registry
            .as_mut()
            .unwrap()
            .as_mut()
            .map_err(|error| error.clone())
    }

    fn unregister(&mut self, profile: Profile, selected: &Entry) -> Result<(), Text> {
        let plugins = self.plugins(profile)?;
        let id = &selected.manifest.id;
        let current = plugins.registry.find(id)?;
        if current != selected {
            return Err(Message::new("error.plugin_registration_changed").into());
        }
        plugins.change(id, profile, None).map_err(|detail| {
            Message::new("error.plugin_unregister")
                .with_text("detail", detail.into())
                .into()
        })
    }

    fn tick(&mut self, profile: Profile, pending: &[Pending<'_>]) -> bool {
        let switched = self.select(profile);
        let keys = pending
            .iter()
            .map(|request| request.key)
            .collect::<Vec<_>>();
        let requests_changed = self.ids.update(&keys);
        let inputs = pending
            .iter()
            .map(|pending| (self.ids.active[&pending.key], pending.path, pending.kind))
            .collect::<Vec<_>>();
        let results_changed = self
            .registry
            .as_mut()
            .and_then(|value| value.as_mut().ok())
            .is_some_and(|plugins| plugins.tick(profile, &inputs));
        switched || requests_changed || results_changed
    }

    fn activity(&self, profile: Profile, revision: u32, pending: &[Pending<'_>]) -> Activity {
        let mut activity = Activity {
            profile: profile.label(),
            revision,
            plugins: Vec::new(),
            titles: Vec::new(),
            error: None,
        };
        match self.registry.as_ref() {
            Some(Ok(plugins)) => {
                activity.plugins = plugins
                    .registry
                    .entries
                    .iter()
                    .map(|entry| {
                        let id = &entry.manifest.id;
                        PluginRow {
                            entry: entry.clone(),
                            enabled: entry.enabled(profile),
                            error: plugins
                                .error(id)
                                .map(|detail| {
                                    Message::new("error.plugin_run")
                                        .with_text("detail", detail.clone())
                                        .into()
                                })
                                .or_else(|| {
                                    entry.manifest.compatible().err().map(|detail| {
                                        Message::new("error.plugin_incompatible")
                                            .with_text("detail", detail.into())
                                            .into()
                                    })
                                }),
                        }
                    })
                    .collect();
                activity.titles = pending
                    .iter()
                    .filter_map(|request| {
                        let id = *self.ids.active.get(&request.key)?;
                        let prefix = plugins.prefix(id);
                        (!prefix.is_empty()).then_some(AlertTitle {
                            key: request.key,
                            prefix,
                        })
                    })
                    .collect();
            }
            Some(Err(error)) => activity.error = Some(error.clone()),
            None => {}
        }
        activity
    }
}

#[tauri::command]
pub(super) fn register_plugin(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    path: PathBuf,
) -> Result<bool, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let profile = workspaces.profile()?;
    let registration = workspaces
        .plugin_alerts
        .plugins(profile)?
        .registry
        .register(&path)
        .map_err(|detail| {
            Message::new("error.plugin_register").with_text("detail", detail.into())
        })?;
    drop(workspaces);
    let _ = app.emit(CHANGED, ());
    Ok(registration == Registration::Added)
}

#[tauri::command]
pub(super) fn unregister_plugin(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    selected: Entry,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let profile = workspaces.profile()?;
    let result = workspaces.plugin_alerts.unregister(profile, &selected);
    if result.is_err() {
        workspaces.plugin_alerts.refresh(profile);
    }
    drop(workspaces);
    let _ = app.emit(CHANGED, ());
    result
}

fn pending(workspaces: &Workspaces) -> Vec<Pending<'_>> {
    workspace_requests(&workspaces.folders)
}

fn workspace_requests(folders: &BTreeMap<u32, super::Workspace>) -> Vec<Pending<'_>> {
    folders
        .iter()
        .flat_map(|(&workspace, folder)| {
            let Some(codex) = &folder.codex else {
                return Vec::new();
            };
            let (session, requests) = codex.pending();
            requests
                .into_iter()
                .map(|request| Pending {
                    key: RequestKey {
                        workspace,
                        session,
                        request: request.key,
                    },
                    path: folder.path.as_path(),
                    kind: request.kind,
                })
                .collect()
        })
        .collect()
}

#[tauri::command]
pub(super) fn plugin_activity(desktop: State<'_, Desktop>) -> Result<Activity, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let profile = workspaces.profile()?;
    workspaces.plugin_alerts.select(profile);
    Ok(workspaces.plugin_alerts.activity(
        profile,
        workspaces.skill_repository_revision,
        &pending(&workspaces),
    ))
}

#[tauri::command]
pub(super) fn refresh_plugins(app: AppHandle, desktop: State<'_, Desktop>) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let profile = workspaces.profile()?;
    workspaces.plugin_alerts.refresh(profile);
    drop(workspaces);
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub(super) fn set_plugin_enabled(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    id: String,
    revision: u32,
    enabled: bool,
) -> Result<(), Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    if revision != workspaces.skill_repository_revision {
        return Err(Message::new("error.plugin_profile_changed").into());
    }
    let profile = workspaces.profile()?;
    workspaces.plugin_alerts.change(profile, &id, enabled)?;
    drop(workspaces);
    let _ = app.emit(CHANGED, ());
    Ok(())
}

pub(super) fn observe(app: AppHandle) -> Sender<()> {
    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let desktop = app.state::<Desktop>();
            let Ok(mut workspaces) = desktop.workspaces.lock() else {
                break;
            };
            let changed = workspaces.profile().ok().is_some_and(|profile| {
                let Workspaces {
                    folders,
                    plugin_alerts,
                    ..
                } = &mut *workspaces;
                plugin_alerts.tick(profile, &workspace_requests(folders))
            });
            drop(workspaces);
            if changed {
                let _ = app.emit(CHANGED, ());
            }
            if stopped.recv_timeout(Duration::from_millis(100))
                != Err(mpsc::RecvTimeoutError::Timeout)
            {
                break;
            }
        }
    });
    stop
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::registry::{Manifest, Registry};
    use std::{fs, os::unix::fs::PermissionsExt, time::Instant};

    fn register_tags(registry: &mut Registry, root: &Path) {
        fs::create_dir(root).unwrap();
        let program = root.join("tag");
        fs::write(
            &program,
            "#!/bin/sh\nprintf '%s\\n' '{\"prefix\":\"[TAG]\"}'\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            root.join("plugin.json"),
            serde_json::to_vec(&Manifest {
                id: "tags".into(),
                name: "Tags".into(),
                description: "Test tag".into(),
                version: 1,
                hook: "alert-title".into(),
                executable: "tag".into(),
            })
            .unwrap(),
        )
        .unwrap();
        registry.register(root).unwrap();
        registry.change("tags", Profile::Work, Some(true)).unwrap();
    }

    #[test]
    fn removing_registration_clears_titles_and_preserves_both_request_keys() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plugins.json");
        let root = temp.path().join("original");
        let mut registry = Registry::open_at(path.clone()).unwrap();
        register_tags(&mut registry, &root);
        let selected = registry.find("tags").unwrap().clone();
        let mut alerts = PluginAlerts {
            profile: Some(Profile::Work),
            registry: Some(Ok(Plugins::with_registry(registry))),
            ..PluginAlerts::default()
        };
        let request_a = RequestKey {
            workspace: 1,
            session: 1,
            request: 7,
        };
        let request_b = RequestKey {
            workspace: 2,
            session: 2,
            request: 7,
        };
        let pending = [
            Pending {
                key: request_a,
                path: temp.path(),
                kind: "question",
            },
            Pending {
                key: request_b,
                path: temp.path(),
                kind: "approval",
            },
        ];
        let wait = Instant::now();
        loop {
            alerts.tick(Profile::Work, &pending);
            if alerts.activity(Profile::Work, 0, &pending).titles.len() == 2 {
                break;
            }
            assert!(wait.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(10));
        }
        let ids = alerts.ids.active.clone();
        let mut other = Registry::open_at(path.clone()).unwrap();
        other.change("tags", Profile::Personal, Some(true)).unwrap();
        assert!(
            alerts
                .unregister(Profile::Work, &selected)
                .unwrap_err()
                .to_string()
                .contains("settings changed")
        );
        assert_eq!(alerts.activity(Profile::Work, 0, &pending).titles.len(), 2);
        assert!(
            Registry::open_at(path.clone())
                .unwrap()
                .find("tags")
                .unwrap()
                .enabled(Profile::Personal)
        );
        alerts.plugins(Profile::Work).unwrap().registry = other;
        let saved = Registry::open_at(path.clone())
            .unwrap()
            .find("tags")
            .unwrap()
            .clone();
        assert!(alerts.activity(Profile::Work, 0, &pending).titles.len() == 2);
        alerts.unregister(Profile::Work, &saved).unwrap();
        alerts.tick(Profile::Work, &pending);
        let activity = alerts.activity(Profile::Work, 0, &pending);
        assert!(activity.plugins.is_empty());
        assert!(activity.titles.is_empty());
        assert_eq!(alerts.ids.active, ids);
        let mut other = Registry::open_at(path).unwrap();
        assert!(other.entries.is_empty());
        assert!(root.join("tag").is_file());
        register_tags(&mut other, &temp.path().join("replacement"));
        alerts.plugins(Profile::Work).unwrap().registry = other;
        assert!(
            alerts
                .unregister(Profile::Work, &selected)
                .unwrap_err()
                .to_string()
                .contains("Registration changed")
        );
        assert_eq!(alerts.activity(Profile::Work, 0, &pending).plugins.len(), 1);
    }

    #[test]
    fn identical_request_numbers_keep_distinct_ids_until_the_request_ends() {
        let a = RequestKey {
            workspace: 1,
            session: 1,
            request: 7,
        };
        let b = RequestKey {
            workspace: 2,
            session: 2,
            request: 7,
        };
        let mut ids = AlertIds::default();
        ids.update(&[a, b]);
        let first = ids.active[&a];
        let second = ids.active[&b];
        assert_ne!(first, second);
        ids.update(&[b, a]);
        assert_eq!(ids.active[&a], first);
        assert_eq!(ids.active[&b], second);
        ids.update(&[a]);
        assert!(!ids.active.contains_key(&b));
        let restarted = RequestKey { session: 3, ..b };
        ids.update(&[a, restarted]);
        assert_eq!(ids.active[&a], first);
        assert_ne!(ids.active[&restarted], second);
    }
}
