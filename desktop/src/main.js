import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import "./style.css";
import { createCodexPanel } from "./codex.js";
import { createEditor } from "./editor.js";
import { confirmDocument } from "./file-dialogs.js";
import { renderExternalActivity } from "./external.js";
import { createRecentFolders } from "./recent.js";
import { findGithubSkill } from "./github-skill.js";
import { createSkillDiagnostics } from "./skill-diagnostics.js";
import { createSkillsPanel } from "./skills.js";
import { attachTerminalIme } from "./terminal-ime.js";
import {
  addActionGroup, closeActionMenu, createActionMenu, decorateButton, describeButton, installIconHints,
} from "./controls.js";

const element = (id) => document.getElementById(id);
decorateButton(element("open"), "add", "Open folder", "⌘O");
decorateButton(element("open-empty"), "folder", "Open folder", "⌘O");
decorateButton(element("close"), "close", "Close workspace");
decorateButton(element("recent-toggle"), "recent", "Recent folders");
decorateButton(element("recent-cancel"), "close", "Close recent folders");
for (const [id, icon] of [
  ["terminal-view", "terminal"], ["codex-view", "codex"], ["editor-view", "editor"],
  ["skills-view", "skills"], ["global-skills-view", "skills"], ["plugins-toggle", "plugins"],
]) decorateButton(element(id), icon);
installIconHints();
const list = element("workspaces");
const tabs = element("workspace-tabs");
const panels = element("panels");
const dialog = element("confirm");
const archiveDialog = element("skill-archive-dialog");
const createSkillDialog = element("skill-create-dialog");
element("skill-archive-cancel").addEventListener("click", () => archiveDialog.close("cancel"));
element("skill-create-cancel").addEventListener("click", () => createSkillDialog.close("cancel"));
const globalSkillsView = element("global-skills");
const globalSkillsButton = element("global-skills-view");
const diagnostics = createSkillDiagnostics(element("skill-diagnostics-dialog"), invoke);
const globalSkills = createSkillsPanel(
  { id: null }, chooseSkillsRepository, switchSkillsProfile,
  {
    createSkill, importLocalSkill, importSkillArchive, importGithubSkill, exportSkillArchive, diagnostics,
    chooseTargetDirectory: () => open({ directory: true, title: "Choose a global skill installation folder" }),
  },
);
globalSkills.panel.hidden = false;
globalSkillsView.append(globalSkills.panel);
const workspaces = new Map();
const pluginsToggle = element("plugins-toggle");
const pluginsView = element("plugins");
let pluginActivity;
let pluginViewState;
let pluginQuery = 0;
let changingPlugin = false;
let pluginActionError;
let pluginNotice;
let selected;
let choosing = false;
let closing = false;
let removingRecentFolder = false;
let refreshingExternal = false;
let externalRefreshPending = false;
const recentFolders = createRecentFolders(
  element,
  () => invoke("recent_folders"),
  openRecentFolder,
  canOpenFolder,
  forgetRecentFolder,
);

function report(error) {
  const alert = element("error");
  alert.hidden = !error;
  alert.textContent = error ? String(error) : "";
}

async function refreshExternalActivity() {
  externalRefreshPending = true;
  if (refreshingExternal) return;
  refreshingExternal = true;
  try {
    while (externalRefreshPending && workspaces.size) {
      externalRefreshPending = false;
      const { status, folders } = await invoke("external_activity");
      // A newer scan or a change to the open folders supersedes this response.
      if (externalRefreshPending) continue;
      for (const [id, workspace] of workspaces) {
        renderExternalActivity(workspace.external, status, folders[id]);
      }
    }
  } catch {
    for (const workspace of workspaces.values()) {
      renderExternalActivity(workspace.external, "unavailable");
    }
  } finally {
    refreshingExternal = false;
  }
}

function resize(workspace) {
  if (workspace !== selected || workspace.view !== "terminal" || !workspace.container.clientWidth) return;
  workspace.fit.fit();
}

function setStatus(workspace, text) {
  workspace.status.hidden = !text || workspace.view !== "terminal";
  workspace.status.firstElementChild.textContent = text;
}

