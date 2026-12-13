use super::{Dashboard, SkillAction, Workspace, installations::Operation};
use crate::i18n::Message;
use crate::skills::{Repository, analysis, disk::Disk, targets::Selection};
use std::path::PathBuf;

fn category_key(category: &str) -> &'static str {
    match category {
        "Confirmed" => "diagnostic.category_confirmed",
        "Potential" => "diagnostic.category_potential",
        "Skipped" => "diagnostic.category_skipped",
        "Structure" => "diagnostic.category_structure",
        "Quality" => "diagnostic.category_quality",
        "Dependency" => "diagnostic.category_dependency",
        "Compatibility" => "diagnostic.category_compatibility",
        "Reference" => "diagnostic.category_reference",
        _ => "message.unavailable",
    }
}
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
                            .ok_or(Message::new("error.link_unmanaged"))?,
                    )?;
                    if s.target.path(&s.installed)?.canonicalize()? != source {
                        return Err(Message::new("error.link_destination_changed").into());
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
            .map(|s| (s.clone().into(), SkillAction::Info(s.into())))
            .collect::<Vec<_>>();
        items.extend(inventory.sources.into_iter().map(|n| {
            (
                Message::new("tui.skill_source_named")
                    .with("name", &n)
                    .into(),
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
                        Message::new("tui.skill_detail")
                            .with("name", &name)
                            .with_message("state", crate::i18n::skill_state_key(i.state))
                            .with("target", t.label())
                            .into(),
                        SkillAction::Analyze(Subject::Target(Box::new(sel))),
                    ))
                })();
                items.push(action.unwrap_or_else(|e| {
                    let label = format!("{name} · {e}");
                    (label.clone().into(), SkillAction::Info(label.into()))
                }));
            }
        }
        self.skill_menu(Message::new("tui.skill_skill_diagnostics"), items);
        Ok(())
    }
    pub(super) fn diagnostic_report(&mut self, repo: &Repository, subject: Subject) -> Disk<()> {
        let name = subject.name();
        let mut items = vec![];
        if let Subject::Target(s) = &subject {
            let i = repo.inspect(&s.target, &s.installed)?;
            items.push((
                Message::new("tui.skill_review_installation")
                    .with_message("state", crate::i18n::skill_state_key(i.state))
                    .with("target", s.target.label())
                    .into(),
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
                        Message::new("tui.skill_none").into(),
                        SkillAction::Info(Message::new("tui.skill_none").into()),
                    ))
                }
                for f in report.findings {
                    let label = crate::i18n::Text::from(
                        Message::new("tui.skill_finding")
                            .with_message("risk", f.risk.label_key())
                            .with_message("category", category_key(f.category))
                            .with("path", f.path.display().to_string())
                            .with("line", f.line.to_string())
                            .with_nested("message", f.message),
                    );
                    let action = if f.category == "Skipped" {
                        SkillAction::Info(label.clone())
                    } else {
                        SkillAction::Finding(subject.clone(), f.path, f.line)
                    };
                    items.push((label, action))
                }
                Message::new("tui.skill_diagnostic_risk")
                    .with_message("risk", report.risk.label_key())
                    .with("name", name)
            }
            Err(e) => {
                let label =
                    Message::new("tui.skill_diagnostic_skipped").with_text("detail", e.into());
                items.push((label.clone().into(), SkillAction::Info(label.into())));
                Message::new("tui.skill_diagnostic_name").with("name", name)
            }
        };
        self.skill_menu(title, items);
        Ok(())
    }
}
