import { bindText, renderMessage, t } from "./i18n.js";
import { invoke } from "@tauri-apps/api/core";
import { createSkillSourceViewer } from "./skill-source.js";
import { addActionGroup, closeActionMenu, createActionMenu, decorateButton, describeButton } from "./controls.js";

const clients = { codex: "Codex", claude: "Claude Code" };
const modeLabel = (mode) => mode === "symlink" ? t("skills.symbolic_link") : t("skills.copy");
const conversionLabels = {
  convertToLink: () => t("skills.convert_link"),
  convertToCopy: () => t("skills.convert_copy"),
};
const linkTargetLabels = { exists: "skills.exists", missing: "skills.missing", unknown: "skills.cannot_verify" };

function message(value) {
  return typeof value === "function" ? value() : value;
}

function localizedOption(label, value) {
  const option = new Option(message(label), value);
  bindText(option, label);
  return option;
}

function setLabel(label, render) {
  const caption = document.createElement("span");
  bindText(caption, render);
  label.append(caption);
}

function profileLabelFor(profile) {
  return String(profile).toLowerCase() === "work" ? t("ui.work") : t("ui.personal");
}

function skillState(state) {
  const key = {
    "Not installed": "not_installed",
    "In sync": "in_sync",
    "Source changed": "source_changed",
    "Copy changed": "copy_changed",
    "Both changed": "both_changed",
    "Broken link": "broken_link",
    "Missing source": "missing_source",
    "Name sync pending": "name_sync_pending",
    "Unmanaged": "unmanaged",
    "Linked": "linked",
    "Link target unverified": "link_unverified",
    "Contents differ": "different",
    "Unknown baseline": "unknown_baseline",
    "Unreadable installed manifest": "unreadable_manifest",
  }[state];
  return key ? t("skills.state_" + key) : state;
}

