use super::{Ask, Dashboard, SkillAction};
use crate::i18n::Message;
use crate::skills::{
    Repository,
    analysis::{Risk, analyze},
    clipboard::copy_text,
    disk::Disk,
    targets::{Selection, Target},
};
use std::path::PathBuf;
pub(in crate::workspace::dashboard) enum Operation {
    Targets(Option<PathBuf>),
    Target(Target),
    Add(Option<PathBuf>),
    Sources(Vec<Target>, bool),
    Modes(Vec<Selection>, bool),
    Apply(Vec<Selection>, bool, &'static str, bool),
    Detail(Selection),
    CompareSource(Selection),
    Remove(Selection, bool),
    Invocation(Selection),
}
impl Operation {
    pub(super) fn action(self) -> SkillAction {
        SkillAction::Install(Box::new(self))
    }
}
impl Dashboard {
    pub(super) fn installation(&mut self, repo: &Repository, op: Operation) -> Disk<()> {
        use Operation::*;
        match op {
            Targets(project) => {
                let targets = repo.targets(project.as_deref())?;
                let title = project.as_ref().map_or_else(
                    || Message::new("tui.skill_global_targets"),
                    |p| {
                        Message::new("tui.skill_project_targets")
                            .with("path", p.display().to_string())
                    },
                );
                let mut items = targets
                    .iter()
                    .map(|t| (t.label().into(), Target(t.clone()).action()))
                    .collect::<Vec<_>>();
                if project.is_none() {
                    items.push((
                        Message::new("tui.skill_enroll_all").into(),
                        Sources(targets, true).action(),
                    ))
                }
                items.push((
                    Message::new("tui.skill_target_add").into(),
                    Add(project).action(),
                ));
                self.skill_menu(title, items)
            }
            Add(project) => self.skill_menu(
                Message::new("tui.skill_choose_client"),
                ["codex", "claude"]
                    .iter()
                    .map(|c| {
                        (
                            c.to_string().into(),
                            SkillAction::Ask(Ask::Target(project.clone(), c.to_string())),
                        )
                    })
                    .collect(),
            ),
            Target(target) => {
                let mut items = vec![(
                    Message::new("tui.skill_install_source").into(),
                    Sources(vec![target.clone()], false).action(),
                )];
                for n in target.names()? {
                    match repo.inspect(&target, &n) {
                        Ok(i) => {
                            let sel = Selection::new(
                                repo,
                                &target,
                                &n,
                                i.source.as_deref().unwrap_or(&n),
                            )?;
                            items.push((
                                Message::new("tui.skill_installation_state")
                                    .with("name", &n)
                                    .with_message("state", crate::i18n::skill_state_key(i.state))
                                    .into(),
                                Detail(sel).action(),
                            ));
                        }
                        Err(e) => {
                            items.push((format!("{n} · {e}").into(), SkillAction::Info(e.into())))
                        }
                    }
                }
                self.skill_menu(target.label(), items)
            }
            Sources(targets, enroll) => {
                let mut items = vec![];
                for n in repo.inventory()?.sources {
                    let selected: Vec<_> = targets
                        .iter()
                        .map(|t| Selection::new(repo, t, &n, &n))
                        .collect::<Disk<_>>()?;
                    if enroll || selected.iter().all(|s| s.target_stamp.is_none()) {
                        items.push((n.into(), Modes(selected, enroll).action()))
                    }
                }
                self.skill_menu(Message::new("tui.skill_choose_source"), items)
            }
            Modes(s, enroll) => {
                let first = s
                    .first()
                    .ok_or(Message::new("tui.skill_no_targets_selected"))?;
                let r = analyze(&repo.source(&first.source)?, &first.source)?;
                if r.risk == Risk::Critical {
                    r.gate(false)?
                }
                let title = Message::new("tui.skill_install_review")
                    .with("name", &first.source)
                    .with_message("risk", r.risk.label_key());
                let title = if enroll {
                    title.with_message("target", "tui.skill_all_global")
                } else {
                    title.with("target", first.target.label())
                };
                self.skill_menu(
                    title,
                    vec![
                        (
                            Message::new("tui.skill_copy").into(),
                            Apply(s.clone(), enroll, "copy", false).action(),
                        ),
                        (
                            Message::new("tui.skill_link").into(),
                            Apply(s, enroll, "symlink", false).action(),
                        ),
                    ],
                )
            }
            Apply(s, enroll, mode, confirmed) => {
                let first = s.first().ok_or(Message::new("tui.skill_no_targets"))?;
                first.check(repo)?;
                let report = analyze(&repo.source(&first.source)?, &first.source)?;
                let overwrite = !enroll && first.target_stamp.is_some();
                if !confirmed && (report.risk == Risk::High || overwrite) {
                    let reason = report
                        .warning(false)
                        .unwrap_or_else(|| Message::new("tui.skill_replace"));
                    self.skill_menu(
                        Message::new("tui.skill_install_warning")
                            .with_nested("reason", reason)
                            .with("name", &first.source)
                            .with("target", first.target.label()),
                        vec![
                            (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                            (
                                Message::new("tui.skill_confirm_install").into(),
                                Apply(s, enroll, mode, true).action(),
                            ),
                        ],
                    );
                } else {
                    if enroll {
                        repo.enroll(&s, mode, confirmed)?
                    } else {
                        repo.apply(first, mode, confirmed)?
                    }
                    let message = Message::new("tui.skill_installed").with("name", &first.source);
                    self.notice = if enroll {
                        message.with_message("target", "tui.skill_all_global")
                    } else {
                        message.with("target", first.target.label())
                    }
                    .into();
                }
            }
            CompareSource(sel) => {
                sel.check(repo)?;
                let target = sel.target.path(&sel.installed)?;
                let rows = crate::skills::backups::compare_contents(
                    &repo.source(&sel.source)?,
                    &target,
                    "effect.only_source",
                )?;
                sel.check(repo)?;
                let rows = if rows.is_empty() {
                    vec![Message::new("tui.skill_identical").into()]
                } else {
                    rows.into_iter()
                        .map(Into::into)
                        .collect::<Vec<crate::i18n::Text>>()
                };
                self.skill_menu(
                    Message::new("tui.skill_compare_source")
                        .with("name", &sel.source)
                        .with("target", sel.target.label()),
                    rows.into_iter()
                        .map(|r| (r.clone(), SkillAction::Info(r)))
                        .collect(),
                )
            }
            Detail(sel) => {
                sel.check(repo)?;
                let i = repo.inspect(&sel.target, &sel.installed)?;
                let mut items = vec![];
                if i.source.is_some() {
                    items.push((
                        Message::new("tui.skill_sync_or_mode").into(),
                        Modes(vec![sel.clone()], false).action(),
                    ));
                    items.push((
                        Message::new("tui.skill_remove_installation").into(),
                        Remove(sel.clone(), false).action(),
                    ));
                }
                if i.supports_codex_invocation(&sel.target) {
                    items.push((
                        Message::new("tui.skill_copy_invocation").into(),
                        Invocation(sel.clone()).action(),
                    ))
                }
                items.extend([
                    (
                        Message::new("tui.skill_backup_installation").into(),
                        SkillAction::Ask(Ask::Snapshot(Box::new(sel.clone()))),
                    ),
                    (
                        Message::new("tui.skill_copy_installation").into(),
                        SkillAction::Ask(Ask::Transfer(Box::new(sel.clone()), false)),
                    ),
                    (
                        Message::new("tui.skill_move_installation").into(),
                        SkillAction::Ask(Ask::Transfer(Box::new(sel.clone()), true)),
                    ),
                    (
                        Message::new("tui.skill_analyze_installation").into(),
                        SkillAction::Analyze(super::Subject::Target(Box::new(sel.clone()))),
                    ),
                ]);
                if i.link.is_none() && i.source.is_some() {
                    items.push((
                        Message::new("tui.skill_compare_with_source").into(),
                        CompareSource(sel.clone()).action(),
                    ))
                }
                self.skill_menu(
                    Message::new("tui.skill_detail")
                        .with("name", &sel.installed)
                        .with_message("state", crate::i18n::skill_state_key(i.state))
                        .with("target", sel.target.label()),
                    items,
                )
            }
            Remove(sel, false) => self.skill_menu(
                Message::new("tui.skill_remove_review")
                    .with("name", &sel.installed)
                    .with("target", sel.target.label()),
                vec![
                    (Message::new("tui.skill_cancel").into(), SkillAction::Cancel),
                    (
                        Message::new("tui.skill_remove_installation").into(),
                        Remove(sel, true).action(),
                    ),
                ],
            ),
            Remove(sel, true) => {
                repo.remove(&sel)?;
                self.notice = Message::new("tui.skill_removed")
                    .with("name", &sel.installed)
                    .with("target", sel.target.label())
                    .into()
            }
            Invocation(sel) => {
                copy_text(&sel.codex_invocation(repo)?)?;
                self.notice = Message::new("tui.skill_invocation_done")
                    .with("target", sel.target.label())
                    .into()
            }
        }
        Ok(())
    }
}