function select(workspace) {
  closeActionMenu();
  if (!globalSkillsView.hidden) {
    globalSkills.leave();
    globalSkillsView.hidden = true;
    panels.hidden = false;
    globalSkillsButton.setAttribute("aria-pressed", "false");
  }
  if (selected !== workspace) selected?.skills.leave();
  selected = workspace;
  for (const item of workspaces.values()) {
    const active = item === selected;
    item.button.setAttribute("aria-current", String(active));
    item.tab.setAttribute("aria-selected", String(active));
    item.tab.tabIndex = active ? 0 : -1;
    item.panel.hidden = !active;
  }
  element("tab-bar").hidden = !workspace;
  element("empty").hidden = Boolean(workspace);
  element("workspace-bar").hidden = !workspace;
  if (workspace) {
    workspace.tab.scrollIntoView({ block: "nearest", inline: "nearest" });
    const path = element("path");
    path.textContent = workspace.path;
    path.title = workspace.path;
    describeButton(element("close"), `Close workspace · ${workspace.path}`);
    showView(workspace, workspace.view);
  } else {
    element("open-empty").focus();
  }
}

function toggleGlobalSkills() {
  closeActionMenu();
  closePlugins();
  recentFolders.close();
  if (!globalSkillsView.hidden) {
    select(selected);
    return;
  }
  selected?.skills.leave();
  selected?.button.setAttribute("aria-current", "false");
  selected?.tab.setAttribute("aria-selected", "false");
  element("empty").hidden = true;
  element("workspace-bar").hidden = true;
  panels.hidden = true;
  globalSkillsView.hidden = false;
  globalSkillsButton.setAttribute("aria-pressed", "true");
  void globalSkills.refresh();
}

function updateTabLabels() {
  const groups = new Map();
  for (const workspace of workspaces.values()) {
    if (!groups.has(workspace.name)) groups.set(workspace.name, []);
    groups.get(workspace.name).push(workspace);
  }
  for (const group of groups.values()) {
    for (const workspace of group) {
      const parent = workspace.path.split("/").slice(1, -1);
      let label = "";
      if (group.length > 1) {
        for (let length = 1; length <= parent.length; length++) {
          const suffix = parent.slice(-length).join("/");
          if (!group.some((other) => other !== workspace &&
            other.path.split("/").slice(1, -1).slice(-length).join("/") === suffix)) {
            label = suffix;
            break;
          }
        }
        label ||= `/${parent.join("/")}`;
      }
      for (const context of [workspace.tabPath, workspace.sidebarPath]) {
        context.textContent = label;
        context.hidden = !label;
      }
    }
  }
}

function focusTerminal(workspace) {
  if (globalSkillsView.hidden && workspace === selected && workspace?.view === "terminal" &&
      !document.querySelector("dialog[open], :popover-open") && !choosing) {
    workspace.terminal.focus();
  }
}

function showView(workspace, view) {
  closeActionMenu();
  workspace.view = view;
  workspace.container.hidden = view !== "terminal";
  workspace.status.hidden = view !== "terminal" || !workspace.status.firstElementChild.textContent;
  workspace.codex.panel.hidden = view !== "codex";
  workspace.editor.panel.hidden = view !== "editor";
  workspace.skills.panel.hidden = view !== "skills";
  workspace.external.details.classList.toggle("outside-terminal", view !== "terminal");
  element("terminal-view").setAttribute("aria-pressed", String(view === "terminal"));
  element("codex-view").setAttribute("aria-pressed", String(view === "codex"));
  element("editor-view").setAttribute("aria-pressed", String(view === "editor"));
  element("skills-view").setAttribute("aria-pressed", String(view === "skills"));
  if (view === "skills") workspace.skills.refresh();
  else workspace.skills.leave();
  requestAnimationFrame(() => {
    resize(workspace);
    focusTerminal(workspace);
    if (workspace === selected && view === "editor") workspace.editor.focus();
  });
}

