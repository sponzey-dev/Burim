use super::Repository;

#[test]
fn recovering_a_copy_after_global_removal_recreates_one_enrollment() {
    use super::targets::{ProjectClient, Selection};

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .default_global_target(&home, ProjectClient::Codex)
        .unwrap();
    let select = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.enroll_one(&select(), "copy", false).unwrap();
    let installed = target.path("guide").unwrap();
    fs::write(installed.join("notes.md"), "local notes").unwrap();
    let backup = repo.backup(&select(), "first").unwrap();
    repo.remove(&select()).unwrap();
    let record = repo.root.join(".sponzey/global-enrollments.json");
    assert_eq!(
        super::disk::json_file(&record).unwrap()["enrollments"],
        serde_json::json!([])
    );
    let record_before = fs::read(&record).unwrap();
    let backup_path = repo.backup_destination("guide", "first").unwrap();
    let backup_before = super::disk::stamp(&backup_path).unwrap();
    let failing_record = record.clone();
    super::disk::AFTER_APPLY.with(|hook| {
        hook.replace(Some(Box::new(move |path| {
            if path == failing_record {
                return Err("Injected enrollment write failure".into());
            }
            Ok(())
        })))
    });
    let recover = || {
        backup.recover_copy(
            &repo,
            &backup.recovery_selection(&repo, &target).unwrap(),
            false,
        )
    };
    assert!(
        recover()
            .unwrap_err()
            .to_string()
            .contains("Injected enrollment write failure")
    );
    assert!(!installed.exists());
    assert_eq!(fs::read(&record).unwrap(), record_before);
    assert_eq!(super::disk::stamp(&backup_path).unwrap(), backup_before);

    recover().unwrap();
    assert_eq!(
        fs::read(installed.join("notes.md")).unwrap(),
        b"local notes"
    );
    assert_eq!(
        repo.inspect(&target, "guide").unwrap().source.as_deref(),
        Some("guide")
    );
    assert_eq!(
        super::disk::json_file(&record).unwrap()["enrollments"][0]["placements"],
        serde_json::json!([{"targetId": target.id, "applyMode": "copy"}])
    );
    fs::remove_dir_all(&installed).unwrap();
    let existing_record = fs::read(&record).unwrap();
    recover().unwrap();
    assert_eq!(fs::read(&record).unwrap(), existing_record);
}

#[test]
fn copy_recovery_rejects_occupied_paths_stale_backups_and_cross_target_metadata() {
    use super::{
        backups::Snapshot,
        targets::{ProjectClient, Selection},
    };
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let select = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.apply(&select(), "copy", false).unwrap();
    let installed = target.path("guide").unwrap();
    let backup = repo.backup(&select(), "first").unwrap();
    repo.remove(&select()).unwrap();
    let selection = backup.recovery_selection(&repo, &target).unwrap();
    let commit = || backup.recover_copy(&repo, &selection, true);

    fs::write(&installed, "external file").unwrap();
    assert!(commit().is_err());
    assert_eq!(fs::read(&installed).unwrap(), b"external file");
    fs::remove_file(&installed).unwrap();
    fs::create_dir(&installed).unwrap();
    fs::write(installed.join("notes.md"), "external directory").unwrap();
    assert!(commit().is_err());
    assert_eq!(
        fs::read(installed.join("notes.md")).unwrap(),
        b"external directory"
    );
    fs::remove_dir_all(&installed).unwrap();
    symlink("missing", &installed).unwrap();
    assert!(commit().is_err());
    assert_eq!(
        fs::read_link(&installed).unwrap(),
        std::path::Path::new("missing")
    );
    fs::remove_file(&installed).unwrap();

    let backup_path = repo.backup_destination("guide", "first").unwrap();
    fs::write(backup_path.join("new.md"), "changed after preview").unwrap();
    assert!(commit().unwrap_err().to_string().contains("Backup changed"));
    let mut metadata = backup.metadata.clone();
    metadata["targetPath"] = serde_json::json!(temp.path().join("wrong"));
    fs::write(
        backup_path.join(".sponzey-backup.json"),
        metadata.to_string(),
    )
    .unwrap();
    let wrong_path = Snapshot::open(&repo, "guide", "first").unwrap();
    assert!(wrong_path.recovery_selection(&repo, &target).is_err());
    assert!(!installed.exists());
}

