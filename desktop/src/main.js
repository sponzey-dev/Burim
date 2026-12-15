import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Terminal } from "@xterm/xterm";
import { advanceAgentState, terminalState } from "./agent-state.js";
import { createTerminal } from "./terminal.js";
import "@xterm/xterm/css/xterm.css";
import { createEditor } from "./editor.js";
import { confirmDocument } from "./file-dialogs.js";
import { renderExternalActivity } from "./external.js";
import { createRecentFolders } from "./recent.js";
import { findGithubSkill } from "./github-skill.js";
import { createSkillDiagnostics } from "./skill-diagnostics.js";
import { createSkillsPanel } from "./skills.js";
import { createExplorer } from "./explorer.js";
import { bindMessage, bindText, renderMessage, setLocale, t } from "./i18n.js";
import {
  addActionGroup, closeActionMenu, createActionMenu, decorateButton, describeButton, installIconHints,
} from "./controls.js";

const element = (id) => document.getElementById(id);
let receivedLanguageChange = false;
await listen("language-changed", ({ payload }) => {
  receivedLanguageChange = true;
  setLocale(payload.locale);
}).catch(report);
await invoke("current_language").then(({ locale }) => {
  if (!receivedLanguageChange) setLocale(locale);
}).catch(report);
updateTerminalStrings();
listen("language-save-failed", ({ payload }) => report(payload)).catch(report);
for (const [id, icon, key, shortcut] of [
  ["open", "add", "ui.open_folder", "⌘O"],
  ["open-empty", "folder", "ui.open_folder", "⌘O"],
  ["new-terminal", "add", "ui.new_terminal"],
  ["recent-toggle", "recent", "ui.recent_folders"],
  ["recent-cancel", "close", "ui.close_recent"],
]) {
  const button = element(id);
  delete button.dataset.i18n;
  button.dataset.i18nIcon = key;
  if (shortcut) button.dataset.i18nShortcut = shortcut;
  decorateButton(button, icon, t(key), shortcut);
}
for (const [id, icon] of [
  ["global-skills-view", "skills"], ["plugins-toggle", "plugins"],
]) decorateButton(element(id), icon);
installIconHints();
for (const header of document.querySelectorAll(".side-section > button")) {
  const content = element(header.getAttribute("aria-controls"));
  header.onclick = () => {
    content.hidden = !content.hidden;
    header.setAttribute("aria-expanded", String(!content.hidden));
  };
}
const list = element("workspaces");
const tabs = element("work-tabs");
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
    chooseTargetDirectory: () => open({ directory: true, title: t("ui.global_skill_target") }),
  },
);
globalSkills.panel.hidden = false;
globalSkillsView.append(globalSkills.panel);
const workspaces = new Map();
document.addEventListener("burim-language-changed", () => {
  updateTerminalStrings();
  for (const workspace of workspaces.values()) {
    renderExternalActivity(workspace.external, workspace.external.scan, workspace.external.folder);
  }
  renderAgents();
  for (const workspace of workspaces.values()) workspace.items.forEach(updateTab);
});

function updateTerminalStrings() {
  Terminal.strings.promptLabel = t("terminal.input");
  Terminal.strings.tooMuchOutput = t("terminal.too_much_output");
}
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
  bindText(alert, error ? () => renderMessage(error) : "");
}

async function refreshExternalActivity() {
  externalRefreshPending = true;
  if (refreshingExternal) return;
  refreshingExternal = true;
  try {
    while (externalRefreshPending && workspaces.size) {
      externalRefreshPending = false;
      const { status, folders, terminals } = await invoke("external_activity")
        .catch(() => ({ status: "unavailable", folders: {}, terminals: {} }));
      // A newer scan or a change to the open folders supersedes this response.
      if (externalRefreshPending) continue;
      for (const [id, workspace] of workspaces) {
        renderExternalActivity(workspace.external, status, folders[id]);
        for (const item of workspace.items) {
          if (!item.terminalId) continue;
          const terminalId = item.terminalId();
          const agent = terminals[terminalId];
          if (item.agent?.terminalId !== terminalId || item.agent?.pid !== agent?.pid ||
              item.agent?.started !== agent?.started || item.agent?.name !== agent?.name) {
            item.agentStatus = undefined;
          }
          item.agent = agent && { ...agent, terminalId };
          if (item.agent) updateAgentState(workspace, item);
        }
      }
    }
  } finally {
    refreshingExternal = false;
    renderAgents();
  }
}