function renderRequests() {
  const requests = element("requests");
  const focused = requests.contains(document.activeElement) && document.activeElement;
  const existing = new Map(Array.from(requests.children, (item) => [item.requestKey, item]));
  let position = requests.firstElementChild;
  let count = 0;
  for (const workspace of workspaces.values()) {
    const pending = workspace.codex.requests();
    const session = workspace.codex.session();
    workspace.badge.hidden = pending.length === 0;
    workspace.badge.textContent = pending.length ? `${pending.length} waiting` : "";
    workspace.tabBadge.hidden = !pending.length;
    workspace.tabBadge.textContent = String(pending.length);
    for (const entry of pending) {
      const key = JSON.stringify([workspace.id, session, entry.key]);
      let item = existing.get(key);
      existing.delete(key);
      const titled = pluginActivity?.titles.find(({ workspace: id, session: run, request }) =>
        id === workspace.id && run === session && request === entry.key);
      const title = titled?.title ?? (entry.kind === "question" ? "Question" : "Approval");
      const context = workspace.sidebarPath.hidden ? workspace.name
        : `${workspace.sidebarPath.textContent}/${workspace.name}`;
      if (!item) {
        item = document.createElement("li");
        item.requestKey = key;
        const button = document.createElement("button");
        button.className = "workspace request-link";
        button.addEventListener("click", () => {
          if (workspace.codex.session() !== session ||
              !workspace.codex.requests().some(({ key }) => key === entry.key)) return;
          workspace.view = "codex";
          select(workspace);
          workspace.codex.showRequest(entry.key);
        });
        item.append(button);
      }
      const button = item.firstElementChild;
      const label = `${context} · ${title}`;
      if (button.textContent !== label) button.textContent = label;
      button.title = `${title} · ${workspace.path}`;
      if (item === position) position = position.nextElementSibling;
      else requests.insertBefore(item, position);
      count++;
    }
  }
  for (const item of existing.values()) item.remove();
  if (focused?.isConnected && document.activeElement !== focused) focused.focus();
  element("pending").hidden = !count;
  element("pending").querySelector("h2").textContent = `Codex requests · ${count}`;
}

function renderPlugins() {
  if (pluginsView.hidden) return;
  const { profile, revision, plugins = [], error } = pluginActivity ?? {};
  const state = JSON.stringify([profile, revision, plugins, error, changingPlugin, pluginActionError, pluginNotice]);
  if (state === pluginViewState) return;
  pluginViewState = state;
  const list = element("plugins-list");
  const status = element("plugins-profile");
  const alert = element("plugins-error");
  const notice = element("plugins-notice");
  element("plugins-register").disabled = changingPlugin || !profile || Boolean(error);
  status.textContent = profile
    ? `${profile}${plugins.length || error ? "" : " · No registered plugins"}`
    : error || pluginActionError ? "" : "Loading plugins…";
  alert.textContent = pluginActionError || error || "";
  alert.hidden = !alert.textContent;
  notice.textContent = pluginNotice ?? "";
  notice.hidden = !pluginNotice;
  if (list.querySelector(":popover-open")) closeActionMenu();
  list.replaceChildren();
  for (const plugin of plugins) {
    const { manifest, root } = plugin.entry;
    const row = document.createElement("li");
    const name = document.createElement("strong");
    name.textContent = manifest.name;
    const details = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "Details";
    const description = document.createElement("p");
    description.textContent = manifest.description;
    const path = document.createElement("p");
    path.textContent = root;
    const toggle = document.createElement("button");
    toggle.textContent = plugin.enabled ? "Disable" : "Enable";
    toggle.setAttribute("aria-label", `${toggle.textContent} ${manifest.name}`);
    toggle.dataset.plugin = manifest.id;
    toggle.disabled = changingPlugin;
    toggle.addEventListener("click", () => setPluginEnabled(plugin, revision));
    const remove = document.createElement("button");
    remove.textContent = "Remove";
    remove.setAttribute("aria-label", `Remove ${manifest.name}`);
    remove.disabled = changingPlugin;
    remove.addEventListener("click", () => unregisterPlugin(plugin.entry));
    const menu = createActionMenu("More actions", { icon: "more", name: `More actions · ${manifest.name}` });
    menu.trigger.dataset.removePlugin = manifest.id;
    addActionGroup(menu.popover, "Registration", remove);
    const actions = document.createElement("div");
    actions.className = "plugin-actions";
    actions.append(toggle, menu.container);
    details.append(summary, description, path);
    row.append(name, actions, details);
    if (plugin.error) {
      const error = document.createElement("p");
      error.className = "plugin-error";
      error.textContent = plugin.error;
      row.append(error);
    }
    list.append(row);
  }
}

