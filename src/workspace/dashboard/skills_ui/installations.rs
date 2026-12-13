use super::{Ask, Dashboard, SkillAction};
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
                let title = project.as_ref().map_or("Global targets".into(), |p| {
                    format!("Project targets · {}", p.display())
                });
                let mut items = targets
                    .iter()
                    .map(|t| (t.label(), Target(t.clone()).action()))
                    .collect::<Vec<_>>();
                if project.is_none() {
                    items.push((
                        "Enroll source in all global targets".into(),
                        Sources(targets, true).action(),
                    ))
                }
                items.push(("Add target".into(), Add(project).action()));
                self.skill_menu(title, items)
            }
            Add(project) => self.skill_menu(
                "Choose client",
                ["codex", "claude"]
                    .iter()
                    .map(|c| {
                        (
                            c.to_string(),
                            SkillAction::Ask(Ask::Target(project.clone(), c.to_string())),
                        )
                    })
                    .collect(),
            ),
            Target(target) => {
                let mut items = vec![(
                    "Install source".into(),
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
                            items.push((format!("{n} · {}", i.state), Detail(sel).action()));
                        }
                        Err(e) => {
                            items.push((format!("{n} · {e}"), SkillAction::Info(e.to_string())))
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
                        items.push((n, Modes(selected, enroll).action()))
                    }
                }
                self.skill_menu("Choose source", items)
            }
            Modes(s, enroll) => {
                let first = s.first().ok_or("No targets selected")?;
                let r = analyze(&repo.source(&first.source)?, &first.source)?;
                if r.risk == Risk::Critical {
                    r.gate(false)?
                }
                let title = format!(
                    "Install {} · {} · {:?}",
                    first.source,
                    if enroll {
                        "All global targets".into()
                    } else {
                        first.target.label()
                    },
                    r.risk
                );
                self.skill_menu(
                    title,
                    vec![
                        (
                            "Copy".into(),
                            Apply(s.clone(), enroll, "copy", false).action(),
                        ),
                        (
                            "Symbolic link".into(),
                            Apply(s, enroll, "symlink", false).action(),
                        ),
                    ],
                )
            }
            Apply(s, enroll, mode, confirmed) => {
                let first = s.first().ok_or("No targets")?;
                first.check(repo)?;
                let report = analyze(&repo.source(&first.source)?, &first.source)?;
                let overwrite = !enroll && first.target_stamp.is_some();
                if !confirmed && (report.risk == Risk::High || overwrite) {
                    let reason = report
                        .gate(false)
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "Replace selected installation".into());
                    self.skill_menu(
                        format!("{reason} · {} · {}", first.source, first.target.label()),
                        vec![
                            ("Cancel".into(), SkillAction::Cancel),
                            (
                                "Confirm installation".into(),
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
                    self.notice = format!(
                        "Installed · {} · {}",
                        first.source,
                        if enroll {
                            "All global targets".into()
                        } else {
                            first.target.label()
                        }
                    );
                }
            }
            CompareSource(sel) => {
                sel.check(repo)?;
                let target = sel.target.path(&sel.installed)?;
                let rows = crate::skills::backups::compare_contents(
                    &repo.source(&sel.source)?,
                    &target,
                    "Only in source",
                )?;
                sel.check(repo)?;
                let rows = if rows.is_empty() {
                    vec!["Identical contents".to_owned()]
                } else {
                    rows
                };
                self.skill_menu(
                    format!("Compare source · {} · {}", sel.source, sel.target.label()),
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
                        "Sync or change installation mode".into(),
                        Modes(vec![sel.clone()], false).action(),
                    ));
                    items.push((
                        "Remove installation".into(),
                        Remove(sel.clone(), false).action(),
                    ));
                }
                if i.supports_codex_invocation(&sel.target) {
                    items.push((
                        "Copy Codex invocation".into(),
                        Invocation(sel.clone()).action(),
                    ))
                }
                items.extend([
                    (
                        "Back up installation".into(),
                        SkillAction::Ask(Ask::Snapshot(Box::new(sel.clone()))),
                    ),
                    (
                        "Copy installation to source".into(),
                        SkillAction::Ask(Ask::Transfer(Box::new(sel.clone()), false)),
                    ),
                    (
                        "Move installation to source".into(),
                        SkillAction::Ask(Ask::Transfer(Box::new(sel.clone()), true)),
                    ),
                    (
                        "Analyze installation".into(),
                        SkillAction::Analyze(super::Subject::Target(Box::new(sel.clone()))),
                    ),
                ]);
                if i.link.is_none() && i.source.is_some() {
                    items.push((
                        "Compare with source".into(),
                        CompareSource(sel.clone()).action(),
                    ))
                }
                self.skill_menu(
                    format!("{} · {} · {}", sel.installed, i.state, sel.target.label()),
                    items,
                )
            }
            Remove(sel, false) => self.skill_menu(
                format!("Remove {} · {}?", sel.installed, sel.target.label()),
                vec![
                    ("Cancel".into(), SkillAction::Cancel),
                    ("Remove installation".into(), Remove(sel, true).action()),
                ],
            ),
            Remove(sel, true) => {
                repo.remove(&sel)?;
                self.notice = format!("Removed · {} · {}", sel.installed, sel.target.label())
            }
            Invocation(sel) => {
                copy_text(&sel.codex_invocation(repo)?)?;
                self.notice = format!("Copied invocation · {}", sel.target.label())
            }
        }
        Ok(())
    }
}