function canInput() {
  return !closing && !choosing && !document.querySelector("dialog[open], :popover-open");
}

function focusTerminal(workspace) {
  if (workspace && workspace === selected && workspace.active?.kind === "terminal") workspace.active.focus();
}

function select(workspace, target = workspace?.active) {
  closeActionMenu();
  if (!globalSkillsView.hidden) {
    globalSkills.leave();
    globalSkillsView.hidden = true;
    globalSkillsButton.setAttribute("aria-pressed", "false");
  }
  selected = workspace;
  for (const item of workspaces.values()) {
    const active = item === workspace;
    item.button.setAttribute("aria-current", String(active));
    item.panel.hidden = item.tree.hidden = !active;
    for (const tab of item.items) tab.row.hidden = !active;
  }
  for (const id of ["explorer", "agents", "tab-bar"]) element(id).hidden = !workspace;
  element("empty").hidden = Boolean(workspace);
  if (workspace) {
    workspace.button.scrollIntoView({ block: "nearest" });
    activate(workspace, target);
  } else {
    element("no-tabs").hidden = panels.hidden = true;
    element("open-empty").focus();
  }
}

function toggleGlobalSkills() {
  closeActionMenu();
  closePlugins();
  recentFolders.close();
  if (!globalSkillsView.hidden) return select(selected);
  selected?.button.setAttribute("aria-current", "false");
  for (const id of ["explorer", "agents", "tab-bar", "empty", "no-tabs", "panels"]) element(id).hidden = true;
  globalSkillsView.hidden = false;
  globalSkillsButton.setAttribute("aria-pressed", "true");
  void globalSkills.refresh();
}

function updateTab(item) {
  const name = item.name();
  item.label.textContent = name;
  item.tab.title = item.path || name;
  item.row.classList.toggle("dirty", Boolean(item.dirty?.()));
  item.tab.setAttribute("aria-label", (item.path || name) + (item.dirty?.() ? " · " + t("editor.modified") : ""));
  describeButton(item.remove, t("ui.close_item", { name: item.path || name }));
}

function activate(workspace, item, focus = true) {
  workspace.lastOpen++;
  workspace.active = item;
  for (const entry of workspace.items) {
    const active = entry === item;
    entry.panel.hidden = !active;
    entry.tab.setAttribute("aria-selected", String(active));
    entry.tab.tabIndex = active ? 0 : -1;
  }
  if (workspace !== selected || !globalSkillsView.hidden) return;
  panels.hidden = !item;
  element("no-tabs").hidden = Boolean(item);
  if (!item) return element("first-terminal").focus();
  item.row.scrollIntoView({ block: "nearest", inline: "nearest" });
  workspace.explorer?.mark(item.path);
  item.resize?.();
  if (isCurrentAgent(item) && updateAgentState(workspace, item)) renderAgents();
  if (!focus) return;
  requestAnimationFrame(() => {
    if (workspace === selected && workspace.active === item && canInput() && globalSkillsView.hidden) {
      item.focus?.();
    }
  });
}

let nextTab = 0;
function addItem(workspace, item, show = true) {
  const row = document.createElement("div");
  row.className = "task-tab";
  row.hidden = workspace !== selected;
  const tab = document.createElement("button");
  tab.setAttribute("role", "tab");
  tab.id = "item-" + ++nextTab;
  item.panel.id = tab.id + "-content";
  item.panel.setAttribute("role", "tabpanel");
  item.panel.setAttribute("aria-labelledby", tab.id);
  tab.setAttribute("aria-controls", item.panel.id);
  const label = document.createElement("span");
  tab.append(label);
  decorateButton(tab, item.kind);
  const remove = decorateButton(document.createElement("button"), "close", t("editor.close"));
  Object.assign(item, { row, tab, label, remove });
  tab.onclick = () => activate(workspace, item);
  remove.onclick = () => closeItem(workspace, item);
  row.append(tab, remove);
  workspace.items.push(item);
  tabs.append(row);
  workspace.panel.append(item.panel);
  for (const entry of workspace.items) updateTab(entry);
  if (show || !workspace.active) activate(workspace, item);
  else {
    item.panel.hidden = true;
    item.tab.setAttribute("aria-selected", "false");
    item.tab.tabIndex = -1;
  }
  return item;
}