async function refreshPluginActivity() {
  const query = ++pluginQuery;
  try {
    const next = await invoke("plugin_activity");
    if (query !== pluginQuery) return;
    const titlesChanged = JSON.stringify(pluginActivity?.titles) !== JSON.stringify(next.titles);
    pluginActivity = next;
    if (titlesChanged) renderRequests();
    renderPlugins();
  } catch (error) {
    if (query !== pluginQuery) return;
    pluginActivity = { error: String(error) };
    renderRequests();
    renderPlugins();
  }
}

async function changePlugin(action, focus) {
  if (changingPlugin) return;
  changingPlugin = true;
  pluginActionError = undefined;
  pluginNotice = undefined;
  renderPlugins();
  try {
    await action();
  } catch (error) {
    pluginActionError = String(error);
  } finally {
    changingPlugin = false;
    renderPlugins();
    focus()?.focus();
  }
}

function setPluginEnabled(plugin, revision) {
  const id = plugin.entry.manifest.id;
  return changePlugin(async () => {
    await invoke("set_plugin_enabled", { id, revision, enabled: !plugin.enabled });
    await refreshPluginActivity();
  }, () => [...element("plugins-list").querySelectorAll("button[data-plugin]")]
    .find((button) => button.dataset.plugin === id));
}

function registerPlugin() {
  if (!canOpenFolder()) return;
  return changePlugin(async () => {
    choosing = true;
    try {
      const path = await open({ directory: true, title: "Choose a trusted Burim plugin folder" });
      if (path === null) return;
      const added = await invoke("register_plugin", { path });
      pluginNotice = added ? "Package registered." : "Package already registered.";
      await refreshPluginActivity();
    } finally {
      choosing = false;
    }
  }, () => element("plugins-register"));
}

function unregisterPlugin(entry) {
  if (!canOpenFolder()) return;
  const confirmation = element("plugin-remove-dialog");
  const { id, name } = entry.manifest;
  return changePlugin(async () => {
    element("plugin-remove-title").textContent = `Remove ${name}?`;
    element("plugin-remove-path").textContent = entry.root;
    confirmation.returnValue = "cancel";
    const closed = new Promise((resolve) => {
      confirmation.addEventListener("close", resolve, { once: true });
    });
    confirmation.showModal();
    await closed;
    if (confirmation.returnValue !== "remove") return;
    await invoke("unregister_plugin", { selected: entry });
    pluginNotice = "Registration removed.";
    await refreshPluginActivity();
  }, () => [...element("plugins-list").querySelectorAll("button[data-remove-plugin]")]
    .find((button) => button.dataset.removePlugin === id) ?? element("plugins-register"));
}

async function start(workspace) {
  if (workspace.starting || workspace.running) return;
  workspace.starting = true;
  workspace.terminal.reset();
  setStatus(workspace, "Starting shell…");
  workspace.status.lastElementChild.hidden = true;
  resize(workspace);
  const output = new Channel();
  let ended = false;
  output.onmessage = ({ event, data }) => {
    if (!workspaces.has(workspace.id)) return;
    if (event === "output") {
      workspace.terminal.write(new Uint8Array(data));
    } else {
      ended = true;
      workspace.running = false;
      setStatus(workspace, data || "Shell exited.");
      workspace.status.lastElementChild.hidden = false;
    }
  };

  try {
    const { cols, rows } = workspace.terminal;
    await invoke("start_terminal", { id: workspace.id, cols, rows, output });
    if (!ended) {
      workspace.running = true;
      setStatus(workspace, "");
      resize(workspace);
      focusTerminal(workspace);
    }
  } catch (error) {
    setStatus(workspace, `Cannot start shell. ${error}`);
    workspace.status.lastElementChild.hidden = false;
  } finally {
    workspace.starting = false;
  }
}

