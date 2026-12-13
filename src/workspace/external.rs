use super::{Update, display_text};
use crate::i18n::Locale;
use crate::watch::{self, Observation, Process, ProcessId, ScanStatus, Snapshot};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub(super) fn observe(updates: Sender<Update>) -> Sender<()> {
    watch::observe(move || updates.send(Update::External(watch::snapshot())).is_ok())
}

#[derive(Default)]
pub(super) struct External(Observation);

impl External {
    pub(super) fn update(
        &mut self,
        result: Result<Snapshot, String>,
        folders: &[PathBuf],
        visible: bool,
    ) {
        match &result {
            Ok(current) if visible => {
                if matches!(self.0.status, ScanStatus::Unavailable(_)) {
                    println!("External CLI scan resumed");
                }
                for (id, process) in &self.0.running {
                    if !current.contains_key(id) && belongs(process, folders).is_some() {
                        print_process(id, process, "ended", "");
                    }
                }
                for (id, process) in current {
                    if self.0.running.get(id) != Some(process)
                        && belongs(process, folders).is_some()
                    {
                        print_process(id, process, "running", "");
                    }
                }
            }
            Err(error)
                if visible
                    && !matches!(&self.0.status, ScanStatus::Unavailable(last) if last == error) =>
            {
                println!("External CLI scan unavailable · {}", display_text(error));
            }
            _ => {}
        }
        self.0.update(result);
    }

    pub(super) fn dashboard_rows(
        &self,
        folder: usize,
        opened: &[usize],
        folders: &[PathBuf],
        locale: Locale,
    ) -> Vec<String> {
        let mut rows = Vec::new();
        if let ScanStatus::Unavailable(error) = &self.0.status {
            rows.push(locale.format("tui.scan_unavailable", &[("error", error)]));
        }
        for (snapshot, state) in [
            (
                &self.0.running,
                if matches!(self.0.status, ScanStatus::Unavailable(_)) {
                    "external.state_last_seen"
                } else {
                    "external.state_running"
                },
            ),
            (&self.0.ended, "external.state_ended"),
        ] {
            for (id, process) in snapshot {
                let owner =
                    watch::folder_for(process, opened.iter().map(|&i| (i, folders[i].as_path())));
                if owner == Some(folder) {
                    rows.push(locale.format(
                        "tui.external_process",
                        &[
                            ("agent", id.agent.label()),
                            ("state", locale.text(state)),
                            ("pid", &id.pid.to_string()),
                            ("tty", &process.terminal),
                        ],
                    ));
                }
            }
        }
        rows
    }

    pub(super) fn list(&self, folder: usize, folders: &[PathBuf]) {
        let active_label = if matches!(self.0.status, ScanStatus::Unavailable(_)) {
            "scan unavailable"
        } else {
            "running"
        };
        for (snapshot, state) in [(&self.0.running, active_label), (&self.0.ended, "ended")] {
            for (id, process) in snapshot {
                if belongs(process, folders) == Some(folder) {
                    print_process(id, process, state, "  ");
                }
            }
        }
    }
}

fn belongs(process: &Process, folders: &[PathBuf]) -> Option<usize> {
    watch::folder_for(process, folders.iter().map(PathBuf::as_path).enumerate())
}

fn print_process(id: &ProcessId, process: &Process, state: &str, indent: &str) {
    let directory = process
        .directory
        .as_deref()
        .map(|path| display_text(&path.to_string_lossy()))
        .unwrap_or_else(|| "?".into());
    println!(
        "{indent}External {} · {state} · pid={} tty={} cwd={directory}",
        id.agent.label(),
        id.pid,
        display_text(&process.terminal)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_full_path_and_leaves_unknown_locations_unassigned() {
        let folders = [
            "/client-a/api".into(),
            "/client-b/api".into(),
            "/client-a/api/service".into(),
        ];
        for (path, expected) in [
            (Some("/client-a/api"), Some(0)),
            (Some("/client-b/api/src"), Some(1)),
            (Some("/client-a/api/service/src"), Some(2)),
            (Some("/client-a/api-extra"), None),
            (None, None),
        ] {
            let process = Process {
                directory: path.map(PathBuf::from),
                terminal: "test".into(),
            };
            assert_eq!(belongs(&process, &folders), expected);
        }
    }
}
