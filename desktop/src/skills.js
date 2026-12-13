import { invoke } from "@tauri-apps/api/core";
import { createSkillSourceViewer } from "./skill-source.js";
import { addActionGroup, closeActionMenu, createActionMenu, decorateButton, describeButton } from "./controls.js";

const clients = { codex: "Codex", claude: "Claude Code" };
const modeLabel = (mode) => mode === "symlink" ? "Symbolic link" : "Copy";
const conversionLabels = {
  convertToLink: "Convert to symbolic link",
  convertToCopy: "Convert to copy",
};
const linkTargetLabels = { exists: "Exists", missing: "Missing", unknown: "Could not verify" };

function linkDetails(name, link, expanded) {
  const details = document.createElement("details");
  details.className = "skill-link-details";
  details.open = expanded;
  const summary = document.createElement("summary");
  summary.textContent = "Link details";
  summary.setAttribute("aria-label", `Link details · ${name}`);
  const fields = document.createElement("dl");
  for (const [label, value] of [
    ["Installation path", link.installation_path],
    ["Stored destination", link.destination ?? "Unavailable"],
    ["Destination status", linkTargetLabels[link.target]],
  ]) {
    const term = document.createElement("dt");
    term.textContent = label;
    const description = document.createElement("dd");
    description.textContent = value;
    fields.append(term, description);
  }
  details.append(summary, fields);
  return details;
}