function createWorkspace(folder) {
  const name = folder.path.split("/").at(-1) || "/";
  const item = document.createElement("li");
  const button = document.createElement("button");
  const title = document.createElement("span");
  const path = document.createElement("span");
  const badge = document.createElement("span");
  button.className = "workspace";
  title.textContent = name;
  path.className = "folder-path";
  badge.className = "waiting";
  badge.id = `workspace-waiting-${folder.id}`;
  badge.hidden = true;
  const externalBadge = document.createElement("span");
  externalBadge.className = "external-count";
  externalBadge.id = `workspace-external-${folder.id}`;
  button.append(title, path, externalBadge, badge);
  button.title = folder.path;
  button.setAttribute("aria-label", folder.path);
  button.setAttribute("aria-describedby", `${badge.id} ${externalBadge.id}`);
  item.append(button);
  list.append(item);

  const tab = document.createElement("button");
  const tabPath = document.createElement("span");
  const tabBadge = document.createElement("span");
  tabBadge.className = "tab-waiting";
  tabBadge.hidden = true;
  tab.id = `workspace-tab-${folder.id}`;
  tab.title = folder.path;
  tab.className = "workspace-tab";
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", `workspace-panel-${folder.id}`);
  tab.setAttribute("aria-label", `${name} ${folder.path}`);
  tab.setAttribute("aria-describedby", badge.id);
  tabPath.className = "folder-path";
  tab.append(name, tabPath, tabBadge);
  tabs.append(tab);

  const panel = document.createElement("section");
  panel.id = `workspace-panel-${folder.id}`;
  panel.setAttribute("role", "tabpanel");
  panel.setAttribute("aria-labelledby", tab.id);
  panel.className = "session";
  panel.hidden = true;
  const container = document.createElement("div");
  container.className = "terminal";
  const status = document.createElement("div");
  status.className = "session-status";
  status.setAttribute("role", "status");
  const statusText = document.createElement("span");
  const restart = document.createElement("button");
  restart.textContent = "Restart shell";
  status.append(statusText, restart);
  panel.append(container, status);
  panels.append(panel);

  const terminal = new Terminal({
    fontFamily: 'Menlo, "Courier New", monospace',
    fontSize: 13,
    cursorBlink: true,
    theme: { background: "#121a20", foreground: "#e6eff1", cursor: "#85e2ca" },
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  const workspace = {
    ...folder, name, button, tab, tabPath, tabBadge, sidebarPath: path,
    panel, container, status, terminal, fit, badge, view: "terminal",
  };
  workspace.codex = createCodexPanel(workspace, renderRequests);
  workspace.editor = createEditor(workspace, report);
  workspace.skills = createSkillsPanel(workspace, chooseSkillsRepository, switchSkillsProfile, {
    diagnostics,
    chooseTargetDirectory: () => open({
      directory: true, title: "Choose a skill installation folder inside this workspace", defaultPath: workspace.path,
    }),
  });
  const externalPanel = document.createElement("details");
  externalPanel.className = "external-activity";
  externalPanel.setAttribute("aria-label", "External CLIs");
  const externalHeading = document.createElement("summary");
  const externalStatus = document.createElement("p");
  externalStatus.setAttribute("role", "status");
  const externalList = document.createElement("ul");
  workspace.external = {
    badge: externalBadge, status: externalStatus, list: externalList,
    details: externalPanel, summary: externalHeading,
  };
  renderExternalActivity(workspace.external, "checking");
  externalPanel.append(externalHeading, externalStatus, externalList);
  panel.append(workspace.codex.panel, workspace.editor.panel, workspace.skills.panel, externalPanel);
  button.addEventListener("click", () => select(workspace));
  tab.addEventListener("click", () => select(workspace));
  restart.addEventListener("click", () => start(workspace));
  let pendingInput = Promise.resolve();
  terminal.onData((data) => {
    if (workspace === selected && workspace.view === "terminal" && workspace.running && !dialog.open && !choosing && !closing) {
      pendingInput = pendingInput
        .then(() => invoke("write_terminal", { id: folder.id, data }))
        .catch(report);
    }
  });
  terminal.onResize(({ cols, rows }) => {
    if (workspace.running) invoke("resize_terminal", { id: folder.id, cols, rows }).catch(report);
  });
  const observer = new ResizeObserver(() => resize(workspace));
  observer.observe(container);
  workspace.dispose = () => {
    observer.disconnect();
    workspace.disposeIme?.();
    terminal.dispose();
    workspace.codex.dispose();
    item.remove();
    tab.remove();
    panel.remove();
  };
  return workspace;
}

function canOpenFolder() {
  return !choosing && !closing && !removingRecentFolder && !document.querySelector("dialog[open]");
}

async function forgetRecentFolder(path, revision) {
  removingRecentFolder = true;
  try {
    return await invoke("forget_recent_folder", { path, revision });
  } finally {
    removingRecentFolder = false;
  }
}

async function openWorkspace(path, revision = null) {
  const folder = await invoke("register_folder", { path, revision });
  let workspace = workspaces.get(folder.id);
  if (workspace) {
    select(workspace);
  } else {
    workspace = createWorkspace(folder);
    workspaces.set(folder.id, workspace);
    updateTabLabels();
    select(workspace);
    workspace.terminal.open(workspace.container);
    workspace.disposeIme = attachTerminalIme(workspace.terminal);
    void refreshExternalActivity();
    await start(workspace);
  }
  if (folder.history_error) {
    report(`Opened workspace. Cannot save recent folders: ${folder.history_error}`);
  }
}

async function openRecentFolder(path, revision) {
  choosing = true;
  report();
  try {
    await openWorkspace(path, revision);
  } finally {
    choosing = false;
  }
  if (selected.view === "terminal") focusTerminal(selected);
  else selected.tab.focus();
}

async function openFolder() {
  if (!canOpenFolder()) return;
  choosing = true;
  report();
  try {
    const path = await open({ directory: true, title: "Open a workspace folder" });
    if (path === null) return;
    await openWorkspace(path);
    void recentFolders.refresh();
  } catch (error) {
    report(error);
  } finally {
    choosing = false;
    focusTerminal(selected);
  }
}

async function refreshSkillsContext() {
  if (!globalSkillsView.hidden) await globalSkills.refresh();
  else if (selected?.view === "skills") await selected.skills.refresh();
}

async function switchSkillsProfile(profile) {
  if (choosing || closing) throw new Error("Wait for the current action, then try again.");
  choosing = true;
  recentFolders.clear();
  try {
    await invoke("skills_switch_profile", { profile });
    pluginActionError = undefined;
    void refreshPluginActivity();
    await refreshSkillsContext();
  } finally {
    choosing = false;
    void recentFolders.refresh();
  }
}

async function chooseSkillsRepository(revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await open({ directory: true, title: "Choose Main Repository" });
    if (path === null) return;
    await invoke("skills_choose_repository", { path, revision });
    await refreshSkillsContext();
    void recentFolders.refresh();
  } finally {
    choosing = false;
  }
}

async function importLocalSkill(repository, revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await open({ directory: true, title: "Choose a local skill folder" });
    if (path === null) return;
    return await invoke("skills_import_folder", { path, repository, revision });
  } finally {
    choosing = false;
  }
}