function linkDetails(name, link, expanded) {
  const details = document.createElement("details");
  details.className = "skill-link-details";
  details.open = expanded;
  const summary = document.createElement("summary");
  bindText(summary, () => t("skills.link_details"));
  bindText(summary, () => t("skills.link_details_name", { name }), "aria-label");
  const fields = document.createElement("dl");
  for (const [label, value] of [
    ["skills.installation_path", link.installation_path],
    ["skills.stored_destination", link.destination ?? (() => t("skills.unavailable"))],
    ["skills.destination_status", () => t(linkTargetLabels[link.target])],
  ]) {
    const term = document.createElement("dt");
    bindText(term, () => t(label));
    const description = document.createElement("dd");
    bindText(description, value);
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
  bindText(panel, () => id == null ? t("skills.global_installations") : t("skills.project_skills"), "aria-label");
  const toolbar = document.createElement("div");
  toolbar.className = "skills-toolbar skill-target-toolbar";
  const context = document.createElement("p");
  const repositoryToolbar = document.createElement("div");
  repositoryToolbar.className = "skills-toolbar skill-source-toolbar";
  const repositoryPath = document.createElement("p");
  const repositoryButton = document.createElement("button");
  bindText(repositoryButton, () => t("skills.repository_open"));
  repositoryButton.disabled = true;
  const profileLabel = document.createElement("label");
  setLabel(profileLabel, () => t("skills.profile_label"));
  const profile = document.createElement("select");
  profile.add(localizedOption(() => t("ui.personal"), "personal"));
  profile.add(localizedOption(() => t("ui.work"), "work"));
  profile.disabled = true;
  profileLabel.append(profile);
  repositoryToolbar.append(profileLabel);
  const sourceActions = [];
  for (const [label, action, resultVerb] of [
    ["skills.create", createSkill, "skills.created"],
    ["skills.import_local", importLocalSkill, "skills.imported"],
    ["skills.import_archive", importSkillArchive, "skills.imported"],
    ["skills.import_github", importGithubSkill, "skills.imported"],
  ]) {
    if (!action) continue;
    const button = document.createElement("button");
    bindText(button, () => t(label));
    button.disabled = true;
    sourceActions.push({ button, action, resultVerb });
  }
  const sourceMenu = sourceActions.length ? createActionMenu(() => t("skills.add_dropdown"), { name: () => t("skills.add") }) : null;
  if (sourceMenu) {
    addActionGroup(sourceMenu.popover, "", ...sourceActions.map(({ button }) => button));
    repositoryToolbar.append(sourceMenu.container);
  }
  const repositoryError = document.createElement("p");
  repositoryError.className = "skills-status";
  repositoryError.setAttribute("role", "status");
  const clientLabel = document.createElement("label");
  setLabel(clientLabel, () => t("skills.client_label"));
  const client = document.createElement("select");
  for (const [value, label] of Object.entries(clients)) {
    client.add(new Option(label, value));
  }
  clientLabel.append(client);
  const refreshButton = document.createElement("button");
  decorateButton(refreshButton, "refresh", () => t("skills.refresh"));
  const recoveryButton = document.createElement("button");
  bindText(recoveryButton, () => t("skills.recover_open"));
  recoveryButton.disabled = true;
  toolbar.append(clientLabel);
  const targetLabel = document.createElement("label");
  setLabel(targetLabel, () => t("skills.target_label"));
  const targetSelect = document.createElement("select");
  targetSelect.disabled = true;
  targetLabel.append(targetSelect);
  const addTarget = document.createElement("button");
  bindText(addTarget, () => t("skills.target_add"));
  addTarget.disabled = true;
  const unregisterTarget = document.createElement("button");
  bindText(unregisterTarget, () => t("skills.target_remove"));
  unregisterTarget.hidden = true;
  if (chooseTargetDirectory) toolbar.append(targetLabel);
  const environment = createActionMenu(() => t("skills.settings"), { icon: "more", name: () => t("skills.settings") });
  addActionGroup(environment.popover, () => t("skills.repository"), repositoryPath, repositoryButton);
  if (chooseTargetDirectory) {
    unregisterTarget.className = "menu-danger";
    addActionGroup(environment.popover, () => t("skills.target_folder"), context, addTarget, unregisterTarget);
  } else {
    toolbar.append(context);
  }
  addActionGroup(environment.popover, () => t("skills.backups"), recoveryButton);
  toolbar.append(refreshButton, environment.container);
  const status = document.createElement("p");
  status.className = "skills-status";
  status.setAttribute("role", "status");
  const confirmation = document.createElement("section");
  confirmation.className = "skills-toolbar";
  confirmation.hidden = true;
  bindText(confirmation, () => t("skills.confirm_change"), "aria-label");
  const comparison = document.createElement("section");
  comparison.hidden = true;
  bindText(comparison, () => t("skills.compare_backups"), "aria-label");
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
    bindText(context, path ?? "");
    bindText(status, () => t("skills.loading"));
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
      bindText(repositoryPath, () => `${repository.path.Ok ?? renderMessage(repository.path.Err)}${
        repository.overridden ? t("skills.repository_override_suffix") : ""
      }`);
      repositoryButton.disabled = repository.overridden;
      bindText(repositoryError, () => repository.overridden ? t("skills.repository_override") : "");
      updateSourceButtons();
      const contextKey = JSON.stringify([repository.profile, repository.path.Ok, client.value]);
      if (targetContext !== contextKey) selectedTarget = undefined;
      targetContext = contextKey;
    } catch (error) {
      if (request !== generation) return;
      bindText(repositoryError, () => renderMessage(error));
      bindText(repositoryPath, () => renderMessage(error));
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
          targetSelect.add(localizedOption(() => index === 0 ? t("skills.default_folder", { folder }) : folder, folder));
        }
        targetSelect.value = info.target_path;
        targetSelect.disabled = !info.target_paths?.length;
      }
      bindText(context, info.target_path);
      bindText(status, () => [message(notice), ...info.diagnostics.map(renderMessage),
        info.skills.length || info.target_available === false
          ? "" : t("skills.empty")].filter(Boolean).join("\n"));
      for (const skill of info.skills) {
        const row = document.createElement("li");
        row.className = "skill-row";
        const name = document.createElement("strong");
        bindText(name, skill.name);
        const detail = document.createElement("span");
        detail.className = "skill-row-status";
        bindText(detail, () => [skill.source && t("skills.source_available"), skill.mode && modeLabel(skill.mode), skillState(skill.state),
          skill.name_sync && t("skills.pending_name", { name: skill.name_sync })].filter(Boolean).join(" · "));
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
          bindText(button, () => t("skills.view_source"));
          bindText(button, () => t("skills.view_source_name", { name: skill.name }), "aria-label");
          button.addEventListener("click", () => sourceViewer.open(skill.name, info));
          source.push(button);
          if (diagnostics) {
            const diagnose = document.createElement("button");
            bindText(diagnose, () => t("skills.diagnose_source"));
            bindText(diagnose, () => t("skills.diagnose_source_name", { name: skill.name }), "aria-label");
            diagnose.addEventListener("click", () => {
              if (!diagnose.disabled && inventory === info) {
                void diagnostics.openSource(skill.name, info, sourceViewer.open);
              }
            });
            source.push(diagnose);
          }
          const rename = document.createElement("button");
          bindText(rename, () => t("skills.rename_source"));
          bindText(rename, () => t("skills.rename_source_name", { name: skill.name }), "aria-label");
          rename.addEventListener("click", () => renameSource(skill.name, info));
          source.push(rename);
          if (exportSkillArchive) {
            const exportButton = document.createElement("button");
            bindText(exportButton, () => t("skills.export_archive"));
            bindText(exportButton, () => t("skills.export_archive_name", { name: skill.name }), "aria-label");
            exportButton.addEventListener("click", () => saveArchive(exportButton, skill.name, info));
            source.push(exportButton);
          }
          const deleteButton = document.createElement("button");
          bindText(deleteButton, () => t("skills.delete_source"));
          bindText(deleteButton, () => t("skills.delete_source_name", { name: skill.name }), "aria-label");
          deleteButton.addEventListener("click", () => {
            if (!deleteButton.disabled && inventory === info) void deleteSource(skill.name, info);
          });
          removals.push(deleteButton);
        }
        if (diagnostics && skill.state !== "Not installed") {
          const diagnose = document.createElement("button");
          bindText(diagnose, () => t("skills.diagnose_installation"));
          bindText(diagnose, () => t("skills.diagnose_installation_name", { name: skill.name }), "aria-label");
          diagnose.addEventListener("click", () => {
            if (diagnose.disabled || inventory !== info) return;
            const request = {
              id: id ?? null, client: client.value, name: skill.name, generation,
              revision: info.revision, repository: info.repository, targetPath: info.target_path,
            };
            void diagnostics.openInstallation(request, id == null ? "skills.global" : "skills.workspace", clients[request.client]);
          });
          install.push(diagnose);
        }
        const actions = [];
        if (skill.codex_invocation) actions.push(["copyInvocation", () => t("skills.copy_invocation")]);
        if (skill.install) actions.push(["install", () => t("skills.install_copy")], ["installLink", () => t("skills.install_link")]);
        if (skill.sync) actions.push(["syncCopy", () => t("skills.sync_copy")]);
        if (skill.conversion) actions.push([skill.conversion, conversionLabels[skill.conversion]]);
        if (skill.name_sync) actions.push(["applyName", () => t("skills.apply_name")]);
        if (skill.reconnect) actions.push(["reconnectLink", () => t("skills.reconnect_link")]);
        if (skill.cleanup) actions.push(["cleanupLink", () => t("skills.cleanup_link")]);
        if (skill.backup) actions.push(
          ["copyToSource", () => t("skills.copy_to_source")],
          ["moveToSource", () => t("skills.move_to_source")],
          ["backup", () => t("skills.backup_copy")],
          ["compare", () => t("skills.compare_open")],
        );
        if (skill.remove) actions.push(["remove", () => skill.mode === "copy" ? t("skills.remove_copy") : t("skills.remove_link")]);
        for (const [action, label] of actions) {
          const button = document.createElement("button");
          bindText(button, label);
          bindText(button, () => `${label()} · ${skill.name}`, "aria-label");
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
            bindText(showLink, () => t("skills.link_details"));
            bindText(showLink, () => t("skills.link_details_name", { name: skill.name }), "aria-label");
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
          const chooser = createActionMenu(() => t("skills.install"), { name: () => t("skills.install_name", { name: skill.name }) });
          describeButton(chooser.trigger, () => t("skills.install_name", { name: skill.name }));
          addActionGroup(chooser.popover, () => t("skills.install_method"), ...modes);
          row.append(chooser.container);
        } else if (primary) {
          row.append(primary);
        } else if (link && skill.state === "Broken link") {
          link.className += " skill-link-primary";
        }
        const menu = source.length || install.length || backups.length || removals.length
          ? createActionMenu(() => t("skills.more"), { icon: "more", name: () => t("skills.more_name", { name: skill.name }) })
          : null;
        if (menu) {
          for (const removal of removals) removal.className = "menu-danger";
          addActionGroup(menu.popover, () => t("skills.source"), ...source);
          addActionGroup(menu.popover, () => t("skills.installation"), ...install);
          addActionGroup(menu.popover, () => t("skills.backups_sources"), ...backups);
          addActionGroup(menu.popover, () => t("skills.removal"), ...removals);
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
      if (request === generation) bindText(status, () => [message(notice), renderMessage(error)].filter(Boolean).join("\n"));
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
      if (inventory === info) bindText(status, () => t("skills.copied_invocation", { name }));
    } catch (error) {
      if (inventory === info) await refresh(() => renderMessage(error));
    } finally {
      if (inventory === info) lockRows(false);
    }
  }

  async function commit(request, token, notice, reload, onSuccess) {
    pending = undefined;
    confirmation.hidden = true;
    bindText(status, () => t("skills.applying"));
    try {
      await invoke("skills_commit", { id, token });
      if (request === generation) {
        onSuccess?.();
        await reload(notice);
      }
    } catch (error) {
      if (request === generation) await reload(() => renderMessage(error));
    }
  }

  function confirm(request, token, text, label, notice, { destructive = false, expandedLink, backups, onSuccess } = {}) {
    pending = token;
    const reload = (feedback) => refresh(feedback, expandedLink, backups);
    const abort = document.createElement("button");
    bindText(abort, () => t("skills.cancel"));
    abort.addEventListener("click", () => {
      if (request === generation && pending === token) void reload();
    });
    const accept = document.createElement("button");
    accept.className = destructive ? "danger" : "primary";
    bindText(accept, label);
    accept.addEventListener("click", () => {
      if (request === generation && pending === token) void commit(request, token, notice, reload, onSuccess);
    });
    confirmation.replaceChildren(text, abort, accept);
    confirmation.hidden = false;
    bindText(status, "");
    abort.focus();
  }

  function askName(prompt, previewLabel, initial, inspect) {
    const request = generation;
    lockRows(true);
    const label = document.createElement("label");
    setLabel(label, () => message(prompt) + " ");
    const input = document.createElement("input");
    input.value = initial;
    label.append(input);
    const preview = document.createElement("button");
    bindText(preview, previewLabel);
    const abort = document.createElement("button");
    bindText(abort, () => t("skills.cancel"));
    abort.addEventListener("click", () => refresh());
    confirmation.replaceChildren(label, preview, abort);
    confirmation.hidden = false;
    bindText(status, "");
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
        bindText(text, () => lines().join("\n"));
        confirm(request, token, text, confirmLabel, notice, { destructive });
      } catch (error) {
        if (request === generation) {
          bindText(status, () => renderMessage(error));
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
    askName(() => t("skills.new_name"), () => t("skills.preview_rename"), name, async (newName, request) => {
      const result = await invoke("skills_preview_rename", {
        name, newName, revision, repository, generation: request,
      });
      return {
        token: result.token,
        lines: () => [
          t("skills.source_rename_preview", { old: result.old_path, next: result.new_path }),
          ...result.impact.map((item) => {
            const placement = `${clients[item.client]} · ${modeLabel(item.mode)} · ${item.old_path} → ${item.new_path}`;
            return item.deferred_reason
              ? t("skills.deferred_rename", { reason: item.deferred_reason, placement })
              : t("skills.will_rename", { placement });
          }),
          t("skills.reopen"),
        ],
        confirmLabel: () => t("skills.confirm_rename"),
        notice: () => t("skills.renamed_source", { name, next: newName }),
      };
    });
  }

  async function deleteSource(name, { repository, revision }) {
    const request = generation;
    lockRows(true);
    bindText(status, () => t("skills.checking_source"));
    try {
      const { token, source_path, profile } = await invoke("skills_preview_source_deletion", {
        name, repository, revision, generation: request,
      });
      if (request !== generation) return cancel(token);
      const details = document.createElement("p");
      details.className = "skill-change-preview";
      bindText(details, () => [
        t("skills.delete_source_review", { name, profile: profileLabelFor(profile) }),
        source_path,
        t("skills.delete_source_warning"),
        t("skills.delete_source_effect"),
      ].join("\n"));
      confirm(request, token, details, () => t("skills.confirm_deletion"), () => t("skills.deleted_source", { name }), { destructive: true });
    } catch (error) {
      if (request === generation) await refresh(() => renderMessage(error));
    }
  }

  function backupCopy(name, { revision, repository, profile: selectedProfile, target_path: target }) {
    const selectedClient = client.value;
    const scope = () => t(id == null ? "skills.global" : "skills.workspace");
    askName(() => t("skills.backup_name"), () => t("skills.preview_backup"), "", async (backupName, request) => {
      const result = await invoke("skills_preview_backup", {
        request: {
          id, client: selectedClient, name, revision, repository,
          targetPath: target, generation: request,
        },
        backupName,
      });
      return {
        token: result.token,
        lines: () => [
          t("skills.backup_review", { name, profile: profileLabelFor(selectedProfile), scope: scope(), client: clients[selectedClient] }),
          t("skills.installation_detail", { path: result.installation_path }),
          t("skills.backup_detail", { path: result.backup_path }),
        ],
        confirmLabel: () => t("skills.confirm_backup"),
        notice: () => t("skills.backed_up", { name, backup: backupName }),
      };
    });
  }

  function moveInstallationToSource(name, { revision, repository, profile: selectedProfile, target_path: targetPath }) {
    const selectedClient = client.value;
    askName(() => t("skills.new_source_name"), () => t("skills.preview_move"), "", async (sourceName, generation) => {
      const request = { id, client: selectedClient, name, revision, repository, targetPath, generation };
      const result = await invoke("skills_preview_installation_move", { request, sourceName });
      return {
        token: result.token,
        lines: () => [
          t("skills.move_review", { name, profile: profileLabelFor(selectedProfile), client: clients[selectedClient] }),
          t("skills.create_source_detail", { path: result.source_path }),
          t("skills.remove_installation_detail", { path: result.installation_path }),
        ],
        confirmLabel: () => t("skills.move_remove"),
        notice: () => t("skills.moved", { name, path: result.source_path }),
        destructive: true,
      };
    });
  }

  async function copyInstallationToSource(name, { revision, repository, profile: selectedProfile, target_path: targetPath }) {
    const request = { id, client: client.value, name, revision, repository, targetPath, generation };
    lockRows(true);
    bindText(status, () => t("skills.checking_installation"));
    try {
      const { token, installation_path } = await invoke("skills_prepare_installation_copy", { request });
      if (request.generation !== generation) return cancel(token);
      pending = token;

      const details = document.createElement("p");
      details.className = "skill-change-preview";
      bindText(details, () => [
        t("skills.copy_review", { name, profile: profileLabelFor(selectedProfile), client: clients[request.client] }),
        t("skills.installation_detail", { path: installation_path }),
        t("skills.repository_detail", { path: repository }),
      ].join("\n"));
      const label = document.createElement("label");
      setLabel(label, () => t("skills.new_source_name_label"));
      const input = document.createElement("input");
      label.append(input);
      const abort = document.createElement("button");
      bindText(abort, () => t("skills.cancel"));
      const accept = document.createElement("button");
      accept.className = "primary";
      bindText(accept, () => t("skills.copy_as_source"));
      const current = () => request.generation === generation && pending === token;
      abort.addEventListener("click", () => {
        if (current() && !abort.disabled) void refresh();
      });

      async function submit() {
        if (!current() || accept.disabled) return;
        const sourceName = input.value;
        input.disabled = abort.disabled = accept.disabled = true;
        bindText(status, () => t("skills.copying_installation"));
        try {
          const destination = await invoke("skills_copy_installation_to_source", { request, token, sourceName });
          if (current()) await refresh(() => t("skills.copied", { name, path: destination }));
        } catch (error) {
          if (current()) {
            bindText(status, () => renderMessage(error));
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
      bindText(status, "");
      input.focus();
    } catch (error) {
      if (request.generation === generation) {
        bindText(status, () => renderMessage(error));
        lockRows(false);
      }
    }
  }

  async function previewBackupDeletion(request, backupName, selectedProfile, backups) {
    bindText(status, () => t("skills.checking_backup"));
    try {
      const { token, installation_path, backup_path } = await invoke(
        "skills_preview_backup_deletion", { request, backupName },
      );
      if (request.generation !== generation) return cancel(token);
      const text = document.createElement("p");
      text.className = "skill-change-preview";
      bindText(text, () => [
        t("skills.delete_backup_review", { name: request.name, backup: backupName, profile: profileLabelFor(selectedProfile), client: clients[request.client] }),
        t("skills.installation_detail", { path: installation_path }),
        t("skills.backup_detail", { path: backup_path }),
        t("skills.delete_backup_warning"),
      ].join("\n"));
      confirm(request.generation, token, text, () => t("skills.confirm_deletion"), () => t("skills.deleted_backup", { backup: backupName, name: request.name }), {
        destructive: true, backups,
      });
    } catch (error) {
      if (request.generation === generation) await refresh(() => renderMessage(error), undefined, backups);
    }
  }

  async function recoverFromBackup() {
    if (recoveryButton.disabled) return;
    const { revision, repository, target_path: targetPath, profile: selectedProfile } = inventory;
    const request = { id, client: client.value, revision, repository, targetPath, generation };
    const controls = document.createElement("div");
    controls.className = "skills-toolbar";
    const close = document.createElement("button");
    bindText(close, () => t("skills.close_recovery"));
    close.addEventListener("click", () => refresh());
    const result = document.createElement("p");
    result.setAttribute("role", "status");
    bindText(result, () => t("skills.loading_backups"));
    const options = document.createElement("ul");
    controls.append(result, close);
    bindText(comparison, () => t("skills.recover"), "aria-label");
    comparison.replaceChildren(controls, options);
    comparison.hidden = false;
    lockRows(true);
    close.focus();

    try {
      const backups = await invoke("skills_recovery_backups", { request });
      if (request.generation !== generation) return;
      bindText(result, () => backups.length
        ? t("skills.choose_recovery") : t("skills.no_recovery"));
      for (const { name, backup_name: backupName, installation_path: path } of backups) {
        const row = document.createElement("li");
        const button = document.createElement("button");
        bindText(button, `${name} · ${backupName}`);
        const location = document.createElement("span");
        bindText(location, path);
        const remove = document.createElement("button");
        bindText(remove, () => t("skills.delete_backup"));
        bindText(remove, () => t("skills.delete_backup_name", { name, backup: backupName }), "aria-label");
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
          bindText(result, () => t("skills.checking_recovery"));
          try {
            const { token, installation_path, effects, warning } = await invoke(
              "skills_preview_recovery", { request: { ...request, name }, backupName },
            );
            if (request.generation !== generation) return cancel(token);
            const text = document.createElement("p");
            text.className = "skill-change-preview";
            bindText(text, [
              `${name} · ${backupName} · ${selectedProfile} · ${clients[request.client]}`,
              installation_path,
              warning && renderMessage(warning),
              ...effects.map(renderMessage),
            ].filter(Boolean).join("\n"));
            bindText(result, () => t("skills.review_backup"));
            confirm(request.generation, token, text, () => t("skills.confirm_recovery"), () => t("skills.recovered", { name, backup: backupName }));
          } catch (error) {
            if (request.generation !== generation) return;
            bindText(result, () => renderMessage(error));
            for (const option of options.querySelectorAll("button")) option.disabled = false;
            button.focus();
          }
        });
      }
    } catch (error) {
      if (request.generation === generation) bindText(result, () => renderMessage(error));
    }
  }

  async function compareBackups(name, info, openBackup) {
    const { revision, repository, target_path: targetPath, profile: selectedProfile } = info;
    const request = { id, client: client.value, name, revision, repository, targetPath, generation };
    const controls = document.createElement("div");
    controls.className = "skills-toolbar";
    const path = document.createElement("p");
    const close = document.createElement("button");
    bindText(close, () => t("skills.close_comparison"));
    close.addEventListener("click", () => refresh());
    controls.append(path, close);
    const result = document.createElement("p");
    result.className = "skills-status";
    result.setAttribute("role", "status");
    bindText(result, () => t("skills.loading_backups"));
    const restoreActions = document.createElement("div");
    restoreActions.className = "skills-toolbar";
    restoreActions.hidden = true;
    bindText(comparison, () => t("skills.compare_backups"), "aria-label");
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
        bindText(result, () => [
          backupName,
          ...(differences.length ? differences.map(renderMessage) : [t("skills.identical")]),
        ].join("\n"));
        showRestore(backupName, selected);
      } catch (error) {
        if (current(selected)) {
          bindText(result, () => renderMessage(error));
          restoreActions.replaceChildren(deleteBackupButton(backupName, selected));
          restoreActions.hidden = false;
        }
      }
    }

    function deleteBackupButton(backupName, selected) {
      const remove = document.createElement("button");
      bindText(remove, () => t("skills.delete_backup"));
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
      bindText(details, () => [
        t("skills.register_backup", { backup: backupName, profile: profileLabelFor(selectedProfile) }),
        t("skills.installation_detail", { path: path.textContent }),
        t("skills.repository_detail", { path: repository }),
      ].join("\n"));
      const label = document.createElement("label");
      setLabel(label, () => t("skills.new_source_name_label"));
      const input = document.createElement("input");
      input.type = "text";
      label.append(input);
      const error = document.createElement("p");
      error.setAttribute("role", "status");
      const abort = document.createElement("button");
      bindText(abort, () => t("skills.cancel_registration"));
      const accept = document.createElement("button");
      bindText(accept, () => t("skills.register_source"));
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
          if (current(selected)) await refresh(() => t("skills.registered_source", { name: sourceName, path: destination }));
        } catch (reason) {
          if (current(selected)) {
            bindText(error, () => renderMessage(reason));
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
      bindText(restore, () => t("skills.restore_backup"));
      restore.addEventListener("click", async () => {
        if (!current(selected) || restore.disabled) return;
        restore.disabled = true;
        const details = document.createElement("p");
        details.className = "skill-change-preview";
        bindText(details, () => t("skills.checking_restore"));
        restoreActions.replaceChildren(restore, details);
        try {
          const { token, installation_path, effects, warning } = await invoke(
            "skills_preview_restore", { request, backupName },
          );
          if (!current(selected)) return cancel(token);
          restoreToken = token;
          bindText(details, () => [
            t("skills.restore_review", { backup: backupName, profile: profileLabelFor(selectedProfile), client: clients[request.client] }),
            installation_path,
            warning && renderMessage(warning),
            ...(effects.length ? effects.map(renderMessage) : [t("skills.no_file_changes")]),
          ].filter(Boolean).join("\n"));
          const abort = document.createElement("button");
          bindText(abort, () => t("skills.cancel_restore"));
          abort.addEventListener("click", () => {
            if (!current(selected) || restoreToken !== token) return;
            clearRestore();
            showRestore(backupName, selected).focus();
          });
          const accept = document.createElement("button");
          accept.className = "danger";
          bindText(accept, () => t("skills.confirm_restore"));
          accept.addEventListener("click", async () => {
            if (!current(selected) || restoreToken !== token) return;
            restoreToken = undefined;
            clearRestore();
            restoring = true;
            bindText(result, () => t("skills.restoring", { backup: backupName }));
            try {
              await invoke("skills_commit", { id, token });
              if (current(selected)) {
                await refresh(() => t("skills.restored", { backup: backupName, path: installation_path }), undefined, { name, backupName });
              }
            } catch (error) {
              if (current(selected)) {
                bindText(result, () => renderMessage(error));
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
            bindText(details, () => renderMessage(error));
            restore.disabled = false;
            restore.focus();
          }
        }
      });
      const register = document.createElement("button");
      bindText(register, () => t("skills.register_as_source"));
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
      bindText(path, installation_path);
      bindText(result, () => names.length ? t("skills.choose_compare") : t("skills.no_backups"));
      for (const backupName of names) {
        const button = document.createElement("button");
        bindText(button, backupName);
        bindText(button, () => t("skills.compare_name", { backup: backupName }), "aria-label");
        button.addEventListener("click", () => {
          if (restoring || request.generation !== generation) return;
          const selected = ++selection;
          clearRestore();
          bindText(result, () => t("skills.comparing", { backup: backupName }));
          void showComparison(backupName, selected);
        });
        controls.append(button);
      }
      if (openBackup && names.includes(openBackup)) await showComparison(openBackup, ++selection);
    } catch (error) {
      if (request.generation === generation) bindText(result, () => renderMessage(error));
    }
  }

  async function prepare(name, action, label, { revision, repository, profile: selectedProfile, target_path: target }) {
    const request = generation;
    const selectedClient = client.value;
    lockRows(true);
    bindText(status, () => t("skills.checking_skill"));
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
      const state = (sync ?? conversion)?.state;
      const replacesLocal = state === "Copy changed" || state === "Both changed" || nameSync?.replaces_local_edits;
      const review = (render) => bindText(text, () => [
        render(),
        replacesLocal ? t("skills.replace_local") : "",
        reason ? (reconnect ? "\n" : " ") + renderMessage(reason) : "",
      ].join(""));
      if (sync) {
        review(() => t("skills.sync_review", { name, client: clientName, state: skillState(sync.state), source: sync.source_path, target: targetPath }));
      } else if (conversion) {
        const toLink = action === "convertToLink";
        const direction = () => t(toLink ? "skills.copy_to_link" : "skills.link_to_copy");
        const effect = () => t(toLink ? "skills.link_effect" : "skills.copy_effect");
        review(() => t("skills.convert_review", { name, client: clientName, direction: direction(), source: conversion.source_path, target: targetPath, effect: effect() }));
      } else if (nameSync) {
        review(() => t("skills.apply_name_review", { client: clientName, mode: modeLabel(nameSync.mode), target: targetPath, next: nameSync.new_path, source: nameSync.source_path }));
      } else if (reconnect) {
        const scope = () => t(id == null ? "skills.global" : "skills.workspace");
        text.className = "skill-change-preview";
        review(() => [
          t("skills.reconnect_review", { name, profile: profileLabelFor(selectedProfile), scope: scope(), client: clientName }),
          t("skills.installation_detail", { path: targetPath }),
          t("skills.old_destination", { path: reconnect.old_destination }),
          t("skills.new_source", { path: reconnect.source_path }),
        ].join("\n"));
      } else if (cleanup) {
        const scope = () => t(id == null ? "skills.global" : "skills.workspace");
        text.className = "skill-change-preview";
        review(() => [
          t("skills.cleanup_review", { name, profile: profileLabelFor(selectedProfile), scope: scope(), client: clientName }),
          t("skills.installation_detail", { path: targetPath }),
          t("skills.old_destination", { path: cleanup.old_destination }),
          cleanup.updates_record ? t("skills.remove_record") : t("skills.remove_only_link"),
        ].join("\n"));
      } else {
        review(() => t("skills.change_review", { label: message(label), name, client: clientName, path: targetPath }));
      }

      const accept = () => cleanup ? t("skills.confirm_cleanup") : reconnect ? t("skills.confirm_reconnection") : nameSync ? t("skills.confirm_name") : conversion ? t("skills.confirm_conversion") : sync ? t("skills.confirm_sync") :
        action === "remove" ? t("skills.confirm_removal") : t("skills.confirm_installation");
      const verb = () => cleanup ? t("skills.cleaned") : reconnect ? t("skills.reconnected") : nameSync ? t("skills.renamed") : conversion ? t("skills.converted") :
        sync ? t("skills.synced") : action === "remove" ? t("skills.removed") : t("skills.installed");
      let preview = text;
      if (sync) {
        const effects = document.createElement("ul");
        effects.className = "skill-sync-effects";
        bindText(effects, () => t("skills.sync_effects"), "aria-label");
        effects.tabIndex = 0;
        for (const effect of sync.effects) {
          const row = document.createElement("li");
          bindText(row, () => renderMessage(effect));
          effects.append(row);
        }
        preview = document.createElement("div");
        preview.className = "skill-sync-preview";
        preview.append(text, effects);
      }
      confirm(request, token, preview, accept, () => t("skills.change_done", { verb: verb(), name }), {
        destructive: action === "remove" || Boolean(cleanup),
        expandedLink: reconnect ? name : undefined,
      });
    } catch (error) {
      if (request === generation) await refresh(() => renderMessage(error));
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
      bindText(status, () => t("skills.checking_target"));
      const preview = await invoke("skills_preview_target_registration", { request, path: folder });
      if (request.generation !== generation) {
        cancel(preview.token);
        return;
      }
      const group = document.createElement("div");
      group.className = "skill-sync-preview";
      if (preview.project) {
        const workspace = document.createElement("p");
        bindText(workspace, () => t("skills.workspace_detail", { path: preview.project }));
        group.append(workspace);
      }
      const heading = document.createElement("p");
      bindText(heading, () => t("skills.register_target", { client: clients[request.client], path: preview.path }));
      group.append(heading);
      if (preview.installations.length) {
        const list = document.createElement("ul");
        list.className = "skill-sync-effects";
        bindText(list, () => t("skills.register_effects"), "aria-label");
        list.tabIndex = 0;
        for (const { name, mode, path } of preview.installations) {
          const row = document.createElement("li");
          bindText(row, () => `${name} · ${modeLabel(mode)} · ${path}`);
          list.append(row);
        }
        group.append(list);
      } else {
        const empty = document.createElement("p");
        bindText(empty, () => t("skills.no_installation"));
        group.append(empty);
      }
      for (const warning of preview.review) {
        const item = document.createElement("p");
        bindText(item, warning);
        group.append(item);
      }
      confirm(request.generation, preview.token, group,
        () => preview.review.length ? t("skills.confirm_risk") : t("skills.confirm_registration"),
        () => t("skills.registered_target", { path: preview.path }),
        { onSuccess: () => { selectedTarget = preview.path; } });
    } catch (error) {
      if (request.generation === generation) bindText(status, () => renderMessage(error));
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
    bindText(status, () => t("skills.checking_registration"));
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
        bindText(paragraph, text);
        group.append(paragraph);
      }
      function showList(label, entries) {
        const list = document.createElement("ul");
        list.className = "skill-sync-effects";
        bindText(list, label, "aria-label");
        list.tabIndex = 0;
        for (const entry of entries) {
          const row = document.createElement("li");
          bindText(row, entry);
          list.append(row);
        }
        group.append(list);
      }
      describe(() => preview.project ? t("skills.workspace_detail", { path: preview.project }) : t("skills.global_skills"));
      describe(() => t("skills.unregister_target", { client: clients[request.client], path: preview.path }));
      describe(() => t("skills.unregister_effect"));
      if (preview.unavailable) describe(preview.unavailable);
      else if (!preview.installations?.length) describe(() => t("skills.none_installed"));
      else {
        showList(() => t("skills.keep_installations"), preview.installations.map(({ name, mode, destination }) =>
          () => [name, modeLabel(mode), destination].filter(Boolean).join(" · ")));
      }
      if (preview.placements.length) {
        describe(() => t("skills.remove_records"));
        showList(() => t("skills.remove_records"),
          preview.placements.map(({ name, mode, stops_enrollment }) => () =>
            `${name} · ${modeLabel(mode)} · ${stops_enrollment ? t("skills.end_enrollment") : t("skills.keep_enrollment")}`));
      }
      confirm(request.generation, preview.token, group, () => t("skills.confirm_unregistration"),
        () => t("skills.unregistered_target", { path: preview.path }), { onSuccess: () => { selectedTarget = undefined; } });
    } catch (error) {
      if (request.generation === generation) bindText(status, () => renderMessage(error));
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
    bindText(repositoryError, "");
    try {
      await chooseRepository(repositoryInfo.revision);
    } catch (error) {
      bindText(repositoryError, () => renderMessage(error));
    }
  });
  async function saveArchive(button, name, info) {
    if (inventory !== info || button.disabled) return;
    button.disabled = true;
    bindText(repositoryError, "");
    try {
      const savedPath = await exportSkillArchive(name, info.repository, info.revision);
      if (inventory === info && savedPath) {
        bindText(repositoryError, () => t("skills.exported", { name, path: savedPath }));
      }
    } catch (error) {
      if (inventory === info) bindText(repositoryError, () => renderMessage(error));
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
    bindText(repositoryError, "");
    try {
      const result = await action(repository, repositoryInfo.revision, repositoryInfo.profile);
      if (request === generation && result) {
        const loading = refresh(() => t("skills.source_done", { verb: t(resultVerb), name: result.name, path: result.path }));
        request = generation;
        await loading;
      }
    } catch (error) {
      if (request === generation) bindText(repositoryError, () => renderMessage(error));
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
    bindText(repositoryError, "");
    try {
      await switchProfile(next);
    } catch (error) {
      bindText(repositoryError, () => renderMessage(error));
    } finally {
      profile.disabled = false;
    }
  });
  return { panel, refresh, leave, sourceViewer };
}