function newTerminal(workspace) {
  if (!workspace || closing) return;
  const item = createTerminal(workspace, ++workspace.sequence, canInput, report, renderAgents);
  item.terminal.onWriteParsed(() => {
    if (isCurrentAgent(item) && updateAgentState(workspace, item)) renderAgents();
  });
  addItem(workspace, item);
  return item.mount();
}

async function openFile(workspace, path) {
  if (closing || workspace.opening.has(path)) return;
  const previous = workspace.items.find(item => item.path === path);
  if (previous) return activate(workspace, previous);
  workspace.opening.add(path);
  const request = ++workspace.lastOpen;
  try {
    const doc = await invoke("editor_open", { id: workspace.id, path });
    if (!workspaces.has(workspace.id)) return;
    const item = createEditor(workspace, doc, report, () => updateTab(item));
    addItem(workspace, item, workspace === selected && request === workspace.lastOpen && globalSkillsView.hidden);
  } catch (detail) {
    if (workspace === selected) report({ key: "editor.open_failed", args: { path, detail } });
  } finally {
    workspace.opening.delete(path);
  }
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
      for (const context of [workspace.sidebarPath, workspace.agentPath]) {
        context.textContent = label;
        context.hidden = !label;
      }
    }
  }
}

function setupAgents(workspace, badge) {
  const heading = document.createElement("h3");
  heading.id = "agents-workspace-" + workspace.id;
  heading.title = workspace.path;
  const name = document.createElement("span");
  name.textContent = workspace.name;
  workspace.agentPath = document.createElement("span");
  workspace.agentPath.className = "folder-path";
  heading.append(name, workspace.agentPath);
  workspace.agents.setAttribute("aria-labelledby", heading.id);

  const details = document.createElement("details");
  details.className = "external-activity";
  bindMessage(details, "external.label", undefined, "aria-label");
  const summary = document.createElement("summary");
  const status = document.createElement("p");
  const list = document.createElement("ul");
  details.append(summary, status, list);
  workspace.external = { badge, status, list, details, summary };
  renderExternalActivity(workspace.external, "checking");
  workspace.agentRows = document.createElement("div");
  workspace.agents.append(heading, workspace.agentRows, details);
}

function isCurrentAgent(item) {
  return item?.agent && item.running() && item.agent.terminalId === item.terminalId();
}

function updateAgentState(workspace, item) {
  const previous = item.agentStatus;
  const seen = selected === workspace && workspace.active === item && globalSkillsView.hidden &&
    !item.panel.hidden && document.hasFocus();
  item.agentStatus = advanceAgentState(previous, terminalState(item), seen);
  return previous?.state !== item.agentStatus.state;
}

window.addEventListener("focus", () => {
  const item = selected?.active;
  if (isCurrentAgent(item) && updateAgentState(selected, item)) renderAgents();
});