async function askSkillName(prompt, input, initialName) {
  input.value = initialName;
  prompt.returnValue = "cancel";
  const closed = new Promise((resolve) => {
    prompt.addEventListener("close", resolve, { once: true });
  });
  prompt.showModal();
  input.select();
  await closed;
  return prompt.returnValue === "confirm" ? input.value : null;
}

async function createSkill(repository, revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const name = await askSkillName(createSkillDialog, element("skill-create-name"), "");
    if (name === null) return;
    return await invoke("skills_create", { name, repository, revision });
  } finally {
    choosing = false;
  }
}

async function exportSkillArchive(name, repository, revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await save({
      title: "Export skill archive",
      defaultPath: `${name}.json`,
      filters: [{ name: "Skill archive", extensions: ["json"] }],
    });
    if (path === null) return;
    await invoke("skills_export_archive", { path, name, repository, revision });
    return path;
  } finally {
    choosing = false;
  }
}

async function importSkillArchive(repository, revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await open({ title: "Choose a skill archive" });
    if (path === null) return;
    const suggestedName = await invoke("skills_archive_name", { path });
    const name = await askSkillName(archiveDialog, element("skill-archive-name"), suggestedName);
    if (name === null) return;
    return await invoke("skills_import_archive", { path, name, repository, revision });
  } finally {
    choosing = false;
  }
}

async function importGithubSkill(repository, revision, profile) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    return await findGithubSkill({ repository, revision, profile });
  } finally {
    choosing = false;
  }
}

function confirmClose(quit, workspaces) {
  element("confirm-title").textContent = quit ? "Quit Burim?" : "Close this workspace?";
  element("confirm-paths").textContent = workspaces.map(({ path }) => path).join("\n");
  element("confirm-action").textContent = quit ? "Quit Burim" : "Close workspace";
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "confirm"), { once: true });
  });
}

