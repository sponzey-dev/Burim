#[path = "plugins/process.rs"]
mod process;
#[path = "plugins/registry.rs"]
pub mod registry;
use crate::{i18n::Text, skills::profiles::Profile};
use process::Job;
use registry::{Registry, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

enum Outcome {
    Running(Job),
    Done(String),
}
pub struct Plugins {
    pub registry: Registry,
    runs: BTreeMap<(String, usize), Outcome>,
    errors: BTreeMap<String, Text>,
}
impl Plugins {
    pub fn open() -> Result<Self> {
        Ok(Self::with_registry(Registry::open()?))
    }

    pub(crate) fn with_registry(registry: Registry) -> Self {
        Self {
            registry,
            runs: BTreeMap::new(),
            errors: BTreeMap::new(),
        }
    }
    pub fn refresh(&mut self, profile: Profile) -> Result<()> {
        let next = Registry::open()?;
        let still_active = |id: &str| match (self.registry.find(id), next.find(id)) {
            (Ok(old), Ok(new)) => {
                new.enabled(profile) && old.root == new.root && old.manifest == new.manifest
            }
            _ => false,
        };
        self.runs.retain(|(id, _), _| still_active(id));
        self.errors.retain(|id, _| still_active(id));
        self.registry = next;
        Ok(())
    }
    pub fn change(&mut self, id: &str, profile: Profile, enabled: Option<bool>) -> Result<()> {
        self.registry.change(id, profile, enabled)?;
        self.runs.retain(|(plugin, _), _| plugin != id);
        self.errors.remove(id);
        Ok(())
    }
    pub fn tick(&mut self, profile: Profile, requests: &[(usize, &Path, &str)]) -> bool {
        let pending: BTreeSet<_> = requests.iter().map(|(id, _, _)| *id).collect();
        let before = self.runs.len();
        self.runs.retain(|(_, id), _| pending.contains(id));
        let mut changed = self.runs.len() != before;
        let mut active = self
            .runs
            .values()
            .filter(|v| matches!(v, Outcome::Running(_)))
            .count();
        for entry in self.registry.entries.iter().filter(|e| e.enabled(profile)) {
            for &(id, root, kind) in requests {
                let key = (entry.manifest.id.clone(), id);
                if !self.runs.contains_key(&key) {
                    if active >= 4 {
                        continue;
                    }
                    match Job::start(entry, root, kind) {
                        Ok(job) => {
                            self.runs.insert(key.clone(), Outcome::Running(job));
                            active += 1;
                        }
                        Err(e) => {
                            self.errors.insert(key.0.clone(), e.into());
                            self.runs.insert(key, Outcome::Done(String::new()));
                            changed = true;
                            continue;
                        }
                    }
                }
                if let Some(Outcome::Running(job)) = self.runs.get_mut(&key) {
                    let prefix = match job.poll() {
                        Ok(Some(prefix)) => prefix,
                        Ok(None) => continue,
                        Err(e) => {
                            self.errors.insert(key.0.clone(), e.into());
                            String::new()
                        }
                    };
                    self.runs.insert(key, Outcome::Done(prefix));
                    active -= 1;
                    changed = true
                }
            }
        }
        changed
    }
    pub fn decorate(&self, alert: usize, base: &str) -> String {
        let mut title = self.prefix(alert);
        title.push_str(base);
        title
    }

    pub fn prefix(&self, alert: usize) -> String {
        let mut title = String::new();
        for entry in &self.registry.entries {
            if let Some(Outcome::Done(prefix)) = self.runs.get(&(entry.manifest.id.clone(), alert))
                && !prefix.is_empty()
            {
                title.push_str(prefix);
                title.push(' ');
            }
        }
        title
    }
    pub fn error(&self, id: &str) -> Option<&Text> {
        self.errors.get(id)
    }
}