function renderAgents() {
  let hasAgents = false;
  let emptyMessage = "ui.no_agents";
  for (const w of workspaces.values()) {
    const previous = new Map(Array.from(w.agentRows.children, row => [row.dataset.key, row]));
    let count = 0;
    for (const item of w.items) {
      if (!isCurrentAgent(item)) continue;
      const state = item.agentStatus?.state ?? "unknown";
      if (state === "blocked") count++;
      const key = item.tab.id;
      let row = previous.get(key);
      if (!row) {
        row = document.createElement("button");
        row.type = "button";
        row.dataset.key = key;
        row.append(document.createElement("span"), document.createElement("small"));
        row.onclick = () => {
          if (canOpenFolder() && workspaces.get(w.id) === w && w.items.includes(item) && isCurrentAgent(item)) {
            select(w, item);
          }
        };
        w.agentRows.append(row);
      }
      previous.delete(key);
      row.firstChild.textContent = item.agent.name + " · " + item.name();
      row.lastChild.textContent = t("ui.agent_" + state);
      row.dataset.state = state;
    }
    for (const row of previous.values()) row.remove();
    w.badge.hidden = count === 0;
    w.badge.textContent = count ? t("ui.waiting", { count }) : "";
    w.agents.hidden = !w.agentRows.childElementCount && !w.external.folder?.rows?.length;
    hasAgents ||= !w.agents.hidden;
    if (w.external.scan === "unavailable") emptyMessage = "external.unavailable";
    else if (w.external.scan === "checking" && emptyMessage === "ui.no_agents") emptyMessage = "external.checking";
  }
  const status = element("agent-list-status");
  status.hidden = hasAgents || !workspaces.size;
  const text = status.hidden ? "" : t(emptyMessage);
  if (status.textContent !== text) status.textContent = text;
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
  const profileKey = profile === "Work" ? "ui.work" : "ui.personal";
  if (profile && (plugins.length || error)) bindMessage(status, profileKey);
  else if (profile) bindMessage(status, "ui.plugin_empty", {
    get profile() { return t(profileKey); },
  });
  else bindMessage(status, error || pluginActionError ? null : "ui.plugin_loading");
  const problem = pluginActionError || error;
  bindText(alert, problem ? () => renderMessage(problem) : "");
  alert.hidden = !problem;
  bindMessage(notice, pluginNotice);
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
    bindMessage(summary, "ui.details");
    const description = document.createElement("p");
    description.textContent = manifest.description;
    const path = document.createElement("p");
    path.textContent = root;
    const toggle = document.createElement("button");
    bindMessage(toggle, plugin.enabled ? "ui.disable" : "ui.enable");
    bindMessage(toggle, plugin.enabled ? "ui.plugin_disable" : "ui.plugin_enable", { name: manifest.name }, "aria-label");
    toggle.dataset.plugin = manifest.id;
    toggle.disabled = changingPlugin;
    toggle.addEventListener("click", () => setPluginEnabled(plugin, revision));
    const remove = document.createElement("button");
    bindMessage(remove, "ui.remove");
    bindMessage(remove, "ui.plugin_remove", { name: manifest.name }, "aria-label");
    remove.disabled = changingPlugin;
    remove.addEventListener("click", () => unregisterPlugin(plugin.entry));
    const more = { name: manifest.name };
    const menu = createActionMenu(t("codex.more"), { icon: "more", name: t("ui.plugin_more", more) });
    bindMessage(menu.trigger, "ui.plugin_more", more, "aria-label");
    bindMessage(menu.trigger, "ui.plugin_more", more, "title");
    bindMessage(menu.popover, "ui.plugin_more", more, "aria-label");
    menu.trigger.dataset.removePlugin = manifest.id;
    addActionGroup(menu.popover, t("ui.registration"), remove);
    menu.popover.querySelector("strong").dataset.i18n = "ui.registration";
    const actions = document.createElement("div");
    actions.className = "plugin-actions";
    actions.append(toggle, menu.container);
    details.append(summary, description, path);
    row.append(name, actions, details);
    if (plugin.error) {
      const error = document.createElement("p");
      error.className = "plugin-error";
      bindText(error, () => renderMessage(plugin.error));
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
    pluginActivity = next;
    renderPlugins();
  } catch (error) {
    if (query !== pluginQuery) return;
    pluginActivity = { error };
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
    pluginActionError = error;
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
      const path = await open({ directory: true, title: t("ui.plugin_choose") });
      if (path === null) return;
      const added = await invoke("register_plugin", { path });
      pluginNotice = added ? "ui.plugin_added" : "ui.plugin_known";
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
    bindMessage(element("plugin-remove-title"), "ui.plugin_remove_question", { name });
    element("plugin-remove-path").textContent = entry.root;
    confirmation.returnValue = "cancel";
    const closed = new Promise((resolve) => {
      confirmation.addEventListener("close", resolve, { once: true });
    });
    confirmation.showModal();
    await closed;
    if (confirmation.returnValue !== "remove") return;
    await invoke("unregister_plugin", { selected: entry });
    pluginNotice = "ui.plugin_removed";
    await refreshPluginActivity();
  }, () => [...element("plugins-list").querySelectorAll("button[data-remove-plugin]")]
    .find((button) => button.dataset.removePlugin === id) ?? element("plugins-register"));
}

