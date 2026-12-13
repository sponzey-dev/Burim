use super::{
    Repository,
    disk::{self, Change, Disk},
    hash::content_hash,
    sources::now,
    targets::{APPLIED, ENROLL, Selection, Target, marker_write},
};
use crate::i18n::Message;
use serde_json::json;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(PartialEq, Eq)]
pub struct Rename {
    pub name: String,
    source_stamp: String,
    index_stamp: Option<String>,
    enrollment_stamp: Option<String>,
    placements: Vec<Selection>,
}

#[derive(serde::Serialize)]
pub struct RenameImpact {
    pub client: String,
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub mode: &'static str,
    pub deferred_reason: Option<&'static str>,
}

pub fn require_vacant(path: &Path) -> Disk<()> {
    match path.symlink_metadata() {
        Ok(_) => Err(Message::new("skill_error.existing_name")
            .with("path", path.display().to_string())
            .into()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(Message::new("skill_error.check_path")
            .with("path", path.display().to_string())
            .with("detail", err.to_string())
            .into()),
    }
}

impl Rename {
    pub fn observe(repo: &Repository, name: &str, targets: &[Target]) -> Disk<Self> {
        let mut placements = Vec::new();
        for t in targets {
            let p = t.path(name)?;
            match p.symlink_metadata() {
                Ok(_) if repo.inspect(t, name)?.source.as_deref() == Some(name) => {
                    placements.push(Selection::new(repo, t, name, name)?);
                }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(Message::new("skill_error.check_path")
                        .with("path", p.display().to_string())
                        .with("detail", err.to_string())
                        .into());
                }
            }
        }
        Ok(Self {
            name: name.into(),
            source_stamp: repo.source_stamp(name)?,
            index_stamp: disk::stamp(&repo.child(Path::new(".sponzey/index.json"))?)?,
            enrollment_stamp: disk::stamp(&repo.child(Path::new(ENROLL))?)?,
            placements,
        })
    }
    fn check(&self, repo: &Repository) -> Disk<()> {
        if repo.source_stamp(&self.name)? != self.source_stamp
            || disk::stamp(&repo.child(Path::new(".sponzey/index.json"))?)? != self.index_stamp
        {
            return Err(Message::new("skill_error.rename_source_changed").into());
        }
        if disk::stamp(&repo.child(Path::new(ENROLL))?)? != self.enrollment_stamp {
            return Err(Message::new("skill_error.rename_records_changed").into());
        }
        for s in &self.placements {
            s.check(repo)?
        }
        Ok(())
    }
    pub fn impact(&self, repo: &Repository, new: &str) -> Disk<Vec<RenameImpact>> {
        self.check(repo)?;
        let dest = repo.source(new)?;
        require_vacant(&dest)?;
        let id = repo.source_id(&self.name)?;
        if let Some(index) = repo.index()? {
            if index["sources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["sourceName"] == new || s["sourceId"] == new && s["sourceId"] != id)
            {
                return Err(
                    format!("Source name is already registered for {}", dest.display()).into(),
                );
            }
        }
        let mut impact = Vec::new();
        for place in &self.placements {
            let target = &place.target;
            let entry = repo.inspect(target, &self.name)?;
            let new_path = target.path(new)?;
            let deferred_reason =
                (!matches!(entry.state, "Linked" | "In sync")).then_some(entry.state);
            if deferred_reason.is_none() {
                require_vacant(&new_path)?;
            }
            impact.push(RenameImpact {
                client: target.client.clone(),
                old_path: target.path(&self.name)?,
                new_path,
                mode: if entry.link.is_some() {
                    "symlink"
                } else {
                    "copy"
                },
                deferred_reason,
            });
        }
        self.check(repo)?;
        Ok(impact)
    }

    pub fn run(self, repo: &Repository, new: &str) -> Disk<usize> {
        let impact = self.impact(repo, new)?;
        let old = repo.source(&self.name)?;
        let dest = repo.source(new)?;
        let id = repo.source_id(&self.name)?;
        let mut add = Change::new(&dest, None)?;
        let staged = add.staged();
        disk::copy_tree(&old, &staged)?;
        let manifest = staged.join("SKILL.md");
        if !manifest.symlink_metadata()?.is_file() {
            return Err(Message::new("skill_error.regular_manifest").into());
        }
        let text = fs::read_to_string(&manifest)?;
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut lines: Vec<_> = text.split(eol).map(str::to_string).collect();
        if lines.first().is_some_and(|l| l == "---") {
            let end = lines
                .iter()
                .skip(1)
                .position(|l| l == "---")
                .ok_or(Message::new("skill_error.rename_frontmatter"))?
                + 1;
            if let Some(line) = lines[1..end].iter_mut().find(|l| l.starts_with("name:")) {
                *line = format!("name: {new}")
            } else {
                lines.insert(1, format!("name: {new}"))
            }
        } else {
            lines.splice(0..0, ["---".into(), format!("name: {new}"), "---".into()]);
        }
        fs::write(manifest, lines.join(eol))?;
        let hash = content_hash(&staged)?;
        let index = repo.index_change(|entries| {
            if entries
                .iter()
                .any(|s| s["sourceName"] == new || s["sourceId"] == new && s["sourceId"] != id)
            {
                return Err(Message::new("skill_error.source_id_registered").into());
            }
            let i = match entries.iter().position(|s| s["sourceId"] == id) {
                Some(i) => i,
                None => {
                    entries.push(json!({"sourceId":id}));
                    entries.len() - 1
                }
            };
            let e = &mut entries[i];
            if e.get("previousSourcePaths").is_none() {
                e["previousSourcePaths"] = json!([])
            }
            let prior = e["previousSourcePaths"]
                .as_array_mut()
                .ok_or(Message::new("skill_error.invalid_source_history"))?;
            if !prior.contains(&json!(old)) {
                prior.push(json!(old))
            }
            e["sourceName"] = new.into();
            e["sourcePath"] = json!(dest);
            e["sourceHash"] = hash.clone().into();
            e["indexedAt"] = now().into();
            e["indexStatus"] = "indexed".into();
            Ok(())
        })?;
        let mut changes = vec![];
        let mut pending = 0;
        for (place, impact) in self.placements.iter().zip(impact) {
            let t = &place.target;
            if impact.deferred_reason.is_some() {
                pending += 1;
                continue;
            }
            let mut target = Change::new(&impact.new_path, None)?;
            let stage = target.staged();
            if impact.mode == "symlink" {
                std::os::unix::fs::symlink(&dest, &stage)?
            } else {
                disk::copy_tree(&staged, &stage)?;
                let mut meta = repo.inspect(t, &self.name)?.metadata;
                meta["sourcePath"] = json!(dest);
                meta["sourceHash"] = hash.clone().into();
                meta["targetHash"] = hash.clone().into();
                marker_write(&stage, APPLIED, &meta)?;
            }
            changes.push(target);
            changes.push(Change::new(&impact.old_path, place.target_stamp.clone())?)
        }
        self.check(repo)?;
        changes.push(add);
        changes.push(index);
        changes.push(Change::new(&old, Some(self.source_stamp))?);
        disk::commit(changes)?;
        Ok(pending)
    }
}
