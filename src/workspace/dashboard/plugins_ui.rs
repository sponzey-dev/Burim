use super::{Choice, Dashboard, Picker, Prompt, Purpose, Workspace};
use crate::plugins::{Plugins, registry::Result};
use std::path::Path;

pub(super) enum Action {
    Register,
    Detail(String),
    Toggle(String, bool),
    Remove(String, bool),
    Info(String),
}
impl Dashboard {
    pub(super) fn refresh_plugins(&mut self) -> Result<()> {
        match self.plugins.as_mut() {
            Some(plugins) => plugins.refresh(self.profile)?,
            None => self.plugins = Some(Plugins::open()?),
        }
        Ok(())
    }
    pub(super) fn plugin_list(&mut self) -> Result<()> {
        self.refresh_plugins()?;
        let plugins = self.plugins.as_ref().unwrap();
        let mut items = vec![];
        for entry in &plugins.registry.entries {
            let manifest = &entry.manifest;
            let state = if entry.enabled(self.profile) {
                "On"
            } else {
                "Off"
            };
            let mut label = format!("{} · {state}", manifest.name);
            if let Err(err) = manifest.compatible() {
                label.push_str(&format!(" · {err}"))
            }
            items.push((label, Choice::Plugin(Action::Detail(manifest.id.clone()))));
        }
        items.push((
            "Register local package".into(),
            Choice::Plugin(Action::Register),
        ));
        self.picker = Some(Picker {
            title: format!("Plugins · {}", self.profile.label()),
            items,
            selected: 0,
        });
        Ok(())
    }
    pub(super) fn register_plugin(&mut self, folder: &str) -> Result<()> {
        let plugins = self.plugins.as_mut().ok_or("Open Plugins first")?;
        plugins.registry.register(Path::new(folder))?;
        self.notice = format!("Registered · {folder}");
        Ok(())
    }
    pub(super) fn plugin_action(&mut self, action: Action) -> Result<()> {
        let plugins = self.plugins.as_mut().ok_or("Open Plugins first")?;
        match action {
            Action::Register => {
                self.prompt = Some(Prompt {
                    purpose: Purpose::PluginFolder,
                    value: String::new(),
                })
            }
            Action::Detail(id) => {
                let entry = plugins.registry.find(&id)?;
                let manifest = &entry.manifest;
                let verb = if entry.enabled(self.profile) {
                    "Disable"
                } else {
                    "Enable"
                };
                let mut items = vec![
                    (
                        verb.into(),
                        Choice::Plugin(Action::Toggle(id.clone(), !entry.enabled(self.profile))),
                    ),
                    (
                        "Remove".into(),
                        Choice::Plugin(Action::Remove(id.clone(), false)),
                    ),
                ];
                for info in [
                    format!("ID · {id}"),
                    "Runs as current user".to_owned(),
                    format!(
                        "Executable · {}",
                        entry.root.join(&manifest.executable).display()
                    ),
                ] {
                    items.push((info.clone(), Choice::Plugin(Action::Info(info))))
                }
                if let Some(reason) = plugins
                    .error(&id)
                    .map(str::to_owned)
                    .or_else(|| manifest.compatible().err().map(|e| e.to_string()))
                {
                    items.push((reason.clone(), Choice::Plugin(Action::Info(reason))))
                }
                self.picker = Some(Picker {
                    title: format!("{} · {}", manifest.name, manifest.description),
                    items,
                    selected: 0,
                })
            }
            Action::Toggle(id, value) => {
                plugins.change(&id, self.profile, Some(value))?;
                self.notice = format!("{} · {id}", if value { "Enabled" } else { "Disabled" })
            }
            Action::Remove(id, false) => {
                self.picker = Some(Picker {
                    title: format!("Remove registration from both profiles · {id}?"),
                    selected: 0,
                    items: vec![
                        (
                            "Cancel".into(),
                            Choice::Plugin(Action::Info("Cancelled".into())),
                        ),
                        (
                            "Remove registration".into(),
                            Choice::Plugin(Action::Remove(id, true)),
                        ),
                    ],
                })
            }
            Action::Remove(id, true) => {
                plugins.change(&id, self.profile, None)?;
                self.notice = format!("Removed · {id}")
            }
            Action::Info(info) => self.notice = info,
        }
        Ok(())
    }
    pub(super) fn tick_plugins(&mut self, w: &Workspace) -> bool {
        let Some(plugins) = self.plugins.as_mut() else {
            return false;
        };
        if !plugins
            .registry
            .entries
            .iter()
            .any(|entry| entry.enabled(self.profile))
        {
            return false;
        }
        let pending: Vec<_> = w
            .alerts
            .iter()
            .enumerate()
            .filter(|(_, a)| a.pending)
            .map(|(id, a)| {
                (
                    id,
                    w.folders[w.sessions[a.session].folder].as_path(),
                    a.request.kind,
                )
            })
            .collect();
        plugins.tick(self.profile, &pending)
    }
}