function createWorkspace(folder) {
  const name = folder.path.split("/").at(-1) || "/";
  const item = document.createElement("li");
  const button = document.createElement("button");
  button.className = "workspace";
  button.innerHTML = '<span></span><span class="folder-path"></span><span class="external-count"></span><span class="waiting" hidden></span>';
  const [title, sidebarPath, externalBadge, badge] = button.children;
  title.textContent = name;
  badge.id = "waiting-" + folder.id;
  externalBadge.id = "external-" + folder.id;
  button.title = folder.path;
  button.setAttribute("aria-label", folder.path);
  button.setAttribute("aria-describedby", badge.id + " " + externalBadge.id);
  const menu = createActionMenu("", { icon: "more", name: () => t("ui.project_menu", {path: folder.path}) });
  const terminal = document.createElement("button");
  bindMessage(terminal, "ui.new_terminal");
  const close = document.createElement("button");
  bindMessage(close, "ui.close_workspace");
  close.className = "menu-danger";
  const skills = document.createElement("button");
  bindMessage(skills, "ui.project_skills");
  addActionGroup(menu.popover, name, terminal, skills, close);
  item.append(button, menu.container);
  list.append(item);

  const panel = document.createElement("section");
  panel.className = "session";
  panels.append(panel);
  const tree = document.createElement("div");
  const agents = document.createElement("section");
  agents.className = "agent-group";
  element("trees").append(tree);
  element("agent-lists").append(agents);
  const workspace = {
    ...folder, name, menu, button, sidebarPath, badge, panel, tree, agents,
    items: [], sequence: 0, opening: new Set(), lastOpen: 0,
  };
  workspace.explorer = createExplorer(tree, folder.id, path => openFile(workspace, path));
  setupAgents(workspace, externalBadge);
  terminal.onclick = () => {
    if (!canOpenFolder() || workspaces.get(workspace.id) !== workspace) return;
    select(workspace);
    void newTerminal(workspace);
  };
  skills.onclick = () => invoke("open_project_skills", { id: folder.id }).catch(report);
  close.onclick = () => closeWorkspace(false, workspace);
  item.oncontextmenu = (event) => {
    event.preventDefault();
    if (!menu.popover.matches(":popover-open")) menu.trigger.click();
  };
  button.onclick = () => select(workspace);
  workspace.dispose = () => {
    for (const entry of workspace.items) {
      entry.dispose?.();
      entry.row.remove();
    }
    item.remove();
    tree.remove();
    agents.remove();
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
    renderAgents();
    updateTabLabels();
    select(workspace);
    await newTerminal(workspace);
    void refreshExternalActivity();
  }
  if (folder.history_error) {
    report({ key: "ui.recent_save_failed", args: { detail: folder.history_error } });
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
  focusTerminal(selected);
}

async function openFolder() {
  if (!canOpenFolder()) return;
  choosing = true;
  report();
  try {
    const path = await open({ directory: true, title: t("ui.open_workspace_dialog") });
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

listen("skills-context-changed", () => {
  pluginActionError = undefined;
  void refreshPluginActivity();
  void recentFolders.refresh();
  void refreshSkillsContext();
}).catch(report);

async function refreshSkillsContext() {
  if (!globalSkillsView.hidden) await globalSkills.refresh();
}

async function switchSkillsProfile(profile) {
  if (choosing || closing) throw new Error("Wait for the current action, then try again.");
  choosing = true;
  recentFolders.clear();
  try {
    await invoke("skills_switch_profile", { profile });
  } finally {
    choosing = false;
    void recentFolders.refresh();
  }
}

async function chooseSkillsRepository(revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await open({ directory: true, title: t("ui.repository_choose") });
    if (path === null) return;
    await invoke("skills_choose_repository", { path, revision });
  } finally {
    choosing = false;
  }
}

async function importLocalSkill(repository, revision) {
  if (!canOpenFolder()) return;
  choosing = true;
  try {
    const path = await open({ directory: true, title: t("ui.skill_folder_choose") });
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
      title: t("ui.skill_archive_export"),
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
    const path = await open({ title: t("ui.skill_archive_choose") });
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

function confirmClose(quit, workspaces, single = false) {
  bindMessage(element("confirm-title"), single ? "ui.end_item" : quit ? "ui.quit_question" : "ui.close_question");
  element("confirm-paths").textContent = workspaces.map(({ path }) => path).join("\n");
  bindMessage(element("confirm-action"), single ? "ui.end" : quit ? "app.quit" : "ui.close_workspace");
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "confirm"), { once: true });
  });
}

