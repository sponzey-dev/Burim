use super::{Ask, Dashboard, SkillAction, Workspace};
use crate::skills::{Repository, analysis, backups::Snapshot, disk::Disk, targets::Selection};
pub(in crate::workspace::dashboard) enum BackupAction {
    List,
    Details(Snapshot),
    Compare(Snapshot, Box<Selection>),
    Restore(Snapshot, Box<Selection>, bool),
    Delete(Snapshot, bool),
    Move(Box<Selection>, String),
}
impl BackupAction {
    pub(super) fn action(self) -> SkillAction {
        SkillAction::Backup(Box::new(self))
    }
}
impl Dashboard {
    pub(super) fn backup_action(
        &mut self,
        repo: &Repository,
        w: &Workspace,
        action: BackupAction,
    ) -> Disk<()> {
        use BackupAction::*;
        match action {
            List => {
                let items = repo
                    .snapshots()?
                    .into_iter()
                    .map(|(label, b)| match b {
                        Ok(b) => (label, Details(b).action()),
                        Err(e) => {
                            let msg = format!("{label} · {e}");
                            (msg.clone(), SkillAction::Info(msg))
                        }
                    })
                    .collect();
                self.skill_menu("Backups", items)
            }
            Details(b) => {
                let mut targets = repo.targets(None)?;
                for id in &self.opened {
                    targets.extend(repo.targets(Some(&w.folders[*id]))?)
                }
                let mut items = vec![];
                if let Some(t) = targets.iter().find(|t| b.metadata["targetId"] == t.id) {
                    let path = t.path(&b.name)?;
                    let source = if path.symlink_metadata().is_ok() {
                        repo.inspect(t, &b.name)?.source
                    } else {
                        None
                    };
                    let s = Box::new(Selection::new(
                        repo,
                        t,
                        &b.name,
                        source.as_deref().unwrap_or(&b.name),
                    )?);
                    if s.target_stamp.is_some() {
                        items.push((
                            format!("Compare · {}", t.label()),
                            Compare(b.clone(), s.clone()).action(),
                        ))
                    }
                    items.push((
                        format!("Restore · {}", t.label()),
                        Restore(b.clone(), s, false).action(),
                    ));
                } else {
                    let text = format!(
                        "Open the original project or configure target {}",
                        b.metadata["targetPath"].as_str().unwrap_or("")
                    );
                    items.push((text.clone(), SkillAction::Info(text)))
                }
                items.extend([
                    (
                        "Promote backup to source".into(),
                        SkillAction::Ask(Ask::Promote(Box::new(b.clone()))),
                    ),
                    ("Delete backup".into(), Delete(b.clone(), false).action()),
                ]);
                self.skill_menu(format!("Backup · {}/{}", b.name, b.id), items)
            }
            Compare(b, s) => {
                let mut rows = b.compare(repo, &s)?;
                if rows.is_empty() {
                    rows.push("Identical contents".into())
                }
                self.skill_menu(
                    format!("Compare {} · {}", b.id, s.target.label()),
                    rows.into_iter()
                        .map(|r| (r.clone(), SkillAction::Info(r)))
                        .collect(),
                )
            }
            Restore(b, s, false) => {
                let root =
                    repo.child(&std::path::Path::new("backups").join(&b.name).join(&b.id))?;
                let r = analysis::analyze(&root, &b.name)?;
                r.gate(true)?;
                self.skill_menu(
                    format!("Restore {} · {:?} · {}?", b.id, r.risk, s.target.label()),
                    vec![
                        ("Cancel".into(), SkillAction::Cancel),
                        ("Restore backup".into(), Restore(b, s, true).action()),
                    ],
                )
            }
            Restore(b, s, true) => {
                b.restore(repo, &s, true)?;
                self.notice = format!("Restored · {} · {}", b.id, s.target.label())
            }
            Delete(b, false) => self.skill_menu(
                format!("Delete backup {}/{}?", b.name, b.id),
                vec![
                    ("Cancel".into(), SkillAction::Cancel),
                    ("Delete backup".into(), Delete(b, true).action()),
                ],
            ),
            Delete(b, true) => {
                b.delete(repo)?;
                self.notice = "Backup deleted".into()
            }
            Move(s, name) => {
                repo.transfer(&s, &name, true)?;
                self.notice = format!("Moved installation to source · {name}")
            }
        }
        Ok(())
    }
}
