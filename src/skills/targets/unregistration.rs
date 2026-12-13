#![allow(
    dead_code,
    reason = "The desktop confirms removal of installation folder registrations"
)]

use super::*;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PreservedInstallation {
    pub name: String,
    pub mode: &'static str,
    pub destination: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemovedPlacement {
    pub name: String,
    pub mode: String,
    pub stops_enrollment: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnregistrationPreview {
    pub path: PathBuf,
    pub project: Option<PathBuf>,
    pub installations: Option<Vec<PreservedInstallation>>,
    pub unavailable: Option<String>,
    pub placements: Vec<RemovedPlacement>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unregistration {
    repository: PathBuf,
    client: ProjectClient,
    stored_path: PathBuf,
    directory: Option<(u64, u64)>,
    config: Value,
    config_stamp: Option<String>,
    enrollment: Option<Value>,
    enrollment_stamp: Option<String>,
    pub preview: UnregistrationPreview,
}

impl Repository {
    pub fn unregistration(
        &self,
        home: &Path,
        project: Option<&Path>,
        client: ProjectClient,
        stored_path: &Path,
    ) -> Disk<Unregistration> {
        let path = installation_path(project, client.id(), stored_path)?;
        let base = project
            .map(PathBuf::from)
            .map_or_else(|| resolved(home), Ok)?;
        if [ProjectClient::Codex, ProjectClient::Claude]
            .iter()
            .any(|client| path == base.join(client.relative_path()))
        {
            return Err("Default installation folders cannot be unregistered.".into());
        }

        let config_stamp = disk::stamp(&self.child(Path::new(CONFIG))?)?;
        let mut config = read_document(self, CONFIG, "targets")?;
        let registrations = config["targets"].as_array_mut().unwrap();
        let mut matches = registrations.iter().enumerate().filter(|(_, entry)| {
            matches_project(entry, project)
                && entry["client"] == client.id()
                && entry["path"].as_str() == stored_path.to_str()
        });
        let (index, _) = matches
            .next()
            .ok_or("Installation folder is not registered for this client.")?;
        if matches.next().is_some() {
            return Err("Multiple registrations match this installation folder.".into());
        }
        registrations.remove(index);

        let mut enrollment = None;
        let mut enrollment_stamp = None;
        let mut placements = Vec::new();
        if project.is_none() {
            enrollment_stamp = disk::stamp(&self.child(Path::new(ENROLL))?)?;
            let id = format!("global:{}:{}", client.id(), path.display());
            // Older records could save an alias while identifying installations
            // by the resolved location. An orphaned match cannot be attributed
            // safely when we only know the alias's current destination.
            let ambiguous_id = resolved(&path)
                .ok()
                .filter(|destination| {
                    *destination != path
                        && *destination != base.join(client.relative_path())
                        && !registrations.iter().any(|entry| {
                            matches_project(entry, None)
                                && entry["client"] == client.id()
                                && entry["path"].as_str().map(Path::new)
                                    == Some(destination.as_path())
                        })
                })
                .map(|destination| format!("global:{}:{}", client.id(), destination.display()));
            let (updated, removed) = self.detach_global_placements(&id, ambiguous_id.as_deref())?;
            enrollment = updated;
            placements = removed;
        }

        let folder = RegisteredFolder {
            client: client.id().into(),
            path: stored_path.into(),
            project: project.map(PathBuf::from),
        };
        let (directory, installations, unavailable) = match folder.target(self) {
            Ok(target) => match directory_identity(&path)? {
                Some(identity) => match installation_inventory(&target) {
                    Ok(items) => (Some(identity), Some(items), None),
                    Err(error) => (Some(identity), None, Some(error.to_string())),
                },
                None => (None, None, Some("Installation folder is missing.".into())),
            },
            Err(error) => (None, None, Some(error.to_string())),
        };

        Ok(Unregistration {
            repository: self.root.clone(),
            client,
            stored_path: stored_path.into(),
            directory,
            config,
            config_stamp,
            enrollment,
            enrollment_stamp,
            preview: UnregistrationPreview {
                path,
                project: folder.project,
                installations,
                unavailable,
                placements,
            },
        })
    }

    fn detach_global_placements(
        &self,
        id: &str,
        ambiguous_id: Option<&str>,
    ) -> Disk<(Option<Value>, Vec<RemovedPlacement>)> {
        let mut doc = enrollments(self)?;
        let entries = doc["enrollments"].as_array_mut().unwrap();
        let references_target = |entry: &Value, key: &str, target_id: &str| -> usize {
            entry[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|placement| placement["targetId"] == target_id)
                .count()
        };
        let mut sources = BTreeSet::new();
        for entry in entries.iter() {
            if ambiguous_id.is_some_and(|other| {
                references_target(entry, "placements", other) > 0
                    || references_target(entry, "remainingCleanupPlacements", other) > 0
            }) {
                return Err(
                    "Ambiguous global placements for a redirected folder. Review the records."
                        .into(),
                );
            }
            let count = references_target(entry, "placements", id);
            if references_target(entry, "remainingCleanupPlacements", id) > 0
                || (count > 0 && entry["lifecycle"] == "deletion-pending")
            {
                return Err("Finish the pending global installation cleanup before unregistering this folder.".into());
            }
            if count > 1
                || (count == 1
                    && !sources.insert(entry["sourceSkillId"].as_str().unwrap().to_owned()))
            {
                return Err("Ambiguous global installation placements. Review the records.".into());
            }
        }
        if sources.is_empty() {
            return Ok((None, Vec::new()));
        }
        if entries
            .iter()
            .filter(|entry| sources.contains(entry["sourceSkillId"].as_str().unwrap()))
            .count()
            != sources.len()
        {
            return Err("Ambiguous global installation enrollment. Review the records.".into());
        }

        let index = self.index()?;
        let mut removed = Vec::new();
        entries.retain_mut(|entry| {
            let source = entry["sourceSkillId"].as_str().unwrap();
            if !sources.contains(source) {
                return true;
            }
            let name = index
                .as_ref()
                .and_then(|index| index["sources"].as_array())
                .and_then(|entries| entries.iter().find(|item| item["sourceId"] == source))
                .and_then(|item| item["sourceName"].as_str())
                .unwrap_or(source)
                .to_owned();
            let array = entry["placements"].as_array_mut().unwrap();
            let mut matching = array.iter().filter(|item| item["targetId"] == id);
            let mode = matching.next().unwrap()["applyMode"]
                .as_str()
                .unwrap()
                .to_owned();
            array.retain(|item| item["targetId"] != id);
            let stops_enrollment = array.is_empty();
            removed.push(RemovedPlacement {
                name,
                mode,
                stops_enrollment,
            });
            !stops_enrollment
        });
        removed.sort_by(|left, right| left.name.cmp(&right.name));
        Ok((Some(doc), removed))
    }
}

fn installation_inventory(target: &Target) -> Disk<Vec<PreservedInstallation>> {
    let mut items = Vec::new();
    for name in target.names()? {
        let path = target.path(&name)?;
        let is_link = path.symlink_metadata()?.is_symlink();
        let destination = if is_link {
            Some(fs::read_link(path)?)
        } else {
            None
        };
        let mode = if is_link { "symlink" } else { "copy" };
        items.push(PreservedInstallation {
            name,
            mode,
            destination,
        });
    }
    items.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(items)
}

impl Unregistration {
    pub fn commit(self, repo: &Repository, home: &Path) -> Disk<()> {
        let check = || {
            let current = repo.unregistration(
                home,
                self.preview.project.as_deref(),
                self.client,
                &self.stored_path,
            )?;
            if current != self {
                return Err(
                    "Installation folder or records changed. Refresh and review the selection."
                        .into(),
                );
            }
            Ok(())
        };
        check()?;
        let mut changes = vec![document_change(
            repo,
            CONFIG,
            &self.config,
            self.config_stamp.clone(),
        )?];
        if let Some(doc) = &self.enrollment {
            changes.push(document_change(
                repo,
                ENROLL,
                doc,
                self.enrollment_stamp.clone(),
            )?);
        }
        disk::commit_checked(changes, check)
    }
}

#[cfg(test)]
#[test]
fn refuses_stale_or_ambiguous_unregistration_and_rolls_back_the_two_records() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let repo = Repository::at(&base.join("repo")).unwrap();
    let home = base.join("home");
    let client = ProjectClient::Claude;
    let path = base.join("claude extra");
    repo.registration(None, "claude", &path)
        .unwrap()
        .commit(&repo, false)
        .unwrap();
    let target = Target::new(&repo, "claude", None, &path).unwrap();
    repo.create("guide").unwrap();
    repo.enroll_one(
        &Selection::new(&repo, &target, "guide", "guide").unwrap(),
        "symlink",
        false,
    )
    .unwrap();
    let config_file = repo.root.join(CONFIG);
    let enroll_file = repo.root.join(ENROLL);
    let before_config = fs::read(&config_file).unwrap();
    let before_enroll = fs::read(&enroll_file).unwrap();
    let preview = || repo.unregistration(&home, None, client, &path);

    let stale = preview().unwrap();
    std::os::unix::fs::symlink(repo.source("guide").unwrap(), path.join("new-link")).unwrap();
    assert!(stale.commit(&repo, &home).is_err());
    assert!(path.join("new-link").is_symlink());
    let after_add = disk::stamp(&path).unwrap();

    let stale = preview().unwrap();
    fs::write(&config_file, [&before_config[..], b"\n"].concat()).unwrap();
    assert!(stale.commit(&repo, &home).is_err());
    assert_eq!(
        fs::read(&config_file).unwrap(),
        [&before_config[..], b"\n"].concat()
    );
    fs::write(&config_file, &before_config).unwrap();

    let mut pending = enrollments(&repo).unwrap();
    pending["enrollments"][0]["lifecycle"] = json!("deletion-pending");
    fs::write(&enroll_file, serde_json::to_vec(&pending).unwrap()).unwrap();
    assert!(
        preview()
            .unwrap_err()
            .to_string()
            .contains("pending global")
    );
    pending["enrollments"][0]["lifecycle"] = json!("active");
    let duplicated = pending["enrollments"][0]["placements"][0].clone();
    pending["enrollments"][0]["placements"]
        .as_array_mut()
        .unwrap()
        .push(duplicated);
    fs::write(&enroll_file, serde_json::to_vec(&pending).unwrap()).unwrap();
    assert!(preview().unwrap_err().to_string().contains("Ambiguous"));
    fs::write(&enroll_file, &before_enroll).unwrap();

    let restoration = preview().unwrap();
    disk::AFTER_APPLY.with(|hook| {
        let enroll_file = enroll_file.clone();
        *hook.borrow_mut() = Some(Box::new(move |dest| {
            if dest == enroll_file {
                return Err("Simulated second record save failure".into());
            }
            Ok(())
        }));
    });
    assert!(
        restoration
            .commit(&repo, &home)
            .unwrap_err()
            .to_string()
            .contains("second record")
    );
    assert_eq!(fs::read(&config_file).unwrap(), before_config);
    assert_eq!(fs::read(&enroll_file).unwrap(), before_enroll);
    assert_eq!(disk::stamp(&path).unwrap(), after_add);
    let moved = base.join("moved");
    fs::rename(&path, &moved).unwrap();
    let missing = preview().unwrap();
    assert!(
        missing
            .preview
            .unavailable
            .as_deref()
            .unwrap()
            .contains("missing")
    );
    assert!(missing.preview.installations.is_none());
    assert!(missing.preview.placements[0].stops_enrollment);
    missing.commit(&repo, &home).unwrap();
    assert!(!path.exists());
    assert_eq!(disk::stamp(&moved).unwrap(), after_add);
    assert!(
        enrollments(&repo).unwrap()["enrollments"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[cfg(test)]
#[test]
fn removes_unavailable_project_registrations_without_reading_redirected_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let repo = Repository::at(&base.join("repo")).unwrap();
    let home = base.join("home");
    let a = base.join("a/api");
    let b = base.join("b/api");
    let relative = Path::new("extra");
    let unsafe_file = Path::new("file");
    let outside = base.join("outside");
    let client = ProjectClient::Codex;
    for root in [&a, &b, &outside] {
        fs::create_dir_all(root).unwrap();
    }
    fs::write(outside.join("secret"), b"outside fixture").unwrap();
    for workspace in [&a, &b] {
        repo.registration(Some(workspace), "codex", relative)
            .unwrap()
            .commit(&repo, false)
            .unwrap();
    }
    // Register both project paths before replacing one with an external redirect.
    repo.registration(Some(&a), "codex", unsafe_file)
        .unwrap()
        .commit(&repo, false)
        .unwrap();
    std::os::unix::fs::symlink(&outside, a.join(relative)).unwrap();
    fs::write(a.join(unsafe_file), b"preserve this regular file").unwrap();
    let reject_default =
        repo.unregistration(&home, Some(&a), client, Path::new(client.relative_path()));
    assert!(reject_default.unwrap_err().to_string().contains("Default"));
    let config = repo.root.join(CONFIG);
    let before_config = fs::read(&config).unwrap();
    let mut duplicated = read_document(&repo, CONFIG, "targets").unwrap();
    let copy = duplicated["targets"][0].clone();
    duplicated["targets"].as_array_mut().unwrap().push(copy);
    fs::write(&config, serde_json::to_vec(&duplicated).unwrap()).unwrap();
    assert!(
        repo.unregistration(&home, Some(&a), client, relative)
            .unwrap_err()
            .to_string()
            .contains("Multiple registrations")
    );
    fs::write(&config, before_config).unwrap();

    let safe_remove = |path: &Path, expected: &str| {
        let change = repo.unregistration(&home, Some(&a), client, path).unwrap();
        assert!(
            change
                .preview
                .unavailable
                .as_deref()
                .unwrap()
                .contains(expected)
        );
        assert!(change.preview.installations.is_none());
        change.commit(&repo, &home).unwrap();
    };
    safe_remove(relative, "redirects");
    safe_remove(unsafe_file, "directory");
    assert_eq!(
        fs::read(outside.join("secret")).unwrap(),
        b"outside fixture"
    );
    assert_eq!(fs::read_link(a.join(relative)).unwrap(), outside);
    assert_eq!(
        fs::read(a.join(unsafe_file)).unwrap(),
        b"preserve this regular file"
    );
    assert_eq!(repo.targets(Some(&a)).unwrap().len(), 2);
    assert_eq!(repo.targets(Some(&b)).unwrap().len(), 3);
    assert!(!repo.root.join(ENROLL).exists());
}

#[cfg(test)]
#[test]
fn rejects_a_legacy_global_alias_with_an_ambiguous_resolved_placement() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let repo = Repository::at(&base.join("repo")).unwrap();
    let actual = base.join("actual");
    let alias = base.join("alias");
    let home = base.join("home");
    repo.create("guide").unwrap();
    let target = Target::new(&repo, "codex", None, &actual).unwrap();
    repo.enroll_one(
        &Selection::new(&repo, &target, "guide", "guide").unwrap(),
        "copy",
        false,
    )
    .unwrap();
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    let config = repo.root.join(CONFIG);
    let legacy =
        json!({"schemaVersion":1,"targets":[{"project":null,"client":"codex","path":alias}]});
    let before = serde_json::to_vec(&legacy).unwrap();
    fs::write(&config, &before).unwrap();
    let result = repo.unregistration(&home, None, ProjectClient::Codex, &alias);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Ambiguous global placements")
    );
    assert_eq!(fs::read(config).unwrap(), before);
    assert!(actual.join("guide/SKILL.md").is_file());
}