async function closeItem(workspace, item) {
  if (!canOpenFolder() || item.busy?.()) return;
  closing = true;
  try {
    if (item.running?.()) {
      if (!await confirmClose(false, [{path: workspace.path + " · " + item.name()}], true)) return;
    }
    if (item.dirty?.()) {
      const decision = await confirmDocument(item.fullPath());
      if (decision === "cancel" || (decision === "save" && !await item.save())) {
        activate(workspace, item);
        return;
      }
    }
    await item.close?.();
    const i = workspace.items.indexOf(item);
    workspace.items.splice(i, 1);
    item.dispose?.();
    item.row.remove();
    item.panel.remove();
    for (const entry of workspace.items) updateTab(entry);
    if (item === workspace.active) activate(workspace, workspace.items[i] ?? workspace.items[i - 1]);
    renderAgents();
  } catch (error) {
    report(error);
  } finally {
    closing = false;
    focusTerminal(selected);
  }
}

async function closeWorkspace(quit = false, workspace = selected) {
  const sourceEditor = globalSkills.sourceViewer;
  if (closing || choosing || (!quit && !workspace) || document.querySelector("dialog[open]") ||
      (quit && sourceEditor.busy())) return;
  const candidates = quit ? Array.from(workspaces.values()) : [workspace];
  if (candidates.some(w => w.opening.size || w.items.some(item => item.busy?.()))) return;
  closing = true;
  closeActionMenu();
  report();
  try {
    const active = await Promise.all(candidates.map(({ id }) => invoke("terminal_running", { id })));
    const sessions = candidates.flatMap((w, i) => {
      if (!active[i]) return [];
      const names = w.items.filter(item => item.running?.()).map(item => item.name());
      return [{path: [w.path, ...names].join(" · ")}];
    });
    if (sessions.length && !await confirmClose(quit, sessions)) return;
    const saves = [];
    let saveSource = false;
    if (quit && sourceEditor.dirty()) {
      const decision = await confirmDocument(sourceEditor.fullPath());
      if (decision === "cancel") return;
      saveSource = decision === "save";
    }
    for (const candidate of candidates) {
      for (const file of candidate.items.filter(item => item.dirty?.())) {
        const decision = await confirmDocument(file.fullPath());
        if (decision === "cancel") {
          candidate.active = file;
          select(candidate);
          return;
        }
        if (decision === "save") saves.push({ candidate, file });
      }
    }
    if (saveSource && !await sourceEditor.save()) return;
    for (const {candidate, file} of saves) {
      if (!await file.save()) {
        candidate.active = file;
        select(candidate);
        return;
      }
    }
    if (quit) await invoke("quit");
    else {
      await invoke("close_workspace", { id: workspace.id });
      workspaces.delete(workspace.id);
      workspace.dispose();
      updateTabLabels();
      if (workspace === selected) select(workspaces.values().next().value);
      renderAgents();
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
    pluginActionError = error;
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
for (const id of ["new-terminal", "first-terminal"]) {
  element(id).onclick = () => newTerminal(selected);
}
// Shrinking the tab strip can clip the active tab without changing selection.
new ResizeObserver(() => {
  selected?.active?.row.scrollIntoView({ block: "nearest", inline: "nearest" });
}).observe(tabs);
tabs.addEventListener("keydown", (event) => {
  const ordered = selected.items.map(item => item.tab);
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
  activate(selected, selected.items[next], false);
  ordered[next].focus();
});
listen("quit-requested", () => closeWorkspace(true)).catch(report);
listen("external-activity-changed", refreshExternalActivity).then(refreshExternalActivity).catch(report);
listen("plugin-activity-changed", refreshPluginActivity).then(refreshPluginActivity).catch(report);
window.addEventListener("keydown", (event) => {
  if (event.metaKey && !event.isComposing && event.key === "s" && selected?.active?.save &&
      globalSkillsView.hidden && canInput()) {
    event.preventDefault();
    void selected.active.save();
  }
  if (event.metaKey && !event.isComposing && !event.repeat && event.key === "o") {
    event.preventDefault();
    event.stopPropagation();
    openFolder();
  }
}, true);