#[test]
fn copy_recovery_confirms_high_risk_and_blocks_missing_manifest() {
    use super::targets::{ProjectClient, Selection};

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let select = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.apply(&select(), "copy", false).unwrap();
    let installed = target.path("guide").unwrap();
    let manifest = installed.join("SKILL.md");
    fs::write(&manifest, "---\nname: guide\n---\nExample skill\n").unwrap();
    let high = repo.backup(&select(), "high").unwrap();
    fs::remove_file(&manifest).unwrap();
    let critical = repo.backup(&select(), "critical").unwrap();
    fs::remove_dir_all(&installed).unwrap();

    let selection = critical.recovery_selection(&repo, &target).unwrap();
    assert!(
        critical
            .restore_preview(&repo, &selection)
            .unwrap_err()
            .to_string()
            .contains("Critical")
    );
    assert!(critical.recover_copy(&repo, &selection, true).is_err());
    let selection = high.recovery_selection(&repo, &target).unwrap();
    assert!(
        high.restore_preview(&repo, &selection)
            .unwrap()
            .1
            .unwrap()
            .to_string()
            .contains("High")
    );
    assert!(high.recover_copy(&repo, &selection, false).is_err());
    assert!(!installed.exists());
    high.recover_copy(&repo, &selection, true).unwrap();
    assert!(manifest.is_file());
}

#[test]
fn cleanup_removes_only_the_selected_project_link() {
    use super::targets::{ProjectClient, Selection};

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("other").unwrap();
    let index = repo.index().unwrap();
    let codex = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let claude = repo
        .default_project_target(temp.path(), ProjectClient::Claude)
        .unwrap();
    for target in [&codex, &claude] {
        fs::create_dir_all(&target.root).unwrap();
        std::os::unix::fs::symlink("../missing", target.path("guide").unwrap()).unwrap();
    }
    let selected = Selection::new(&repo, &codex, "guide", "guide").unwrap();
    let preview = repo.cleanup_preview(&selected).unwrap();
    assert_eq!(preview.destination, std::path::Path::new("../missing"));
    assert!(!preview.updates_record());
    repo.cleanup_link(&selected, &preview).unwrap();
    assert_eq!(
        codex
            .path("guide")
            .unwrap()
            .symlink_metadata()
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        fs::read_link(claude.path("guide").unwrap()).unwrap(),
        preview.destination
    );
    assert_eq!(repo.index().unwrap(), index);
}

#[test]
fn cleanup_updates_only_an_unambiguous_global_placement() {
    use super::targets::{ProjectClient, Selection};

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let source = repo.source("guide").unwrap();
    let record = repo.root.join(".sponzey/global-enrollments.json");
    let codex = repo
        .default_global_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let claude = repo
        .default_global_target(temp.path(), ProjectClient::Claude)
        .unwrap();
    let select = |target| Selection::new(&repo, target, "guide", "guide").unwrap();
    for target in [&codex, &claude] {
        repo.enroll_one(&select(target), "symlink", false).unwrap();
    }
    fs::remove_dir_all(&source).unwrap();
    let path = codex.path("guide").unwrap();
    let relative = "../../main/skills/guide";
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(relative, &path).unwrap();
    let mut expected: serde_json::Value =
        serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    expected["enrollments"][0]["placements"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["targetId"] != codex.id);
    let selected = select(&codex);
    let preview = repo.cleanup_preview(&selected).unwrap();
    assert!(preview.updates_record());
    assert_eq!(preview.destination.to_str(), Some(relative));

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let before = fs::read(&record).unwrap();
        let flags = |flag| {
            assert!(
                Command::new("/usr/bin/chflags")
                    .arg(flag)
                    .arg(&record)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        flags("uchg");
        let result = repo.cleanup_link(&selected, &preview);
        flags("nouchg");
        assert!(result.is_err());
        assert_eq!(fs::read_link(&path).unwrap(), preview.destination);
        assert_eq!(fs::read(&record).unwrap(), before);
    }
    let selected = select(&codex);
    repo.cleanup_link(&selected, &repo.cleanup_preview(&selected).unwrap())
        .unwrap();
    let bytes = fs::read(&record).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        expected
    );
    assert_eq!(
        fs::read_link(claude.path("guide").unwrap()).unwrap(),
        source
    );

    std::os::unix::fs::symlink("../unrelated", &path).unwrap();
    let selected = select(&codex);
    let preview = repo.cleanup_preview(&selected).unwrap();
    assert!(!preview.updates_record());
    repo.cleanup_link(&selected, &preview).unwrap();
    assert_eq!(fs::read(&record).unwrap(), bytes);

    let selected = select(&claude);
    let preview = repo.cleanup_preview(&selected).unwrap();
    assert!(preview.updates_record());
    repo.cleanup_link(&selected, &preview).unwrap();
    let remaining: serde_json::Value = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
    assert_eq!(remaining["enrollments"], serde_json::json!([]));
}

