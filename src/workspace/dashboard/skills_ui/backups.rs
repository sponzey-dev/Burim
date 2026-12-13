use super::{Ask, Dashboard, SkillAction, Workspace};
use crate::i18n::Message;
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
                        Ok(b) => (label.into(), Details(b).action()),
                        Err(e) => {
                            let msg = format!("{label} · {e}");
                            (msg.clone().into(), SkillAction::Info(msg.into()))
                        }
                    })
                    .collect();
                self.skill_menu(Message::new("tui.skill_backups"), items)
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
                            Message::new("tui.skill_compare_target")
                                .with("target", t.label())
                                .into(),
                            Compare(b.clone(), s.clone()).action(),
                        ))
                    }
                    items.push((
                        Message::new("tui.skill_restore_target")
                            .with("target", t.label())
                            .into(),
                        Restore(b.clone(), s, false).action(),
                    ));
                } else {
                    let text = Message::new("tui.skill_open_original")
                        .with("target", b.metadata["targetPath"].as_str().unwrap_or(""));
                    items.push((text.clone().into(), SkillAction::Info(text.into())))
                }
                items.extend([
                    (
                        Message::new("tui.skill_promote_backup").into(),
                        SkillAction::Ask(Ask::Promote(Box::new(b.clone()))),
                    ),
                    (
                        Message::new("tui.skill_delete_backup").into(),
                        Delete(b.clone(), false).action(),
                    ),
                ]);
                self.skill_menu(
                    Message::new("tui.skill_backup_named")
                        .with("name", &b.name)
                        .with("backup", &b.id),
                    items,
                )
            }
            Compare(b, s) => {
                let mut rows: Vec<crate::i18n::Text> =
                    b.compare(repo, &s)?.into_iter().map(Into::into).collect();
                if rows.is_empty() {
                    rows.push(Message::new("tui.skill_identical").into())
                }
                self.skill_menu(
                    Message::new("tui.skill_backup_compare_review")
                        .with("backup", &b.id)
                        .with("target", s.target.label()),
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
                    Message::new("tui.skill_restore_review").with("backup", &b.id).with_message("risk", r.risk.label_key()).with("target", s.target.label()),
                    vec![
                        (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                        (
                            Message::new("tui.skill_restore_backup").into(),
                            Restore(b, s, true).action(),
                        ),
                    ],
                )
            }
            Restore(b, s, true) => {
                b.restore(repo, &s, true)?;
                self.notice = Message::new("tui.skill_restored").with("backup", &b.id).with("target", s.target.label()).into()
            }
            Delete(b, false) => self.skill_menu(
                Message::new("tui.skill_backup_delete_review")
                    .with("name", &b.name)
                    .with("backup", &b.id),
                vec![
                    (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                    (
                        Message::new("tui.skill_delete_backup").into(),
                        Delete(b, true).action(),
                    ),
                ],
            ),
            Delete(b, true) => {
                b.delete(repo)?;
                self.notice = Message::new("tui.skill_backup_deleted").into()
            }
            Move(s, name) => {
                repo.transfer(&s, &name, true)?;
                self.notice = Message::new("tui.skill_moved").with("name", &name).into()
            }
        }
        Ok(())
    }
}