async function closeWorkspace(quit = false) {
  const sourceEditor = globalSkills.sourceViewer;
  if (closing || choosing || (!quit && !selected)
    || (quit && sourceEditor.busy())
    || Array.from(workspaces.values()).some(({ editor }) => editor.busy())) return;
  closing = true;
  closeActionMenu();
  report();
  const workspace = selected;
  try {
    const candidates = quit ? Array.from(workspaces.values()) : [workspace];
    const active = await Promise.all(candidates.map(({ id }) => invoke("terminal_running", { id })));
    if (active.some(Boolean) && !await confirmClose(quit, candidates.filter((_, index) => active[index]))) return;
    if (quit && sourceEditor.busy()) return;
    const saves = [];
    let saveSource = false;
    if (quit && sourceEditor.dirty()) {
      const decision = await confirmDocument(sourceEditor.fullPath());
      if (decision === "cancel") return;
      saveSource = decision === "save";
    }
    for (const candidate of candidates) {
      if (!candidate.editor.dirty()) continue;
      const decision = await confirmDocument(candidate.editor.fullPath());
      if (decision === "cancel") {
        candidate.view = "editor";
        select(candidate);
        return;
      }
      if (decision === "save") saves.push(candidate);
    }
    if (saveSource && !await sourceEditor.save()) return;
    for (const candidate of saves) {
      if (!await candidate.editor.save()) {
        candidate.view = "editor";
        select(candidate);
        return;
      }
    }
    for (const candidate of candidates) candidate.skills.leave();
    if (quit) {
      await invoke("quit");
    } else {
      await invoke("close_workspace", { id: workspace.id });
      workspaces.delete(workspace.id);
      workspace.dispose();
      updateTabLabels();
      renderRequests();
      select(workspaces.values().next().value);
      void refreshExternalActivity();
    }
  } catch (error) {
    report(error);
  } finally {
    closing = false;
    focusTerminal(selected);
  }
}

element("open").addEventListener("click", openFolder);
globalSkillsButton.addEventListener("click", toggleGlobalSkills);
function closePlugins() {
  if (pluginsView.hidden) return;
  closeActionMenu();
  pluginsView.hidden = true;
  pluginsToggle.setAttribute("aria-expanded", "false");
}
element("recent-toggle").addEventListener("click", () => {
  if (!element("recent-folders").hidden) closePlugins();
});
pluginsToggle.addEventListener("click", async () => {
  if (!pluginsView.hidden) {
    closePlugins();
    return;
  }
  recentFolders.close();
  closeActionMenu();
  pluginsView.hidden = false;
  pluginsToggle.setAttribute("aria-expanded", "true");
  pluginActionError = undefined;
  pluginNotice = undefined;
  renderPlugins();
  try {
    await invoke("refresh_plugins");
  } catch (error) {
    pluginActionError = String(error);
  }
  await refreshPluginActivity();
});
pluginsView.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.isComposing) return;
  event.preventDefault();
  closePlugins();
  pluginsToggle.focus();
});
element("plugins-register").addEventListener("click", registerPlugin);
element("open-empty").addEventListener("click", openFolder);
element("close").addEventListener("click", () => closeWorkspace());
element("terminal-view").addEventListener("click", () => showView(selected, "terminal"));
element("codex-view").addEventListener("click", () => showView(selected, "codex"));
element("editor-view").addEventListener("click", () => showView(selected, "editor"));
element("skills-view").addEventListener("click", () => showView(selected, "skills"));
tabs.addEventListener("keydown", (event) => {
  const ordered = Array.from(tabs.children);
  const current = ordered.indexOf(event.target);
  if (current === -1) return;
  const last = ordered.length - 1;
  let next;
  switch (event.key) {
    case "ArrowLeft": next = current === 0 ? last : current - 1; break;
    case "ArrowRight": next = current === last ? 0 : current + 1; break;
    case "Home": next = 0; break;
    case "End": next = last; break;
    default: return;
  }
  event.preventDefault();
  ordered[next].focus();
});
listen("quit-requested", () => closeWorkspace(true)).catch(report);
listen("external-activity-changed", refreshExternalActivity).then(refreshExternalActivity).catch(report);
listen("plugin-activity-changed", refreshPluginActivity).then(refreshPluginActivity).catch(report);
window.addEventListener("keydown", (event) => {
  if (event.metaKey && !event.isComposing && !event.repeat && event.key === "o") {
    event.preventDefault();
    event.stopPropagation();
    openFolder();
  }
}, true);
