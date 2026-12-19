use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::watch::{self, Observation, ScanStatus, Snapshot};

#[derive(Default)]
pub(super) struct ExternalCli(Observation);

#[derive(Serialize)]
pub(super) struct Activity {
    pub(super) terminals: BTreeMap<u32, TerminalActivity>,
    status: &'static str,
    folders: BTreeMap<u32, FolderActivity>,
}

#[derive(Serialize)]
pub(super) struct TerminalActivity {
    #[serde(flatten)]
    pub(super) agent: super::TerminalAgent,
    pub(super) conversation: Option<super::agent_launch::ConversationLabel>,
}

#[derive(Default, Serialize)]
struct FolderActivity {
    running: usize,
    rows: Vec<ProcessRow>,
}

#[derive(Serialize)]
struct ProcessRow {
    agent: &'static str,
    pid: i32,
    terminal: String,
    state: &'static str,
}

impl ExternalCli {
    pub(super) fn update(
        &mut self,
        snapshot: Result<Snapshot, String>,
        internal: &[String],
    ) -> bool {
        self.0.update(snapshot.map(|mut processes| {
            processes.retain(|_, process| !internal.contains(&process.terminal));
            processes
        }))
    }

    pub(super) fn folders<'a>(
        &self,
        folders: impl IntoIterator<Item = (u32, &'a Path)>,
    ) -> Activity {
        let folders = folders.into_iter().collect::<Vec<_>>();
        let mut activity = Activity {
            terminals: BTreeMap::new(),
            status: match self.0.status {
                ScanStatus::Checking => "checking",
                ScanStatus::Ready => "ready",
                ScanStatus::Unavailable(_) => "unavailable",
            },
            folders: folders
                .iter()
                .map(|&(id, _)| (id, FolderActivity::default()))
                .collect(),
        };
        let active_state = if activity.status == "unavailable" {
            "last seen"
        } else {
            "running"
        };
        for (processes, state) in [(&self.0.running, active_state), (&self.0.ended, "ended")] {
            for (id, process) in processes {
                if let Some(owner) = watch::folder_for(process, folders.iter().copied()) {
                    let folder = activity.folders.get_mut(&owner).unwrap();
                    folder.running += usize::from(state != "ended");
                    folder.rows.push(ProcessRow {
                        agent: id.agent.label(),
                        pid: id.pid,
                        terminal: process.terminal.clone(),
                        state,
                    });
                }
            }
        }
        activity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::{Agent, Process, ProcessId};

    fn record(
        pid: i32,
        agent: Agent,
        start: &str,
        path: Option<&str>,
        terminal: &str,
    ) -> (ProcessId, Process) {
        (
            ProcessId {
                pid,
                agent,
                started: start.into(),
            },
            Process {
                directory: path.map(Into::into),
                terminal: terminal.into(),
            },
        )
    }

    #[test]
    fn a_codex_exit_updates_only_its_folder() {
        let folders = [(1, Path::new("/a/api")), (2, Path::new("/b/api"))];
        let a_codex = record(20, Agent::Codex, "first", Some("/a/api/src"), "s000");
        let a_claude = record(21, Agent::Claude, "first", Some("/a/api"), "s001");
        let b_codex = record(22, Agent::Codex, "first", Some("/b/api"), "s002");
        let mut observer = ExternalCli::default();
        observer.update(Ok([a_codex, a_claude.clone(), b_codex.clone()].into()), &[]);
        let activity = observer.folders(folders).folders;
        assert_eq!((activity[&1].running, activity[&2].running), (2, 1));

        observer.update(Ok([a_claude, b_codex].into()), &[]);
        let activity = observer.folders(folders).folders;
        assert_eq!((activity[&1].running, activity[&2].running), (1, 1));
        let rows = |id: u32| {
            activity[&id]
                .rows
                .iter()
                .map(|row| (row.pid, row.state))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(1), [(21, "running"), (20, "ended")]);
        assert_eq!(rows(2), [(22, "running")]);
    }
    #[test]
    fn failed_scan_keeps_last_seen_rows_and_recovery_handles_pid_reuse() {
        let folders = [(1, Path::new("/a/api"))];
        let mut observer = ExternalCli::default();
        assert_eq!(observer.folders(folders).status, "checking");
        let first = record(20, Agent::Codex, "first", Some("/a/api"), "ttys000");
        observer.update(Ok([first].into()), &[]);
        observer.update(Err("ps failed".into()), &[]);
        let unavailable = observer.folders(folders);
        assert_eq!(unavailable.status, "unavailable");
        assert_eq!(unavailable.folders[&1].rows[0].state, "last seen");

        let second = record(20, Agent::Codex, "second", Some("/a/api"), "ttys001");
        observer.update(Ok([second].into()), &[]);
        let ready = observer.folders(folders);
        assert_eq!(ready.status, "ready");
        let folder = &ready.folders[&1];
        assert_eq!(folder.running, 1);
        assert_eq!(
            (folder.rows[0].terminal.as_str(), folder.rows[0].state),
            ("ttys001", "running")
        );
        assert_eq!(
            (folder.rows[1].terminal.as_str(), folder.rows[1].state),
            ("ttys000", "ended")
        );
    }

    #[test]
    fn assigns_only_external_processes_to_the_deepest_open_folder() {
        let folders = [(1, Path::new("/a/api")), (2, Path::new("/a/api/nested"))];
        let mut observer = ExternalCli::default();
        observer.update(
            Ok([
                record(20, Agent::Codex, "first", Some("/a/api/nested"), "ttys000"),
                record(21, Agent::Codex, "first", Some("/a/api/nested"), "ttys001"),
                record(22, Agent::Claude, "first", None, "ttys002"),
                record(23, Agent::Claude, "first", Some("/a/api-other"), "ttys003"),
            ]
            .into()),
            &["ttys000".into()],
        );
        let activity = observer.folders(folders);
        assert_eq!(activity.folders[&1].running, 0);
        assert!(activity.folders[&1].rows.is_empty());
        assert_eq!(activity.folders[&2].running, 1);
        assert_eq!(activity.folders[&2].rows[0].pid, 21);

        let parent_only = observer.folders([(1, Path::new("/a/api"))]);
        assert_eq!(parent_only.folders[&1].running, 1);
    }
}