export function createSkillsPanel({ id, path }, chooseRepository, switchProfile,
  { createSkill, importLocalSkill, importSkillArchive, importGithubSkill, exportSkillArchive, diagnostics, chooseTargetDirectory } = {}) {
  const sourceViewer = id == null
    ? createSkillSourceViewer(document.getElementById("skill-source-dialog"), invoke)
    : null;
  const panel = document.createElement("section");
  panel.className = "skills-panel";
  panel.hidden = true;
  panel.setAttribute("aria-label", id == null ? "Global installations" : "Project skills");
  const toolbar = document.createElement("div");
  toolbar.className = "skills-toolbar skill-target-toolbar";
  const context = document.createElement("p");
  const repositoryToolbar = document.createElement("div");
  repositoryToolbar.className = "skills-toolbar skill-source-toolbar";
  const repositoryPath = document.createElement("p");
  const repositoryButton = document.createElement("button");
  repositoryButton.textContent = "Main Repository…";
  repositoryButton.disabled = true;
  const profileLabel = document.createElement("label");
  profileLabel.textContent = "Profile ";
  const profile = document.createElement("select");
  profile.add(new Option("Personal", "personal"));
  profile.add(new Option("Work", "work"));
  profile.disabled = true;
  profileLabel.append(profile);
  repositoryToolbar.append(profileLabel);
  const sourceActions = [];
  for (const [label, action, resultVerb] of [
    ["Create skill…", createSkill, "Created"],
    ["Import local skill…", importLocalSkill, "Imported"],
    ["Import skill archive…", importSkillArchive, "Imported"],
    ["Import from GitHub…", importGithubSkill, "Imported"],
  ]) {
    if (!action) continue;
    const button = document.createElement("button");
    button.textContent = label;
    button.disabled = true;
    sourceActions.push({ button, action, resultVerb });
  }
  const sourceMenu = sourceActions.length ? createActionMenu("Add skill ▾", { name: "Add skill" }) : null;
  if (sourceMenu) {
    addActionGroup(sourceMenu.popover, "", ...sourceActions.map(({ button }) => button));
    repositoryToolbar.append(sourceMenu.container);
  }
  const repositoryError = document.createElement("p");
  repositoryError.className = "skills-status";
  repositoryError.setAttribute("role", "status");
  const clientLabel = document.createElement("label");
  clientLabel.textContent = "Client ";
  const client = document.createElement("select");
  for (const [value, label] of Object.entries(clients)) {
    client.add(new Option(label, value));
  }
  clientLabel.append(client);
  const refreshButton = document.createElement("button");
  decorateButton(refreshButton, "refresh", "Refresh");
  const recoveryButton = document.createElement("button");
  recoveryButton.textContent = "Recover from backup…";
  recoveryButton.disabled = true;
  toolbar.append(clientLabel);
  const targetLabel = document.createElement("label");
  targetLabel.textContent = "Installation folder ";
  const targetSelect = document.createElement("select");
  targetSelect.disabled = true;
  targetLabel.append(targetSelect);
  const addTarget = document.createElement("button");
  addTarget.textContent = "Add installation folder…";
  addTarget.disabled = true;
  const unregisterTarget = document.createElement("button");
  unregisterTarget.textContent = "Unregister installation folder…";
  unregisterTarget.hidden = true;
  if (chooseTargetDirectory) toolbar.append(targetLabel);
  const environment = createActionMenu("Skill settings", { icon: "more", name: "Skill settings" });
  addActionGroup(environment.popover, "Main Repository", repositoryPath, repositoryButton);
  if (chooseTargetDirectory) {
    unregisterTarget.className = "menu-danger";
    addActionGroup(environment.popover, "Installation folder", context, addTarget, unregisterTarget);
  } else {
    toolbar.append(context);
  }
  addActionGroup(environment.popover, "Backups", recoveryButton);
  toolbar.append(refreshButton, environment.container);
  const status = document.createElement("p");
  status.className = "skills-status";
  status.setAttribute("role", "status");
  const confirmation = document.createElement("section");
  confirmation.className = "skills-toolbar";
  confirmation.hidden = true;
  confirmation.setAttribute("aria-label", "Confirm skill change");
  const comparison = document.createElement("section");
  comparison.hidden = true;
  comparison.setAttribute("aria-label", "Compare backups");
  const rows = document.createElement("ul");
  rows.className = "skill-rows";
  panel.append(repositoryToolbar, repositoryError, toolbar, status, confirmation, comparison, rows);
  let generation = 0;
  let pending;
  let repositoryInfo;
  let inventory;
  let changingSource = false;
  let selectedTarget;
  let targetContext;

  function updateSourceButtons() {
    for (const { button } of sourceActions) button.disabled = changingSource || !repositoryInfo?.path.Ok;
  }

  function lockRows(locked) {
    for (const button of rows.querySelectorAll("button")) button.disabled = locked;
    const targetAvailable = inventory && inventory.target_available !== false;
    recoveryButton.disabled = locked || !targetAvailable;
    addTarget.disabled = locked || !targetAvailable;
    unregisterTarget.disabled = locked || !inventory?.registered_path;
    unregisterTarget.hidden = !inventory?.registered_path;
  }

  function cancel(token) {
    void invoke("skills_cancel", { id, token }).catch(console.error);
  }

  function leave() {
    if (panel.querySelector(":popover-open")?.hidePopover) closeActionMenu();
    generation++;
    inventory = undefined;
    sourceViewer?.close();
    diagnostics?.leave(id ?? null);
    void invoke("skills_leave", { id, generation }).catch(console.error);
    pending = undefined;
    confirmation.hidden = true;
    confirmation.replaceChildren();
    comparison.hidden = true;
    comparison.replaceChildren();
    lockRows(false);
  }

  async function refresh(notice = "", expandedLink, backups) {
    leave();
    const request = generation;
    context.textContent = path ?? "";
    status.textContent = "Loading skills…";
    rows.replaceChildren();
    profile.disabled = true;
    targetSelect.disabled = true;
    repositoryButton.disabled = true;
    repositoryInfo = undefined;
    updateSourceButtons();
    try {
      const repository = await invoke("skills_repository");
      if (request !== generation) return;
      repositoryInfo = repository;
      profile.value = repository.profile;
      profile.disabled = false;
      repositoryPath.textContent = `${repository.path.Ok ?? repository.path.Err}${
        repository.overridden ? " · Set by BURIM_SKILLS_REPOSITORY" : ""
      }`;
      repositoryButton.disabled = repository.overridden;
      repositoryError.textContent = repository.overridden ? "Main Repository is set by BURIM_SKILLS_REPOSITORY." : "";
      updateSourceButtons();
      const contextKey = JSON.stringify([repository.profile, repository.path.Ok, client.value]);
      if (targetContext !== contextKey) selectedTarget = undefined;
      targetContext = contextKey;
    } catch (error) {
      if (request !== generation) return;
      repositoryError.textContent = String(error);
      repositoryPath.textContent = String(error);
    }
    try {
      const info = await invoke("skills_list", {
        id, client: client.value, generation: request, targetPath: selectedTarget,
      });
      if (request !== generation) return;
      inventory = info;
      lockRows(false);
      if (chooseTargetDirectory) {
        targetSelect.replaceChildren();
        for (const [index, folder] of (info.target_paths ?? []).entries()) {
          targetSelect.add(new Option(index === 0 ? `Default · ${folder}` : folder, folder));
        }
        targetSelect.value = info.target_path;
        targetSelect.disabled = !info.target_paths?.length;
      }
      context.textContent = info.target_path;
      status.textContent = [notice, ...info.diagnostics,
        info.skills.length || info.target_available === false
          ? "" : "No skills in this repository or installation directory."].filter(Boolean).join("\n");
      for (const skill of info.skills) {
        const row = document.createElement("li");
        row.className = "skill-row";
        const name = document.createElement("strong");
        name.textContent = skill.name;
        const detail = document.createElement("span");
        detail.className = "skill-row-status";
        const mode = skill.mode === "symlink" ? "Symbolic link" : skill.mode === "copy" ? "Copy" : "";
        detail.textContent = [skill.source && "Source available", mode, skill.state,
          skill.name_sync && `New source name ${skill.name_sync}`].filter(Boolean).join(" · ");
        const summary = document.createElement("div");
        summary.className = "skill-row-summary";
        summary.append(name, detail);
        row.append(summary);
        const source = [];
        const install = [];
        const backups = [];
        const removals = [];
        const modes = [];
        let primary;
        if (sourceViewer && skill.source) {
          const button = document.createElement("button");
          button.textContent = "View source";
          button.setAttribute("aria-label", `View source · ${skill.name}`);
          button.addEventListener("click", () => sourceViewer.open(skill.name, info));
          source.push(button);
          if (diagnostics) {
            const diagnose = document.createElement("button");
            diagnose.textContent = "Diagnose source";
            diagnose.setAttribute("aria-label", `Diagnose source · ${skill.name}`);
            diagnose.addEventListener("click", () => {
              if (!diagnose.disabled && inventory === info) {
                void diagnostics.openSource(skill.name, info, sourceViewer.open);
              }
            });
            source.push(diagnose);
          }
          const rename = document.createElement("button");
          rename.textContent = "Rename source…";
          rename.setAttribute("aria-label", `Rename source · ${skill.name}`);
          rename.addEventListener("click", () => renameSource(skill.name, info));
          source.push(rename);
          if (exportSkillArchive) {
            const exportButton = document.createElement("button");
            exportButton.textContent = "Export archive…";
            exportButton.setAttribute("aria-label", `Export archive… · ${skill.name}`);
            exportButton.addEventListener("click", () => saveArchive(exportButton, skill.name, info));
            source.push(exportButton);
          }
          const deleteButton = document.createElement("button");
          deleteButton.textContent = "Delete source…";
          deleteButton.setAttribute("aria-label", `Delete source… · ${skill.name}`);
          deleteButton.addEventListener("click", () => {
            if (!deleteButton.disabled && inventory === info) void deleteSource(skill.name, info);
          });
          removals.push(deleteButton);
        }
        if (diagnostics && skill.state !== "Not installed") {
          const diagnose = document.createElement("button");
          diagnose.textContent = "Diagnose installation";
          diagnose.setAttribute("aria-label", `Diagnose installation · ${skill.name}`);
          diagnose.addEventListener("click", () => {
            if (diagnose.disabled || inventory !== info) return;
            const request = {
              id: id ?? null, client: client.value, name: skill.name, generation,
              revision: info.revision, repository: info.repository, targetPath: info.target_path,
            };
            void diagnostics.openInstallation(request, id == null ? "Global" : "Workspace", clients[request.client]);
          });
          install.push(diagnose);
        }
        const actions = [];
        if (skill.codex_invocation) actions.push(["copyInvocation", "Copy Codex invocation"]);
        if (skill.install) actions.push(["install", "Install copy"], ["installLink", "Install symbolic link"]);
        if (skill.sync) actions.push(["syncCopy", "Sync copy"]);
        if (skill.conversion) actions.push([skill.conversion, conversionLabels[skill.conversion]]);
        if (skill.name_sync) actions.push(["applyName", "Apply new name"]);
        if (skill.reconnect) actions.push(["reconnectLink", "Reconnect link"]);
        if (skill.cleanup) actions.push(["cleanupLink", "Clean up broken link"]);
        if (skill.backup) actions.push(
          ["copyToSource", "Copy installation to source…"],
          ["moveToSource", "Move installation to source…"],
          ["backup", "Back up copy…"],
          ["compare", "Compare backups…"],
        );
        if (skill.remove) actions.push(["remove", mode === "Copy" ? "Remove copy" : "Remove symbolic link"]);
        for (const [action, label] of actions) {
          const button = document.createElement("button");
          button.textContent = label;
          button.setAttribute("aria-label", `${button.textContent} · ${skill.name}`);
          button.addEventListener("click", () => {
            if (button.disabled || inventory !== info) return;
            if (action === "copyInvocation") {
              void copyInvocation(skill.name, info);
            } else if (action === "copyToSource") void copyInstallationToSource(skill.name, info);
            else if (action === "moveToSource") moveInstallationToSource(skill.name, info);
            else if (action === "backup") backupCopy(skill.name, info);
            else if (action === "compare") compareBackups(skill.name, info);
            else prepare(skill.name, action, label, info);
          });
          if (action === "install" || action === "installLink") modes.push(button);
          else if (action === "applyName" || (action === "syncCopy" && !skill.name_sync)) primary = button;
          else if (["copyToSource", "moveToSource", "backup", "compare"].includes(action)) backups.push(button);
          else if (["remove", "cleanupLink"].includes(action)) removals.push(button);
          else install.push(button);
        }
        let link;
        if (skill.link) {
          link = linkDetails(skill.name, skill.link, skill.name === expandedLink);
          if (skill.state !== "Broken link") {
            link.hidden = !link.open;
            const showLink = document.createElement("button");
            showLink.textContent = "Link details";
            showLink.setAttribute("aria-label", `Link details · ${skill.name}`);
            showLink.addEventListener("click", () => {
              if (inventory !== info) return;
              link.hidden = false;
              link.open = true;
              link.firstElementChild.focus();
            });
            link.addEventListener("toggle", () => {
              if (!link.open) {
                link.hidden = true;
                menu?.trigger.focus();
              }
            });
            install.push(showLink);
          }
        }
        if (modes.length) {
          const chooser = createActionMenu("Install…", { name: `Install · ${skill.name}` });
          describeButton(chooser.trigger, `Install · ${skill.name}`);
          addActionGroup(chooser.popover, "Installation method", ...modes);
          row.append(chooser.container);
        } else if (primary) {
          row.append(primary);
        } else if (link && skill.state === "Broken link") {
          link.className += " skill-link-primary";
        }
        const menu = source.length || install.length || backups.length || removals.length
          ? createActionMenu("More actions", { icon: "more", name: `More actions · ${skill.name}` })
          : null;
        if (menu) {
          for (const removal of removals) removal.className = "menu-danger";
          addActionGroup(menu.popover, "Source", ...source);
          addActionGroup(menu.popover, "Installation", ...install);
          addActionGroup(menu.popover, "Backups and sources", ...backups);
          addActionGroup(menu.popover, "Removal", ...removals);
          row.append(menu.container);
        }
        if (link) row.append(link);
        rows.append(row);
      }
      if (backups?.recovery) {
        await recoverFromBackup();
      } else if (backups && info.skills.some((skill) => skill.name === backups.name && skill.backup)) {
        await compareBackups(backups.name, info, backups.backupName);
      }
    } catch (error) {
      if (request === generation) status.textContent = [notice, String(error)].filter(Boolean).join("\n");
    }
  }

  async function copyInvocation(name, info) {
    const request = {
      id, client: client.value, name, generation,
      revision: info.revision, repository: info.repository, targetPath: info.target_path,
    };
    lockRows(true);
    try {
      await invoke("skills_copy_codex_invocation", { request });
      if (inventory === info) status.textContent = `Copied Codex invocation for ${name}.`;
    } catch (error) {
      if (inventory === info) await refresh(String(error));
    } finally {
      if (inventory === info) lockRows(false);
    }
  }

  async function commit(request, token, notice, reload, onSuccess) {
    pending = undefined;
    confirmation.hidden = true;
    status.textContent = "Applying skill change…";
    try {
      await invoke("skills_commit", { id, token });
      if (request === generation) {
        onSuccess?.();
        await reload(notice);
      }
    } catch (error) {
      if (request === generation) await reload(String(error));
    }
  }

  function confirm(request, token, text, label, notice, { destructive = false, expandedLink, backups, onSuccess } = {}) {
    pending = token;
    const reload = (feedback) => refresh(feedback, expandedLink, backups);
    const abort = document.createElement("button");
    abort.textContent = "Cancel";
    abort.addEventListener("click", () => {
      if (request === generation && pending === token) void reload();
    });
    const accept = document.createElement("button");
    accept.className = destructive ? "danger" : "primary";
    accept.textContent = label;
    accept.addEventListener("click", () => {
      if (request === generation && pending === token) void commit(request, token, notice, reload, onSuccess);
    });
    confirmation.replaceChildren(text, abort, accept);
    confirmation.hidden = false;
    status.textContent = "";
    abort.focus();
  }

  function askName(prompt, previewLabel, initial, inspect) {
    const request = generation;
    lockRows(true);
    const label = document.createElement("label");
    label.textContent = prompt + " ";
    const input = document.createElement("input");
    input.value = initial;
    label.append(input);
    const preview = document.createElement("button");
    preview.textContent = previewLabel;
    const abort = document.createElement("button");
    abort.textContent = "Cancel";
    abort.addEventListener("click", () => refresh());
    confirmation.replaceChildren(label, preview, abort);
    confirmation.hidden = false;
    status.textContent = "";
    input.focus();

    async function inspectName() {
      if (preview.disabled || request !== generation) return;
      preview.disabled = true;
      input.disabled = true;
      try {
        const { token, lines, confirmLabel, notice, destructive } = await inspect(input.value, request);
        if (request !== generation) return cancel(token);
        const text = document.createElement("p");
        text.className = "skill-change-preview";
        text.textContent = lines.join("\n");
        confirm(request, token, text, confirmLabel, notice, { destructive });
      } catch (error) {
        if (request === generation) {
          status.textContent = String(error);
          input.disabled = false;
          preview.disabled = false;
          input.focus();
        }
      }
    }
    preview.addEventListener("click", inspectName);
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        void inspectName();
      }
    });
  }

  function renameSource(name, { revision, repository }) {
    askName("New skill name", "Preview rename", name, async (newName, request) => {
      const result = await invoke("skills_preview_rename", {
        name, newName, revision, repository, generation: request,
      });
      return {
        token: result.token,
        lines: [
          `Source ${result.old_path} → ${result.new_path}`,
          ...result.impact.map((item) => {
            const placement = `${clients[item.client]} · ${modeLabel(item.mode)} · ${item.old_path} → ${item.new_path}`;
            return item.deferred_reason
              ? `Review separately (${item.deferred_reason}) · ${placement}`
              : `Will rename · ${placement}`;
          }),
          "Reopen closed workspaces to review pending installations.",
        ],
        confirmLabel: "Confirm rename",
        notice: `Renamed ${name} to ${newName}.`,
      };
    });
  }

  async function deleteSource(name, { repository, revision }) {
    const request = generation;
    lockRows(true);
    status.textContent = "Checking source…";
    try {
      const { token, source_path, profile } = await invoke("skills_preview_source_deletion", {
        name, repository, revision, generation: request,
      });
      if (request !== generation) return cancel(token);
      const details = document.createElement("p");
      details.className = "skill-change-preview";
      details.textContent = [
        `Delete source ${name} · ${profile}`,
        source_path,
        "Permanently deletes the source folder and all its files, including any registered entry for global installation.",
        "Installed copies stay on disk. Existing symbolic links to this source will become broken.",
      ].join("\n");
      confirm(request, token, details, "Confirm deletion", `Deleted source ${name}.`, { destructive: true });
    } catch (error) {
      if (request === generation) await refresh(String(error));
    }
  }

  function backupCopy(name, { revision, repository, profile: selectedProfile, target_path: target }) {
    const selectedClient = client.value;
    const scope = id == null ? "Global" : "Workspace";
    askName("Backup name", "Preview backup", "", async (backupName, request) => {
      const result = await invoke("skills_preview_backup", {
        request: {
          id, client: selectedClient, name, revision, repository,
          targetPath: target, generation: request,
        },
        backupName,
      });
      return {
        token: result.token,
        lines: [
          `Back up ${name} · ${selectedProfile} · ${scope} · ${clients[selectedClient]}`,
          `Installation  ${result.installation_path}`,
          `Backup  ${result.backup_path}`,
        ],
        confirmLabel: "Confirm backup",
        notice: `Backed up ${name} as ${backupName}.`,
      };
    });
  }

  function moveInstallationToSource(name, { revision, repository, profile: selectedProfile, target_path: targetPath }) {
    const selectedClient = client.value;
    askName("New source name", "Preview move", "", async (sourceName, generation) => {
      const request = { id, client: selectedClient, name, revision, repository, targetPath, generation };
      const result = await invoke("skills_preview_installation_move", { request, sourceName });
      return {
        token: result.token,
        lines: [
          `Move ${name} · ${selectedProfile} · ${clients[selectedClient]}`,
          `Create source  ${result.source_path}`,
          `Remove installation  ${result.installation_path}`,
        ],
        confirmLabel: "Move and remove installation",
        notice: `Moved ${name} to ${result.source_path}.`,
        destructive: true,
      };
    });
  }

  async function copyInstallationToSource(name, { revision, repository, profile: selectedProfile, target_path: targetPath }) {
    const request = { id, client: client.value, name, revision, repository, targetPath, generation };
    lockRows(true);
    status.textContent = "Checking installation…";
    try {
      const { token, installation_path } = await invoke("skills_prepare_installation_copy", { request });
      if (request.generation !== generation) return cancel(token);
      pending = token;

      const details = document.createElement("p");
      details.className = "skill-change-preview";
      details.textContent = [
        `Copy ${name} · ${selectedProfile} · ${clients[request.client]}`,
        `Installation  ${installation_path}`,
        `Main Repository  ${repository}`,
      ].join("\n");
      const label = document.createElement("label");
      label.textContent = "New source name ";
      const input = document.createElement("input");
      label.append(input);
      const abort = document.createElement("button");
      abort.textContent = "Cancel";
      const accept = document.createElement("button");
      accept.className = "primary";
      accept.textContent = "Copy as source";
      const current = () => request.generation === generation && pending === token;
      abort.addEventListener("click", () => {
        if (current() && !abort.disabled) void refresh();
      });

      async function submit() {
        if (!current() || accept.disabled) return;
        const sourceName = input.value;
        input.disabled = abort.disabled = accept.disabled = true;
        status.textContent = "Copying installation…";
        try {
          const destination = await invoke("skills_copy_installation_to_source", { request, token, sourceName });
          if (current()) await refresh(`Copied ${name} to ${destination}.`);
        } catch (error) {
          if (current()) {
            status.textContent = String(error);
            input.disabled = abort.disabled = accept.disabled = false;
            input.focus();
          }
        }
      }
      accept.addEventListener("click", submit);
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && !event.isComposing) {
          event.preventDefault();
          void submit();
        }
      });
      confirmation.replaceChildren(details, label, abort, accept);
      confirmation.hidden = false;
      status.textContent = "";
      input.focus();
    } catch (error) {
      if (request.generation === generation) {
        status.textContent = String(error);
        lockRows(false);
      }
    }
  }

  async function previewBackupDeletion(request, backupName, selectedProfile, backups) {
    status.textContent = "Checking backup…";
    try {
      const { token, installation_path, backup_path } = await invoke(
        "skills_preview_backup_deletion", { request, backupName },
      );
      if (request.generation !== generation) return cancel(token);
      const text = document.createElement("p");
      text.className = "skill-change-preview";
      text.textContent = [
        `Delete ${request.name} · ${backupName} · ${selectedProfile} · ${clients[request.client]}`,
        `Installation  ${installation_path}`,
        `Backup  ${backup_path}`,
        "This permanently deletes the selected backup.",
      ].join("\n");
      confirm(request.generation, token, text, "Confirm deletion", `Deleted backup ${backupName} of ${request.name}.`, {
        destructive: true, backups,
      });
    } catch (error) {
      if (request.generation === generation) await refresh(String(error), undefined, backups);
    }
  }

  async function recoverFromBackup() {
    if (recoveryButton.disabled) return;
    const { revision, repository, target_path: targetPath, profile: selectedProfile } = inventory;
    const request = { id, client: client.value, revision, repository, targetPath, generation };
    const controls = document.createElement("div");
    controls.className = "skills-toolbar";
    const close = document.createElement("button");
    close.textContent = "Close recovery";
    close.addEventListener("click", () => refresh());
    const result = document.createElement("p");
    result.setAttribute("role", "status");
    result.textContent = "Loading backups…";
    const options = document.createElement("ul");
    controls.append(result, close);
    comparison.setAttribute("aria-label", "Recover from backup");
    comparison.replaceChildren(controls, options);
    comparison.hidden = false;
    lockRows(true);
    close.focus();

    try {
      const backups = await invoke("skills_recovery_backups", { request });
      if (request.generation !== generation) return;
      result.textContent = backups.length
        ? "Choose a backup to review." : "No backups for missing copies in this installation directory.";
      for (const { name, backup_name: backupName, installation_path: path } of backups) {
        const row = document.createElement("li");
        const button = document.createElement("button");
        button.textContent = `${name} · ${backupName}`;
        const location = document.createElement("span");
        location.textContent = path;
        const remove = document.createElement("button");
        remove.textContent = "Delete backup…";
        remove.setAttribute("aria-label", `Delete backup… · ${name} · ${backupName}`);
        row.append(button, location, remove);
        options.append(row);
        remove.addEventListener("click", () => {
          if (remove.disabled || request.generation !== generation) return;
          for (const option of options.querySelectorAll("button")) option.disabled = true;
          void previewBackupDeletion({ ...request, name }, backupName, selectedProfile, { recovery: true });
        });
        button.addEventListener("click", async () => {
          if (button.disabled || request.generation !== generation) return;
          for (const option of options.querySelectorAll("button")) option.disabled = true;
          result.textContent = "Checking recovery…";
          try {
            const { token, installation_path, effects, warning } = await invoke(
              "skills_preview_recovery", { request: { ...request, name }, backupName },
            );
            if (request.generation !== generation) return cancel(token);
            const text = document.createElement("p");
            text.className = "skill-change-preview";
            text.textContent = [
              `${name} · ${backupName} · ${selectedProfile} · ${clients[request.client]}`,
              installation_path,
              warning,
              ...effects,
            ].filter(Boolean).join("\n");
            result.textContent = "Review the selected backup.";
            confirm(request.generation, token, text, "Confirm recovery", `Recovered ${name} from ${backupName}.`);
          } catch (error) {
            if (request.generation !== generation) return;
            result.textContent = String(error);
            for (const option of options.querySelectorAll("button")) option.disabled = false;
            button.focus();
          }
        });
      }
    } catch (error) {
      if (request.generation === generation) result.textContent = String(error);
    }
  }

  async function compareBackups(name, info, openBackup) {
    const { revision, repository, target_path: targetPath, profile: selectedProfile } = info;
    const request = { id, client: client.value, name, revision, repository, targetPath, generation };
    const controls = document.createElement("div");
    controls.className = "skills-toolbar";
    const path = document.createElement("p");
    const close = document.createElement("button");
    close.textContent = "Close comparison";
    close.addEventListener("click", () => refresh());
    controls.append(path, close);
    const result = document.createElement("p");
    result.className = "skills-status";
    result.setAttribute("role", "status");
    result.textContent = "Loading backups…";
    const restoreActions = document.createElement("div");
    restoreActions.className = "skills-toolbar";
    restoreActions.hidden = true;
    comparison.setAttribute("aria-label", "Compare backups");
    comparison.replaceChildren(controls, result, restoreActions);
    comparison.hidden = false;
    lockRows(true);
    close.focus();
    let selection = 0;
    let restoreToken;
    let comparedStamp;
    let restoring = false;
    const current = (selected) => request.generation === generation && selected === selection;

    function clearRestore() {
      if (restoreToken !== undefined) cancel(restoreToken);
      restoreToken = undefined;
      restoreActions.replaceChildren();
      restoreActions.hidden = true;
    }

    async function showComparison(backupName, selected) {
      try {
        const { differences, stamp } = await invoke("skills_compare_backup", { request, backupName });
        if (!current(selected)) return;
        comparedStamp = stamp;
        result.textContent = [
          backupName,
          ...(differences.length ? differences : ["Identical contents"]),
        ].join("\n");
        showRestore(backupName, selected);
      } catch (error) {
        if (current(selected)) {
          result.textContent = String(error);
          restoreActions.replaceChildren(deleteBackupButton(backupName, selected));
          restoreActions.hidden = false;
        }
      }
    }

    function deleteBackupButton(backupName, selected) {
      const remove = document.createElement("button");
      remove.textContent = "Delete backup…";
      remove.addEventListener("click", () => {
        if (!current(selected) || restoring) return;
        restoring = true;
        clearRestore();
        void previewBackupDeletion(request, backupName, selectedProfile, { name });
      });
      return remove;
    }

    function showRegistration(backupName, selected) {
      const stamp = comparedStamp;
      const details = document.createElement("p");
      details.textContent = [
        `Register backup ${backupName} · ${selectedProfile}`,
        `Installation  ${path.textContent}`,
        `Main Repository  ${repository}`,
      ].join("\n");
      const label = document.createElement("label");
      label.textContent = "New source name ";
      const input = document.createElement("input");
      input.type = "text";
      label.append(input);
      const error = document.createElement("p");
      error.setAttribute("role", "status");
      const abort = document.createElement("button");
      abort.textContent = "Cancel registration";
      const accept = document.createElement("button");
      accept.textContent = "Register source";
      let open = true;
      abort.addEventListener("click", () => {
        if (!open || restoring || !current(selected)) return;
        open = false;
        showRestore(backupName, selected);
      });
      accept.addEventListener("click", async () => {
        if (!open || restoring || !current(selected)) return;
        const sourceName = input.value;
        restoring = true;
        input.disabled = abort.disabled = accept.disabled = true;
        try {
          const destination = await invoke("skills_promote_backup", { request, backupName, stamp, sourceName });
          open = false;
          if (current(selected)) await refresh(`Registered ${sourceName} at ${destination}.`);
        } catch (reason) {
          if (current(selected)) {
            error.textContent = String(reason);
            input.disabled = abort.disabled = accept.disabled = false;
            input.focus();
          }
        } finally {
          restoring = false;
        }
      });
      restoreActions.replaceChildren(details, label, abort, accept, error);
      input.focus();
    }

    function showRestore(backupName, selected) {
      const restore = document.createElement("button");
      restore.textContent = "Restore backup…";
      restore.addEventListener("click", async () => {
        if (!current(selected) || restore.disabled) return;
        restore.disabled = true;
        const details = document.createElement("p");
        details.className = "skill-change-preview";
        details.textContent = "Checking restore…";
        restoreActions.replaceChildren(restore, details);
        try {
          const { token, installation_path, effects, warning } = await invoke(
            "skills_preview_restore", { request, backupName },
          );
          if (!current(selected)) return cancel(token);
          restoreToken = token;
          details.textContent = [
            `Restore ${backupName} · ${selectedProfile} · ${clients[request.client]}`,
            installation_path,
            warning,
            ...(effects.length ? effects : ["No file changes."]),
          ].filter(Boolean).join("\n");
          const abort = document.createElement("button");
          abort.textContent = "Cancel restore";
          abort.addEventListener("click", () => {
            if (!current(selected) || restoreToken !== token) return;
            clearRestore();
            showRestore(backupName, selected).focus();
          });
          const accept = document.createElement("button");
          accept.className = "danger";
          accept.textContent = "Confirm restore";
          accept.addEventListener("click", async () => {
            if (!current(selected) || restoreToken !== token) return;
            restoreToken = undefined;
            clearRestore();
            restoring = true;
            result.textContent = `Restoring ${backupName}…`;
            try {
              await invoke("skills_commit", { id, token });
              if (current(selected)) {
                await refresh(`Restored ${backupName} to ${installation_path}.`, undefined, { name, backupName });
              }
            } catch (error) {
              if (current(selected)) {
                result.textContent = String(error);
                showRestore(backupName, selected);
              }
            } finally {
              restoring = false;
            }
          });
          restoreActions.replaceChildren(details, abort, accept);
          abort.focus();
        } catch (error) {
          if (current(selected)) {
            details.textContent = String(error);
            restore.disabled = false;
            restore.focus();
          }
        }
      });
      const register = document.createElement("button");
      register.textContent = "Register as source…";
      register.addEventListener("click", () => {
        if (current(selected)) showRegistration(backupName, selected);
      });
      restoreActions.replaceChildren(restore, register, deleteBackupButton(backupName, selected));
      restoreActions.hidden = false;
      return restore;
    }

    try {
      const { installation_path, names } = await invoke("skills_list_backups", { request });
      if (request.generation !== generation) return;
      path.textContent = installation_path;
      result.textContent = names.length ? "Choose a backup to compare." : "No backups for this installation.";
      for (const backupName of names) {
        const button = document.createElement("button");
        button.textContent = backupName;
        button.setAttribute("aria-label", `Compare backup · ${backupName}`);
        button.addEventListener("click", () => {
          if (restoring || request.generation !== generation) return;
          const selected = ++selection;
          clearRestore();
          result.textContent = `Comparing ${backupName}…`;
          void showComparison(backupName, selected);
        });
        controls.append(button);
      }
      if (openBackup && names.includes(openBackup)) await showComparison(openBackup, ++selection);
    } catch (error) {
      if (request.generation === generation) result.textContent = String(error);
    }
  }

  async function prepare(name, action, label, { revision, repository, profile: selectedProfile, target_path: target }) {
    const request = generation;
    const selectedClient = client.value;
    lockRows(true);
    status.textContent = "Checking skill…";
    try {
      const { token, target_path: targetPath, confirmation: reason, sync, conversion, name_sync: nameSync, reconnect, cleanup } = await invoke(
        "skills_prepare", { request: {
          id, client: selectedClient, name, action, revision, repository,
          targetPath: target, generation: request,
        } },
      );
      if (request !== generation) {
        cancel(token);
        return;
      }
      const text = document.createElement("p");
      const clientName = clients[selectedClient];
      if (sync) {
        text.textContent = `Sync ${name} for ${clientName}. ${sync.state}. Copy from ${sync.source_path} to ${targetPath}?`;
      } else if (conversion) {
        const toLink = action === "convertToLink";
        const direction = toLink ? "Copy → Symbolic link" : "Symbolic link → Copy";
        const effect = toLink
          ? "The installation will reflect future changes to the source."
          : "The installation will keep a copy of the current files.";
        text.textContent = `Convert ${name} for ${clientName}. ${direction}. Source ${conversion.source_path}. Installation ${targetPath}. ${effect}`;
      } else if (nameSync) {
        text.textContent = `Apply new name for ${clientName}. ${modeLabel(nameSync.mode)}. Installation ${targetPath} → ${nameSync.new_path}. Source ${nameSync.source_path}.`;
      } else if (reconnect) {
        const scope = id == null ? "Global" : "Workspace";
        text.className = "skill-change-preview";
        text.textContent = [
          `Reconnect ${name} · ${selectedProfile} · ${scope} · ${clientName}`,
          `Installation  ${targetPath}`,
          `Previous destination  ${reconnect.old_destination}`,
          `New source  ${reconnect.source_path}`,
        ].join("\n");
      } else if (cleanup) {
        const scope = id == null ? "Global" : "Workspace";
        text.className = "skill-change-preview";
        text.textContent = [
          `Clean up ${name} · ${selectedProfile} · ${scope} · ${clientName}`,
          `Installation  ${targetPath}`,
          `Previous destination  ${cleanup.old_destination}`,
          cleanup.updates_record ? "Remove this global installation record with the link." : "Remove only the link.",
        ].join("\n");
      } else {
        text.textContent = `${label} of ${name} for ${clientName} at ${targetPath}?`;
      }
      const state = (sync ?? conversion)?.state;
      if (state === "Copy changed" || state === "Both changed" || nameSync?.replaces_local_edits) {
        text.textContent += " Local changes will be replaced.";
      }
      if (reason) text.textContent += reconnect ? `\n${reason}` : ` ${reason}`;
      const accept = cleanup ? "Confirm cleanup" : reconnect ? "Confirm reconnection" : nameSync ? "Confirm new name" : conversion ? "Confirm conversion" : sync ? "Confirm sync" :
        action === "remove" ? "Confirm removal" : "Confirm installation";
      const verb = cleanup ? "Cleaned up" : reconnect ? "Reconnected" : nameSync ? "Updated name for" : conversion ? "Converted" :
        sync ? "Synced" : action === "remove" ? "Removed" : "Installed";
      let preview = text;
      if (sync) {
        const effects = document.createElement("ul");
        effects.className = "skill-sync-effects";
        effects.setAttribute("aria-label", "Files affected by sync");
        effects.tabIndex = 0;
        for (const effect of sync.effects) {
          const row = document.createElement("li");
          row.textContent = effect;
          effects.append(row);
        }
        preview = document.createElement("div");
        preview.className = "skill-sync-preview";
        preview.append(text, effects);
      }
      confirm(request, token, preview, accept, `${verb} ${name}.`, {
        destructive: action === "remove" || Boolean(cleanup),
        expandedLink: reconnect ? name : undefined,
      });
    } catch (error) {
      if (request === generation) await refresh(String(error));
    }
  }

  async function registerTarget() {
    const info = inventory;
    if (!info || addTarget.disabled) return;
    const request = {
      id, client: client.value, revision: info.revision, generation,
      repository: info.repository, targetPath: info.target_path,
    };
    lockRows(true);
    try {
      const folder = await chooseTargetDirectory();
      if (!folder || request.generation !== generation) return;
      status.textContent = "Checking installation folder…";
      const preview = await invoke("skills_preview_target_registration", { request, path: folder });
      if (request.generation !== generation) {
        cancel(preview.token);
        return;
      }
      const group = document.createElement("div");
      group.className = "skill-sync-preview";
      if (preview.project) {
        const workspace = document.createElement("p");
        workspace.textContent = `Workspace · ${preview.project}`;
        group.append(workspace);
      }
      const heading = document.createElement("p");
      heading.textContent = `Register for ${clients[request.client]} · ${preview.path}`;
      group.append(heading);
      if (preview.installations.length) {
        const list = document.createElement("ul");
        list.className = "skill-sync-effects";
        list.setAttribute("aria-label", "Skills installed on registration");
        list.tabIndex = 0;
        for (const { name, mode, path } of preview.installations) {
          const row = document.createElement("li");
          row.textContent = `${name} · ${modeLabel(mode)} · ${path}`;
          list.append(row);
        }
        group.append(list);
      } else {
        const empty = document.createElement("p");
        empty.textContent = "No skills will be installed.";
        group.append(empty);
      }
      for (const warning of preview.review) {
        const item = document.createElement("p");
        item.textContent = warning;
        group.append(item);
      }
      confirm(request.generation, preview.token, group,
        preview.review.length ? "Confirm registration and High risk installations" : "Confirm registration",
        `Registered ${preview.path}.`,
        { onSuccess: () => { selectedTarget = preview.path; } });
    } catch (error) {
      if (request.generation === generation) status.textContent = String(error);
    } finally {
      if (request.generation === generation && pending == null) lockRows(false);
    }
  }

  async function reviewUnregistration() {
    const info = inventory;
    if (!info?.registered_path || unregisterTarget.disabled) return;
    const request = {
      id, client: client.value, revision: info.revision, generation,
      repository: info.repository, targetPath: info.target_path,
    };
    lockRows(true);
    status.textContent = "Checking folder registration…";
    try {
      const preview = await invoke("skills_preview_target_unregistration", {
        request, storedPath: info.registered_path,
      });
      if (request.generation !== generation) {
        cancel(preview.token);
        return;
      }
      const group = document.createElement("div");
      group.className = "skill-sync-preview";
      function describe(text) {
        const paragraph = document.createElement("p");
        paragraph.textContent = text;
        group.append(paragraph);
      }
      function showList(label, entries) {
        const list = document.createElement("ul");
        list.className = "skill-sync-effects";
        list.setAttribute("aria-label", label);
        list.tabIndex = 0;
        for (const entry of entries) {
          const row = document.createElement("li");
          row.textContent = entry;
          list.append(row);
        }
        group.append(list);
      }
      describe(preview.project ? `Workspace · ${preview.project}` : "Global Skills");
      describe(`Unregister for ${clients[request.client]} · ${preview.path}`);
      describe("Installed files and links stay on disk. This applies to profiles and the terminal dashboard using this Main Repository.");
      if (preview.unavailable) describe(preview.unavailable);
      else if (!preview.installations?.length) describe("No installed skills found.");
      else {
        showList("Installations kept on disk", preview.installations.map(({ name, mode, destination }) =>
          [name, modeLabel(mode), destination].filter(Boolean).join(" · ")));
      }
      if (preview.placements.length) {
        describe("Global installation records removed");
        showList("Global installation records removed",
          preview.placements.map(({ name, mode, stops_enrollment }) =>
            `${name} · ${modeLabel(mode)} · ${stops_enrollment ? "Automatic installation ends" : "Other folders remain enrolled"}`));
      }
      confirm(request.generation, preview.token, group, "Confirm unregister",
        `Unregistered ${preview.path}.`, { onSuccess: () => { selectedTarget = undefined; } });
    } catch (error) {
      if (request.generation === generation) status.textContent = String(error);
    } finally {
      if (request.generation === generation && pending == null) lockRows(false);
    }
  }

  refreshButton.addEventListener("click", () => {
    if (!inventory) selectedTarget = undefined;
    void refresh();
  });
  targetSelect.addEventListener("change", () => {
    selectedTarget = targetSelect.value;
    void refresh();
  });
  addTarget.addEventListener("click", registerTarget);
  unregisterTarget.addEventListener("click", reviewUnregistration);
  recoveryButton.addEventListener("click", recoverFromBackup);
  client.addEventListener("change", () => refresh());
  repositoryButton.addEventListener("click", async () => {
    repositoryError.textContent = "";
    try {
      await chooseRepository(repositoryInfo.revision);
    } catch (error) {
      repositoryError.textContent = String(error);
    }
  });
  async function saveArchive(button, name, info) {
    if (inventory !== info || button.disabled) return;
    button.disabled = true;
    repositoryError.textContent = "";
    try {
      const savedPath = await exportSkillArchive(name, info.repository, info.revision);
      if (inventory === info && savedPath) {
        repositoryError.textContent = `Exported ${name} to ${savedPath}.`;
      }
    } catch (error) {
      if (inventory === info) repositoryError.textContent = String(error);
    } finally {
      button.disabled = false;
      if (inventory === info) button.focus();
    }
  }

  async function changeSource({ button, action, resultVerb }) {
    const repository = repositoryInfo?.path.Ok;
    if (changingSource || !repository) return;
    let request = generation;
    changingSource = true;
    updateSourceButtons();
    repositoryError.textContent = "";
    try {
      const result = await action(repository, repositoryInfo.revision, repositoryInfo.profile);
      if (request === generation && result) {
        const loading = refresh(`${resultVerb} ${result.name} at ${result.path}.`);
        request = generation;
        await loading;
      }
    } catch (error) {
      if (request === generation) repositoryError.textContent = String(error);
    } finally {
      changingSource = false;
      updateSourceButtons();
      if (request === generation && !button.disabled) sourceMenu.trigger.focus();
    }
  }
  for (const sourceAction of sourceActions) {
    sourceAction.button.addEventListener("click", () => changeSource(sourceAction));
  }
  profile.addEventListener("change", async () => {
    const next = profile.value;
    profile.value = repositoryInfo.profile;
    leave();
    profile.disabled = true;
    repositoryError.textContent = "";
    try {
      await switchProfile(next);
    } catch (error) {
      repositoryError.textContent = String(error);
    } finally {
      profile.disabled = false;
    }
  });
  return { panel, refresh, leave, sourceViewer };
}