#[test]
fn cleanup_rechecks_a_returned_destination_and_a_returned_source() {
    use super::targets::{ProjectClient, Selection};
    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    let target = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    fs::create_dir_all(&target.root).unwrap();
    let path = target.path("guide").unwrap();
    let missing = temp.path().join("missing");
    std::os::unix::fs::symlink(&missing, &path).unwrap();
    let selected = Selection::new(&repo, &target, "guide", "guide").unwrap();
    let preview = repo.cleanup_preview(&selected).unwrap();
    fs::create_dir(&missing).unwrap();
    assert!(repo.cleanup_link(&selected, &preview).is_err());
    fs::remove_dir(&missing).unwrap();
    fs::create_dir_all(repo.source("guide").unwrap()).unwrap();
    assert!(repo.cleanup_link(&selected, &preview).is_err());
    let selected = Selection::new(&repo, &target, "guide", "guide").unwrap();
    assert!(repo.cleanup_preview(&selected).is_err());
    assert_eq!(fs::read_link(&path).unwrap(), missing);
}

#[test]
fn reconnect_replaces_only_the_selected_broken_link() {
    use super::targets::{ProjectClient, Selection};

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let codex = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let claude = repo
        .default_project_target(temp.path(), ProjectClient::Claude)
        .unwrap();
    for (target, destination) in [(&codex, "../old-codex"), (&claude, "../old-claude")] {
        fs::create_dir_all(&target.root).unwrap();
        std::os::unix::fs::symlink(destination, target.path("guide").unwrap()).unwrap();
    }
    let selected = Selection::new(&repo, &codex, "guide", "guide").unwrap();
    assert!(repo.apply(&selected, "symlink", false).is_err());
    repo.reconnect(&selected, false).unwrap();
    assert_eq!(
        fs::read_link(codex.path("guide").unwrap()).unwrap(),
        repo.source("guide").unwrap()
    );
    assert_eq!(repo.inspect(&codex, "guide").unwrap().state, "Linked");
    assert!(codex.path("guide").unwrap().join("SKILL.md").is_file());
    assert_eq!(
        fs::read_link(claude.path("guide").unwrap())
            .unwrap()
            .to_str(),
        Some("../old-claude")
    );
    let destination = claude.root.join("../old-claude");
    let selected = Selection::new(&repo, &claude, "guide", "guide").unwrap();
    fs::create_dir(&destination).unwrap();
    assert!(repo.reconnect(&selected, false).is_err());
    assert_eq!(
        fs::read_link(claude.path("guide").unwrap())
            .unwrap()
            .to_str(),
        Some("../old-claude")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn reconnect_rolls_back_when_the_global_record_cannot_be_replaced() {
    use super::targets::{ProjectClient, Selection};
    use std::process::Command;

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .default_global_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    let select = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.enroll_one(&select(), "copy", false).unwrap();
    let path = target.path("guide").unwrap();
    fs::remove_dir_all(&path).unwrap();
    std::os::unix::fs::symlink("../vanished", &path).unwrap();
    let record = repo.root.join(".sponzey/global-enrollments.json");
    let before = fs::read(&record).unwrap();
    let flags = |flag| {
        assert!(
            Command::new("/usr/bin/chflags")
                .arg(flag)
                .arg(&record)
                .status()
                .unwrap()
                .success()
        )
    };
    flags("uchg");
    let result = repo.reconnect(&select(), false);
    flags("nouchg");
    assert!(result.is_err());
    assert_eq!(fs::read_link(&path).unwrap().to_str(), Some("../vanished"));
    assert_eq!(fs::read(&record).unwrap(), before);
    repo.reconnect(&select(), false).unwrap();
    assert_eq!(repo.inspect(&target, "guide").unwrap().state, "Linked");
    let updated: serde_json::Value = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
    assert_eq!(
        updated["enrollments"][0]["placements"][0]["applyMode"],
        "symlink"
    );
    assert_eq!(updated["enrollments"][0]["defaultApplyMode"], "copy");
}
#[test]
fn link_diagnosis_keeps_the_relative_destination_after_it_disappears() {
    use super::targets::{LinkTarget, ProjectClient};
    use std::path::Path;

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .default_project_target(temp.path(), ProjectClient::Codex)
        .unwrap();
    fs::create_dir_all(&target.root).unwrap();
    let path = target.path("guide").unwrap();
    let destination = Path::new("../../main/skills/guide");
    std::os::unix::fs::symlink(destination, &path).unwrap();
    let installed = repo.inspect(&target, "guide").unwrap();
    assert_eq!(installed.state, "Linked");
    assert_eq!(installed.link.unwrap().target, LinkTarget::Exists);

    let original = repo.source("guide").unwrap();
    let displaced = temp.path().join("displaced");
    fs::rename(&original, &displaced).unwrap();
    let installed = repo.inspect(&target, "guide").unwrap();
    assert_eq!(installed.state, "Broken link");
    let diagnosis = installed.link.unwrap();
    assert_eq!(diagnosis.installation_path, path);
    assert_eq!(diagnosis.destination.as_deref(), Some(destination));
    assert_eq!(diagnosis.target, LinkTarget::Missing);
    assert_eq!(fs::read_link(&path).unwrap(), destination);

    fs::rename(displaced, original).unwrap();
    let installed = repo.inspect(&target, "guide").unwrap();
    assert_eq!(installed.state, "Linked");
    assert_eq!(installed.link.unwrap().target, LinkTarget::Exists);
}

#[test]
fn link_diagnosis_reports_a_symlink_cycle_as_unverified() {
    use super::targets::{LinkTarget, ProjectClient};

    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    let target = repo
        .default_project_target(temp.path(), ProjectClient::Claude)
        .unwrap();
    fs::create_dir_all(&target.root).unwrap();
    let path = target.path("looped").unwrap();
    std::os::unix::fs::symlink(&path, &path).unwrap();
    let installed = repo.inspect(&target, "looped").unwrap();
    assert_eq!(installed.state, "Link target unverified");
    let diagnosis = installed.link.unwrap();
    assert_eq!(diagnosis.destination.as_deref(), Some(path.as_path()));
    assert_eq!(diagnosis.target, LinkTarget::Unknown);
}

#[test]
fn snapshot_compare_restore_and_move_are_bound_to_current_contents() {
    use super::targets::Selection;
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .targets(Some(&tmp.path().join("a/api")))
        .unwrap()
        .remove(0);
    let selection = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.apply(&selection(), "copy", false).unwrap();
    let guide = target.root.join("guide/guide.md");
    fs::write(&guide, "saved").unwrap();
    let snapshot = repo.backup(&selection(), "first").unwrap();
    fs::write(&guide, "edited").unwrap();
    assert_eq!(
        snapshot
            .compare(&repo, &selection())
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["Modified · guide.md"]
    );
    snapshot.restore(&repo, &selection(), false).unwrap();
    assert_eq!(fs::read_to_string(&guide).unwrap(), "saved");
    assert!(repo.transfer(&selection(), "guide", true).is_err());
    assert!(guide.exists());
    repo.transfer(&selection(), "saved-guide", true).unwrap();
    assert!(!guide.exists());
    assert_eq!(
        fs::read_to_string(repo.source("saved-guide").unwrap().join("guide.md")).unwrap(),
        "saved"
    );
}

#[test]
fn rename_keeps_identity_and_closed_links_wait_for_sync() {
    use super::{rename::Rename, targets::Selection};
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let a = repo
        .targets(Some(&tmp.path().join("a/api")))
        .unwrap()
        .remove(0);
    let b = repo
        .targets(Some(&tmp.path().join("b/api")))
        .unwrap()
        .remove(1);
    for (t, mode) in [(&a, "copy"), (&b, "symlink")] {
        repo.apply(
            &Selection::new(&repo, t, "guide", "guide").unwrap(),
            mode,
            false,
        )
        .unwrap();
    }
    let rename = Rename::observe(&repo, "guide", std::slice::from_ref(&a)).unwrap();
    rename.run(&repo, "atlas").unwrap();
    assert_eq!(repo.source_id("atlas").unwrap(), "guide");
    assert!(
        fs::read_to_string(repo.source("atlas").unwrap().join("SKILL.md"))
            .unwrap()
            .contains("\nname: atlas\n")
    );
    assert!(!a.root.join("guide").exists());
    assert_eq!(repo.inspect(&a, "atlas").unwrap().state, "In sync");
    assert_eq!(
        repo.inspect(&b, "guide").unwrap().state,
        "Name sync pending"
    );
    let pending = Selection::new(&repo, &b, "guide", "atlas").unwrap();
    repo.apply(&pending, "symlink", false).unwrap();
    assert_eq!(
        b.root.join("atlas").canonicalize().unwrap(),
        repo.source("atlas").unwrap()
    );
}

#[test]
fn rename_previews_normal_and_modified_placements_before_changing_anything() {
    use super::{
        rename::Rename,
        targets::{ProjectClient, Selection},
    };
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let source = repo.source("guide").unwrap();
    fs::write(source.join("notes.md"), "original").unwrap();
    let global = repo
        .default_global_target(tmp.path(), ProjectClient::Codex)
        .unwrap();
    let a = repo
        .default_project_target(&tmp.path().join("a"), ProjectClient::Codex)
        .unwrap();
    let b = repo
        .default_project_target(&tmp.path().join("b"), ProjectClient::Claude)
        .unwrap();
    for (target, mode) in [(&global, "copy"), (&a, "copy"), (&b, "symlink")] {
        repo.apply(
            &Selection::new(&repo, target, "guide", "guide").unwrap(),
            mode,
            false,
        )
        .unwrap();
    }
    let a_notes = a.path("guide").unwrap().join("notes.md");
    fs::write(&a_notes, "local edit").unwrap();
    let targets = [global.clone(), a.clone()];
    let rename = Rename::observe(&repo, "guide", &targets).unwrap();
    let impact = rename.impact(&repo, "atlas").unwrap();
    assert_eq!(impact.len(), 2);
    assert_eq!(impact[0].old_path, global.path("guide").unwrap());
    assert_eq!(impact[0].new_path, global.path("atlas").unwrap());
    assert_eq!(impact[0].deferred_reason, None);
    assert_eq!(impact[1].deferred_reason, Some("Copy changed"));
    drop(rename);
    assert!(source.is_dir());
    assert_eq!(fs::read_to_string(&a_notes).unwrap(), "local edit");
    assert_eq!(fs::read_link(b.path("guide").unwrap()).unwrap(), source);

    let rename = Rename::observe(&repo, "guide", &targets).unwrap();
    assert_eq!(rename.run(&repo, "atlas").unwrap(), 1);
    assert!(!source.exists());
    assert_eq!(repo.source_id("atlas").unwrap(), "guide");
    assert_eq!(repo.inspect(&global, "atlas").unwrap().state, "In sync");
    assert_eq!(fs::read_to_string(a_notes).unwrap(), "local edit");
    assert_eq!(
        repo.inspect(&b, "guide").unwrap().state,
        "Name sync pending"
    );
}

#[test]
fn failed_index_write_retains_target_and_retry_commits_once() {
    use super::targets::Selection;
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let target = repo
        .targets(Some(&tmp.path().join("a/api")))
        .unwrap()
        .remove(0);
    let selection = || Selection::new(&repo, &target, "guide", "guide").unwrap();
    repo.apply(&selection(), "copy", false).unwrap();
    let dir = repo.root.join(".sponzey");
    let index = dir.join("index.json");
    let mut data = super::disk::json_file(&index).unwrap();
    data["fromManager"] = serde_json::json!({"preserve":1});
    super::disk::write_json(&index, &data).unwrap();
    let target_before = super::disk::stamp(&target.path("guide").unwrap()).unwrap();
    let permission = dir.metadata().unwrap().permissions();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let failed = repo.transfer(&selection(), "recovered", true);
    fs::set_permissions(&dir, permission).unwrap();
    let reason = failed.unwrap_err().to_string();
    assert!(reason.contains("index.json"), "{reason}");
    assert_eq!(
        super::disk::stamp(&target.path("guide").unwrap()).unwrap(),
        target_before
    );
    assert!(!repo.source("recovered").unwrap().exists());
    assert_eq!(super::disk::json_file(&index).unwrap(), data);
    repo.transfer(&selection(), "recovered", true).unwrap();
    let next = repo.index().unwrap().unwrap();
    assert_eq!(next["fromManager"], data["fromManager"]);
    assert_eq!(next["sources"].as_array().unwrap().len(), 2);
    assert!(!target.path("guide").unwrap().exists());
}

#[test]
fn move_rolls_back_after_enrollment_write_and_retains_a_blocked_restore() {
    use super::{
        disk,
        targets::{ProjectClient, Selection},
    };

    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let repo = Repository::at(&base.join("repo")).unwrap();
    repo.create("guide").unwrap();
    let home = base.join("home");
    let codex = repo
        .default_global_target(&home, ProjectClient::Codex)
        .unwrap();
    let claude = repo
        .default_global_target(&home, ProjectClient::Claude)
        .unwrap();
    let select = |target| Selection::new(&repo, target, "guide", "guide").unwrap();
    repo.enroll(&[select(&codex), select(&claude)], "copy", false)
        .unwrap();
    let install = codex.path("guide").unwrap();
    let other = claude.path("guide").unwrap();
    let enrolled = repo.root.join(".sponzey/global-enrollments.json");
    let index = repo.root.join(".sponzey/index.json");
    let destination = repo.source("moved").unwrap();
    fs::write(
        install.join("notes.md"),
        "notes available only in the installation",
    )
    .unwrap();
    let installed_before = disk::stamp(&install).unwrap();
    let other_before = disk::stamp(&other).unwrap();
    let index_before = fs::read(&index).unwrap();
    let enrolled_before = fs::read(&enrolled).unwrap();

    for block_restore in [false, true] {
        let (install, enrolled, destination) =
            (install.clone(), enrolled.clone(), destination.clone());
        let blocked_path = install.clone();
        disk::AFTER_APPLY.with(|hook| {
            hook.replace(Some(Box::new(move |path| {
                if path == enrolled {
                    assert_eq!(
                        fs::read_to_string(destination.join("notes.md")).unwrap(),
                        "notes available only in the installation"
                    );
                    assert!(!install.exists());
                    if block_restore {
                        fs::create_dir(&install)?;
                        fs::write(install.join("external.md"), "external replacement")?;
                    }
                    return Err("Simulated failure after writing enrollment".into());
                }
                Ok(())
            })))
        });

        let failure = repo
            .transfer(&select(&codex), "moved", true)
            .unwrap_err()
            .to_string();
        assert!(failure.contains("Simulated failure after writing enrollment"));
        assert!(!repo.source("moved").unwrap().exists());
        assert_eq!(fs::read(&index).unwrap(), index_before);
        assert_eq!(
            fs::read(repo.root.join(".sponzey/global-enrollments.json")).unwrap(),
            enrolled_before
        );
        assert_eq!(disk::stamp(&other).unwrap(), other_before);
        if block_restore {
            assert_eq!(
                fs::read_to_string(blocked_path.join("external.md")).unwrap(),
                "external replacement"
            );
            let recovery = fs::read_dir(blocked_path.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.join("prior/notes.md").is_file())
                .expect("original installation retained for recovery");
            assert!(failure.contains(recovery.to_str().unwrap()), "{failure}");
            assert_eq!(
                disk::stamp(&recovery.join("prior")).unwrap(),
                installed_before
            );
            println!(
                "Recovery location verified at {} with preserved original files",
                recovery.display()
            );
        } else {
            assert_eq!(disk::stamp(&blocked_path).unwrap(), installed_before);
        }
    }
}

#[test]
fn group_rolls_back_earlier_files_if_a_later_replacement_fails() {
    use super::disk::{Change, commit, stamp};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("entry");
    fs::write(&path, "old").unwrap();
    let mut a = Change::new(&path, stamp(&path).unwrap()).unwrap();
    let mut b = Change::new(&path, stamp(&path).unwrap()).unwrap();
    fs::write(a.staged(), "next").unwrap();
    fs::write(b.staged(), "conflict").unwrap();
    assert!(commit(vec![a, b]).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "old");
}

#[test]
fn source_change_broken_link_and_unmanaged_conflict_remain_distinct() {
    use super::targets::Selection;
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&tmp.path().join("repo")).unwrap();
    repo.create("guide").unwrap();
    let targets = repo.targets(Some(&tmp.path().join("project"))).unwrap();
    let observe = |n: usize| Selection::new(&repo, &targets[n], "guide", "guide").unwrap();
    repo.apply(&observe(0), "copy", false).unwrap();
    repo.apply(&observe(1), "symlink", false).unwrap();
    let manifest = repo.source("guide").unwrap().join("SKILL.md");
    fs::write(&manifest, "# Missing fields").unwrap();
    assert_eq!(
        repo.inspect(&targets[0], "guide").unwrap().state,
        "Source changed"
    );
    let old = super::disk::stamp(&targets[0].path("guide").unwrap()).unwrap();
    assert!(
        repo.apply(&observe(0), "copy", false)
            .unwrap_err()
            .to_string()
            .contains("High")
    );
    assert_eq!(
        super::disk::stamp(&targets[0].path("guide").unwrap()).unwrap(),
        old
    );
    repo.apply(&observe(0), "copy", true).unwrap();
    assert_eq!(repo.inspect(&targets[0], "guide").unwrap().state, "In sync");
    fs::remove_file(
        targets[0]
            .path("guide")
            .unwrap()
            .join(".sponzey-applied.json"),
    )
    .unwrap();
    assert_eq!(
        repo.inspect(&targets[0], "guide").unwrap().state,
        "Unmanaged · name conflict"
    );
    assert!(repo.apply(&observe(0), "copy", true).is_err());
    fs::rename(repo.source("guide").unwrap(), tmp.path().join("displaced")).unwrap();
    assert_eq!(
        repo.inspect(&targets[1], "guide").unwrap().state,
        "Broken link"
    );
}

use serde_json::json;
use std::fs;

#[test]
fn source_operations_round_trip_and_reject_partial_or_changed_sources() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repository::at(&temp.path().join("main")).unwrap();
    repo.create("new-skill").unwrap();
    let original = repo.source("new-skill").unwrap();
    fs::write(original.join("guide.md"), "한글").unwrap();
    let archive = temp.path().join("skill.json");
    repo.export("new-skill", &archive).unwrap();
    repo.import_archive(&archive, "copy").unwrap();
    let copy = repo.source("copy").unwrap();
    assert_eq!(fs::read_to_string(copy.join("guide.md")).unwrap(), "한글");
    assert!(repo.create("copy").is_err());
    let stamp = repo.deletion_stamp("copy").unwrap();
    fs::write(copy.join("guide.md"), "Changed elsewhere").unwrap();
    assert!(repo.delete_source("copy", &stamp).is_err());
    assert!(copy.exists());
    repo.delete_source("copy", &repo.deletion_stamp("copy").unwrap())
        .unwrap();
    assert!(!copy.exists() && original.exists());
    let bad = temp.path().join("bad.json");
    fs::write(
        &bad,
        json!({"format":"sponzey-skill-archive-v1","files":{"../outside":"bad","SKILL.md":"ok"}})
            .to_string(),
    )
    .unwrap();
    assert!(repo.import_archive(&bad, "partial").is_err());
    assert!(!repo.source("partial").unwrap().exists());
    assert!(!temp.path().join("outside").exists());
}
