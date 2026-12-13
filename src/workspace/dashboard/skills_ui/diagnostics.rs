use super::{Dashboard, SkillAction, Workspace, installations::Operation};
use crate::skills::{Repository, analysis, disk::Disk, targets::Selection};
use std::path::PathBuf;
#[derive(Clone)]
pub(in crate::workspace::dashboard) enum Subject {
    Source(String),
    Target(Box<Selection>),
}
impl Subject {
    pub(super) fn root(&self, repo: &Repository) -> Disk<PathBuf> {
        match self {
            Self::Source(n) => Ok(repo.source(n)?),
            Self::Target(s) => {
                s.check(repo)?;
                let item = repo.inspect(&s.target, &s.installed)?;
                if item.link.is_some() {
                    let source = repo.source(
                        item.source
                            .as_deref()
                            .ok_or("Unmanaged link: inspect its owner before following")?,
                    )?;
                    if s.target.path(&s.installed)?.canonicalize()? != source {
                        return Err("Link destination changed".into());
                    }
                    Ok(source)
                } else {
                    Ok(s.target.path(&s.installed)?)
                }
            }
        }
    }
    fn name(&self) -> &str {
        match self {
            Self::Source(n) => n,
            Self::Target(s) => &s.installed,
        }
    }
}
impl Dashboard {
    pub(super) fn diagnostic_list(&mut self, repo: &Repository, w: &Workspace) -> Disk<()> {
        let inventory = repo.inventory()?;
        let mut items = inventory
            .diagnostics
            .into_iter()
            .map(|s| (s.clone(), SkillAction::Info(s)))
            .collect::<Vec<_>>();
        items.extend(inventory.sources.into_iter().map(|n| {
            (
                format!("Source · {n}"),
                SkillAction::Analyze(Subject::Source(n)),
            )
        }));
        let mut targets = repo.targets(None)?;
        if let Some(i) = w.folder {
            targets.extend(repo.targets(Some(&w.folders[i]))?)
        }
        for t in targets {
            for name in t.names()? {
                let action = (|| -> Disk<_> {
                    let i = repo.inspect(&t, &name)?;
                    let sel =
                        Selection::new(repo, &t, &name, i.source.as_deref().unwrap_or(&name))?;
                    Ok((
                        format!("{name} · {} · {}", i.state, t.label()),
                        SkillAction::Analyze(Subject::Target(Box::new(sel))),
                    ))
                })();
                items.push(action.unwrap_or_else(|e| {
                    let label = format!("{name} · {e}");
                    (label.clone(), SkillAction::Info(label))
                }));
            }
        }
        self.skill_menu("Skill diagnostics", items);
        Ok(())
    }
    pub(super) fn diagnostic_report(&mut self, repo: &Repository, subject: Subject) -> Disk<()> {
        let name = subject.name();
        let mut items = vec![];
        if let Subject::Target(s) = &subject {
            let i = repo.inspect(&s.target, &s.installed)?;
            items.push((
                format!("{} · Review installation · {}", i.state, s.target.label()),
                Operation::Detail((**s).clone()).action(),
            ))
        }
        let report = subject
            .root(repo)
            .and_then(|root| analysis::analyze(&root, name));
        let title = match report {
            Ok(report) => {
                if report.findings.is_empty() {
                    items.push((
                        "No findings".into(),
                        SkillAction::Info("No findings".into()),
                    ))
                }
                for f in report.findings {
                    let label = format!(
                        "{:?} {} · {}:{} · {}",
                        f.risk,
                        f.category,
                        f.path.display(),
                        f.line,
                        f.message
                    );
                    let action = if f.category == "Skipped" {
                        SkillAction::Info(label.clone())
                    } else {
                        SkillAction::Finding(subject.clone(), f.path, f.line)
                    };
                    items.push((label, action))
                }
                format!("{:?} · Diagnostics · {name}", report.risk)
            }
            Err(e) => {
                let label = format!("Skipped · {e}");
                items.push((label.clone(), SkillAction::Info(label)));
                format!("Diagnostics · {name}")
            }
        };
        self.skill_menu(title, items);
        Ok(())
    }
}
