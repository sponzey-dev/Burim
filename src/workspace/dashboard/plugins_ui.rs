use super::{Choice, Dashboard, Picker, Prompt, Purpose, Workspace};
use crate::i18n::{Message, Text};
use crate::plugins::Plugins;
use std::path::Path;

pub(super) enum Action {
    Register,
    Detail(String),
    Toggle(String, bool),
    Remove(String, bool),
    Info(Text),
}
impl Dashboard {
    pub(super) fn refresh_plugins(&mut self) -> Result<(), Text> {
        match self.plugins.as_mut() {
            Some(plugins) => plugins.refresh(self.profile)?,
            None => self.plugins = Some(Plugins::open()?),
        }
        Ok(())
    }
    pub(super) fn plugin_list(&mut self) -> Result<(), Text> {
        self.refresh_plugins()?;
        let plugins = self.plugins.as_ref().unwrap();
        let mut items = vec![];
        for entry in &plugins.registry.entries {
            let manifest = &entry.manifest;
            let state = if entry.enabled(self.profile) {
                "tui.plugin_on"
            } else {
                "tui.plugin_off"
            };
            let label = match manifest.compatible() {
                Ok(()) => Message::new("tui.plugin_row"),
                Err(err) => Message::new("tui.plugin_row_problem").with_text("detail", err.into()),
            };
            let label = label
                .with("name", &manifest.name)
                .with_message("state", state);
            items.push((
                label.into(),
                Choice::Plugin(Action::Detail(manifest.id.clone())),
            ));
        }
        items.push((
            Message::new("tui.plugin_register").into(),
            Choice::Plugin(Action::Register),
        ));
        self.picker = Some(Picker {
            pending_requests: false,
            title: Message::new("tui.plugins")
                .with_message(
                    "profile",
                    if self.profile == crate::skills::profiles::Profile::Work {
                        "ui.work"
                    } else {
                        "ui.personal"
                    },
                )
                .into(),
            items,
            selected: 0,
        });
        Ok(())
    }
    pub(super) fn register_plugin(&mut self, folder: &str) -> Result<(), Text> {
        let plugins = self
            .plugins
            .as_mut()
            .ok_or(Message::new("plugins.open_first"))?;
        plugins.registry.register(Path::new(folder))?;
        self.notice = Message::new("tui.plugin_registered")
            .with("target", folder)
            .into();
        Ok(())
    }
    pub(super) fn plugin_action(&mut self, action: Action) -> Result<(), Text> {
        let plugins = self
            .plugins
            .as_mut()
            .ok_or(Message::new("plugins.open_first"))?;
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
                    "ui.disable"
                } else {
                    "ui.enable"
                };
                let mut items = vec![
                    (
                        Message::new(verb).into(),
                        Choice::Plugin(Action::Toggle(id.clone(), !entry.enabled(self.profile))),
                    ),
                    (
                        Message::new("ui.remove").into(),
                        Choice::Plugin(Action::Remove(id.clone(), false)),
                    ),
                ];
                for info in [
                    Text::from(format!("ID · {id}")),
                    Message::new("tui.plugin_account").into(),
                    Message::new("tui.plugin_executable")
                        .with(
                            "path",
                            entry.root.join(&manifest.executable).display().to_string(),
                        )
                        .into(),
                ] {
                    items.push((info.clone(), Choice::Plugin(Action::Info(info))))
                }
                if let Some(reason) = plugins
                    .error(&id)
                    .cloned()
                    .or_else(|| manifest.compatible().err().map(Text::from))
                {
                    items.push((reason.clone(), Choice::Plugin(Action::Info(reason))))
                }
                self.picker = Some(Picker {
                    pending_requests: false,
                    title: format!("{} · {}", manifest.name, manifest.description).into(),
                    items,
                    selected: 0,
                })
            }
            Action::Toggle(id, value) => {
                plugins.change(&id, self.profile, Some(value))?;
                self.notice = Message::new(if value {
                    "tui.plugin_enabled"
                } else {
                    "tui.plugin_disabled"
                })
                .with("target", id)
                .into()
            }
            Action::Remove(id, false) => {
                self.picker = Some(Picker {
                    pending_requests: false,
                    title: Message::new("tui.plugin_remove_question")
                        .with("target", &id)
                        .into(),
                    selected: 0,
                    items: vec![
                        (
                            Message::new("ui.cancel").into(),
                            Choice::Plugin(Action::Info(
                                Message::new("tui.plugin_cancelled").into(),
                            )),
                        ),
                        (
                            Message::new("ui.remove_registration").into(),
                            Choice::Plugin(Action::Remove(id, true)),
                        ),
                    ],
                })
            }
            Action::Remove(id, true) => {
                plugins.change(&id, self.profile, None)?;
                self.notice = Message::new("tui.plugin_removed").with("target", id).into()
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
