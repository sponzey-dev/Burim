import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Terminal } from "@xterm/xterm";
import { advanceAgentState, nextWaitingAgent, terminalState } from "./agent-state.js";
import { createAgentNotifications } from "./agent-notifications.js";
import { createTerminal } from "./terminal.js";
import { createUpdateMonitor, createUpdatePanel } from "./update.js";
import "@xterm/xterm/css/xterm.css";
import { createEditor } from "./editor.js";
import { confirmDocument } from "./file-dialogs.js";
import { renderExternalActivity } from "./external.js";
import { createRecentFolders } from "./recent.js";
import { findGithubSkill } from "./github-skill.js";
import { createSkillDiagnostics } from "./skill-diagnostics.js";
import { createSkillsPanel } from "./skills.js";
import { createExplorer } from "./explorer.js";
import { setupSidebarLayout, setupSidebarWidth } from "./sidebar-layout.js";
import { bindNewTerminalGesture } from "./tab-strip.js";
import { captureWorkspaces, restoreWorkspaces } from "./workspace-session.js";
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
  ["refresh-workspace-files", "refresh", "editor.files_refresh"],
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
const updateButton = decorateButton(element("update-available"), "update", t("update.title"));
const updateMonitor = createUpdateMonitor(() => invoke("update_check"), release => {
  updateButton.hidden = !release;
  if (release) describeButton(updateButton, () => t("update.open_available", { version: release.version }));
});
installIconHints();
for (const header of document.querySelectorAll(".side-section button[aria-controls][aria-expanded]")) {
  const content = element(header.getAttribute("aria-controls"));
  header.onclick = () => {
    content.hidden = !content.hidden;
    header.setAttribute("aria-expanded", String(!content.hidden));
  };
}
element("refresh-workspace-files").onclick = () => {
  if (!canOpenFolder() || !selected) return;
  const workspace = selected;
  void workspace.explorer.refresh().then(ok => {
    if (ok && selected === workspace && !fileWatchReady) updateFileWatch(true);
  });
};
setupSidebarLayout(document.querySelector(".sidebar-panes"));
setupSidebarWidth(document.body, element("sidebar-resizer"));
const list = element("workspaces");
const tabs = element("work-tabs");
const panels = element("panels");
const dialog = element("confirm");
const recentConversationDialog = element("recent-conversations");
let recentConversationRequest;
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
const agentNotifications = createAgentNotifications(invoke, element, report);
document.addEventListener("burim-language-changed", () => {
  updateTerminalStrings();
  for (const workspace of workspaces.values()) {
    renderExternalActivity(workspace.external, workspace.external.scan, workspace.external.folder);
  }
  renderAgents();
  for (const workspace of workspaces.values()) workspace.items.forEach(updateTab);
  if (updateItem) updateTab(updateItem);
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
let updateItem;
let choosing = false;
let closing = false;
let removingRecentFolder = false;
let refreshingExternal = false;
let externalRefreshPending = false;
let notificationTarget;
let processingNotificationClicks = Promise.resolve();
let composing = false;
let restoring = false;
let restoreReadFailed = false;
const restorationFailures = [];
let recoveredDrafts = [];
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
          if (status === "unavailable" && !agent && isCurrentAgent(item)) {
            item.agentObserved = false;
            updateAgentState(workspace, item);
            continue;
          }
          if (item.agent?.terminalId !== terminalId || item.agent?.pid !== agent?.pid ||
              item.agent?.started !== agent?.started || item.agent?.name !== agent?.name) {
            if (item.agent?.name === "Codex" && agent?.name !== "Codex") item.codexStatus.reset();
            item.agentStatus = undefined;
            item.agent = agent && { ...agent, terminalId };
          }
          item.agentObserved = Boolean(agent);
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
  return !closing && !choosing && !restoring && !document.querySelector("dialog[open], :popover-open");
}

function focusTerminal(workspace) {
  if (!updateTabActive() && workspace && workspace === selected && workspace.active?.kind === "terminal") {
    workspace.active.focus();
  }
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
  for (const id of ["explorer", "agents", "new-terminal"]) element(id).hidden = !workspace;
  element("work-tab-gap").hidden = !workspace;
  element("tab-bar").hidden = !workspace && !updateItem;
  element("empty").hidden = Boolean(workspace);
  if (workspace) {
    workspace.button.scrollIntoView({ block: "nearest" });
    activate(workspace, target);
  } else {
    if (updateItem) setTabSelected(updateItem, false);
    element("no-tabs").hidden = panels.hidden = true;
    element("open-empty").focus();
  }
  updateFileWatch();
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

function setTabSelected(item, active) {
  item.panel.hidden = !active;
  item.tab.setAttribute("aria-selected", String(active));
  item.tab.tabIndex = active ? 0 : -1;
}

function updateTabActive() {
  return Boolean(updateItem && !updateItem.panel.hidden && globalSkillsView.hidden);
}

function activateUpdateTab(focus = true) {
  if (!globalSkillsView.hidden) select(selected);
  if (selected) {
    selected.lastOpen++;
    if (selected.active) setTabSelected(selected.active, false);
  }
  setTabSelected(updateItem, true);
  element("tab-bar").hidden = panels.hidden = false;
  element("new-terminal").hidden = !selected;
  element("empty").hidden = element("no-tabs").hidden = true;
  updateItem.row.scrollIntoView({ block: "nearest", inline: "nearest" });
  if (focus) updateItem.tab.focus();
}

function closeUpdateTab() {
  const active = updateTabActive();
  updateItem.dispose();
  updateItem.row.remove();
  updateItem.panel.remove();
  updateItem = undefined;
  if (active || (!selected && globalSkillsView.hidden)) select(selected);
}

function openUpdateTab(release) {
  if (updateItem) {
    activateUpdateTab();
    if (release) updateItem.showResult(release);
    return;
  }
  updateItem = createUpdatePanel(element("update-tab-content"), invoke, updateMonitor.check);
  mountTab(updateItem, activateUpdateTab, closeUpdateTab);
  tabs.append(updateItem.row);
  panels.append(updateItem.panel);
  activateUpdateTab();
  updateItem.start(release);
}

function activate(workspace, item, focus = true) {
  workspace.lastOpen++;
  workspace.active = item;
  for (const entry of workspace.items) setTabSelected(entry, entry === item);
  if (workspace !== selected || !globalSkillsView.hidden) return;
  if (updateItem) setTabSelected(updateItem, false);
  panels.hidden = !item;
  element("no-tabs").hidden = Boolean(item);
  if (!item) {
    if (focus) element("first-terminal").focus();
    return;
  }
  item.row.scrollIntoView({ block: "nearest", inline: "nearest" });
  workspace.explorer?.mark(item.path);
  item.resize?.();
  if (isCurrentAgent(item) && updateAgentState(workspace, item, true)) renderAgents();
  if (!focus) return;
  requestAnimationFrame(() => {
    if (workspace === selected && workspace.active === item && !updateTabActive() && canInput() && globalSkillsView.hidden) {
      item.focus?.();
    }
  });
}

let nextTab = 0;
function mountTab(item, onSelect, onClose) {
  const row = document.createElement("div");
  row.className = "task-tab";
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
  tab.onclick = () => onSelect();
  remove.onclick = () => onClose();
  row.append(tab, remove);
  updateTab(item);
}

function addItem(workspace, item, show = true) {
  mountTab(item, () => activate(workspace, item), () => closeItem(workspace, item));
  item.row.hidden = workspace !== selected;
  workspace.items.push(item);
  tabs.insertBefore(item.row, updateItem?.row ?? null);
  workspace.panel.append(item.panel);
  for (const entry of workspace.items) updateTab(entry);
  if (show || !workspace.active) activate(workspace, item);
  else setTabSelected(item, false);
  return item;
}

function newTerminal(workspace, savedNumber, codex, projectAgent) {
  if (!workspace || closing) return;
  const number = savedNumber ?? workspace.sequence + 1;
  workspace.sequence = Math.max(workspace.sequence, number);
  const item = createTerminal(workspace, number, canInput, report, renderAgents, () => {
    if (workspaces.get(workspace.id) !== workspace) return;
    const focused = item.panel.contains(document.activeElement) || item.row.contains(document.activeElement);
    if (removeItem(workspace, item, focused)) {
      void item.close()?.catch(report);
    }
  });
  item.terminal.onWriteParsed(() => {
    if (isCurrentAgent(item) && updateAgentState(workspace, item)) renderAgents();
  });
  addItem(workspace, item, savedNumber == null);
  return item.mount(codex, () => isCurrentAgent(item) && item.agentObserved &&
    item.agent.name === "Codex" && !item.agentStatus?.blocked, projectAgent).then(started => {
    if (started === false) removeItem(workspace, item, true);
    return workspace.items.includes(item) ? item : undefined;
  });
}

async function openProjectAgent(workspace, kind, resume, recent) {
  closeActionMenu();
  if (!(recent ? recent.active() : canOpenFolder()) || workspace.startingAgents.has(kind)) return;
  workspace.startingAgents.add(kind);
  report();
  try {
    const conversation = resume ? await invoke("project_conversation", {
      id: workspace.id, agent: kind, conversationId: recent?.id ?? null,
    }) : null;
    if (!(recent ? recent.active() : canOpenFolder()) || workspaces.get(workspace.id) !== workspace) return;
    if (conversation?.terminal != null) {
      const item = workspace.items.find(item => item.terminalId?.() === conversation.terminal);
      if (!item) throw { key: "agent_menu.conversation_changed" };
      if (recent) recentConversationDialog.close();
      select(workspace, item);
    } else {
      if (recent) recentConversationDialog.close();
      select(workspace);
      await newTerminal(workspace, null, null, {
        kind, resume: conversation?.id ?? null, fromRecent: Boolean(recent),
      });
    }
  } catch (error) {
    if (!recent) report(error);
    else if (recent.active()) recent.showError(error);
  } finally {
    workspace.startingAgents.delete(kind);
  }
}

async function openRecentConversations(workspace) {
  closeActionMenu();
  if (!canOpenFolder() || workspaces.get(workspace.id) !== workspace) return;
  const dialog = recentConversationDialog;
  const path = element("recent-conversations-project");
  const status = element("recent-conversations-status");
  const error = element("recent-conversations-error");
  const list = element("recent-conversations-list");
  const request = recentConversationRequest = {};
  const active = () => dialog.open && recentConversationRequest === request;
  const showError = detail => {
    error.hidden = !detail;
    bindText(error, detail ? () => renderMessage(detail) : "");
  };
  path.textContent = workspace.path;
  list.replaceChildren();
  showError();
  status.hidden = false;
  bindMessage(status, "agent_menu.history_loading");
  dialog.showModal();
  let selecting = false;
  try {
    const entries = await invoke("recent_project_conversations", { id: workspace.id });
    if (!active()) return;
    status.hidden = entries.length > 0;
    bindMessage(status, "agent_menu.history_empty");
    for (const entry of entries) {
      const row = document.createElement("li");
      const description = () => {
        const agent = entry.agent === "codex" ? "Codex" : "Claude Code";
        const when = entry.confirmedAt == null ? t("agent_menu.history_legacy")
          : new Date(entry.confirmedAt).toLocaleString(document.documentElement.lang);
        const label = `${agent} · ${when} · ${entry.id.slice(-8)}`;
        return entry.open ? `${label} · ${t("agent_menu.history_open")}` : label;
      };
      const button = document.createElement("button");
      button.type = "button";
      const title = () => entry.name ? `${entry.name} · ${description()}` : description();
      button.onclick = async () => {
        if (selecting || !active()) return;
        selecting = true;
        showError();
        try {
          await openProjectAgent(workspace, entry.agent, true, { id: entry.id, active, showError });
        } finally {
          selecting = false;
        }
      };
      const edit = document.createElement("button");
      edit.type = "button";
      bindMessage(edit, "agent_menu.history_edit_name");
      const refreshName = () => {
        bindText(button, title);
        bindText(edit, () => t("agent_menu.history_edit_name_for", { conversation: title() }), "aria-label");
      };
      refreshName();
      edit.onclick = () => {
        if (selecting || !active()) return;
        showError();
        edit.focus();
        openRecentConversationName(workspace, entry, description, refreshName);
      };
      row.append(button, edit);
      list.append(row);
    }
  } catch (detail) {
    if (!active()) return;
    status.hidden = true;
    showError(detail);
  }
}

function openRecentConversationName(workspace, entry, description, refresh) {
  const dialog = element("recent-conversation-name");
  const form = dialog.querySelector("form");
  const fields = form.querySelector("fieldset");
  const input = element("recent-conversation-name-input");
  const error = element("recent-conversation-name-error");
  const remove = element("recent-conversation-name-remove");
  const cancel = element("recent-conversation-name-cancel");
  const showError = detail => {
    error.hidden = !detail;
    bindText(error, detail ? () => renderMessage(detail) : "");
  };
  const saveName = async name => {
    if (fields.disabled) return;
    fields.disabled = true;
    showError();
    try {
      entry.name = await invoke("set_recent_conversation_name", {
        id: workspace.id, agent: entry.agent, conversationId: entry.id, name,
      });
      refresh();
      dialog.close();
    } catch (detail) {
      showError(detail);
      fields.disabled = false;
      (name === null ? remove : input).focus();
    }
  };
  form.onsubmit = event => {
    event.preventDefault();
    void saveName(input.value);
  };
  input.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      form.requestSubmit();
    }
  };
  remove.onclick = () => void saveName(null);
  cancel.onclick = () => dialog.close();
  dialog.oncancel = event => {
    if (fields.disabled) event.preventDefault();
  };
  bindText(element("recent-conversation-name-target"), description);
  input.value = entry.name ?? "";
  remove.hidden = !entry.name;
  fields.disabled = false;
  showError();
  dialog.showModal();
  input.select();
}

async function openFile(workspace, path, savedTab) {
  if (closing || workspace.opening.has(path)) return;
  const previous = workspace.items.find(item => item.path === path);
  if (previous) {
    if (!savedTab) activate(workspace, previous);
    return previous;
  }
  workspace.opening.add(path);
  const request = ++workspace.lastOpen;
  try {
    const savedDraft = savedTab?.draft;
    const draftBase = savedDraft ? { target: savedDraft.target, base: savedDraft.base } : null;
    const doc = await invoke("editor_open", { id: workspace.id, path, draftBase });
    if (!workspaces.has(workspace.id)) return;
    const item = createEditor(workspace, doc, report, () => updateTab(item), savedDraft,
      target => openFile(workspace, target));
    return addItem(workspace, item, !savedTab && workspace === selected && request === workspace.lastOpen && globalSkillsView.hidden);
  } catch (detail) {
    if (savedTab) throw detail;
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
        label ||= `#${workspace.id}`;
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

function updateAgentState(workspace, item, acknowledge = false) {
  const previous = item.agentStatus;
  const seen = (!previous?.unread || acknowledge) && selected === workspace && workspace.active === item &&
    globalSkillsView.hidden && !item.panel.hidden && document.hasFocus() && canInput();
  const observed = item.agentObserved ? terminalState(item) : { state: "unknown" };
  item.agentStatus = advanceAgentState(previous, observed, seen);
  return previous?.state !== item.agentStatus.state || previous?.unread !== item.agentStatus.unread ||
    previous?.blocked !== item.agentStatus.blocked;
}

function acknowledgeVisibleAgent() {
  const item = selected?.active;
  if (isCurrentAgent(item) && item.agentStatus?.unread && updateAgentState(selected, item, true)) {
    renderAgents();
  }
}

window.addEventListener("pointerdown", acknowledgeVisibleAgent);
window.addEventListener("focus", () => {
  void updateMonitor.checkWhenDue();
  agentNotifications.focus();
  renderAgents(true);
  if (notificationTarget && notificationTarget === selected?.active) {
    notificationTarget = undefined;
    acknowledgeVisibleAgent();
    focusTerminal(selected);
  }
});

function renderAgents(refreshBadge = false) {
  let hasAgents = false;
  let emptyMessage = "ui.no_agents";
  const agents = [];
  let waiting = 0;
  for (const w of workspaces.values()) {
    const previous = new Map(Array.from(w.agentRows.children, row => [row.dataset.key, row]));
    let count = 0;
    for (const item of w.items) {
      if (!isCurrentAgent(item)) continue;
      agents.push({ workspace: w, item });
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
    waiting += count;
    w.agents.hidden = !w.agentRows.childElementCount && !w.external.folder?.rows?.length;
    hasAgents ||= !w.agents.hidden;
    if (w.external.scan === "unavailable") emptyMessage = "external.unavailable";
    else if (w.external.scan === "checking" && emptyMessage === "ui.no_agents") emptyMessage = "external.checking";
  }
  const status = element("agent-list-status");
  status.hidden = hasAgents || !workspaces.size;
  const text = status.hidden ? "" : t(emptyMessage);
  if (status.textContent !== text) status.textContent = text;
  agentNotifications.sync(agents, waiting, refreshBadge === true);
}

function liveAgent(workspace, item) {
  return workspaces.get(workspace.id) === workspace &&
    workspace.items.includes(item) && isCurrentAgent(item) && item.agentObserved;
}

async function openNotificationTarget(id) {
  notificationTarget = undefined;
  const target = agentNotifications.get(id);
  if (!target) {
    report({ key: "notifications.expired" });
    await invoke("restore_notification_window");
    return;
  }
  const { workspace, item, agent, kind } = target;
  const { terminals } = await invoke("external_activity");
  const current = terminals[agent.terminalId];
  if (agentNotifications.get(id) !== target || !liveAgent(workspace, item) ||
      current?.pid !== agent.pid || current?.started !== agent.started || current?.name !== agent.name ||
      item.agentStatus?.state !== kind) {
    report({ key: "notifications.expired" });
  } else if (!canOpenFolder()) {
    report({ key: "notifications.busy" });
  } else {
    report();
    notificationTarget = item;
    select(workspace, item);
  }
  await invoke("restore_notification_window");
}

function handleNotificationClicks() {
  processingNotificationClicks = processingNotificationClicks.then(async () => {
    for (const id of await invoke("notification_clicks")) await openNotificationTarget(id);
  }).catch(report);
}

function nextWaitingTerminal() {
  const owned = new Map();
  for (const workspace of workspaces.values()) {
    for (const item of workspace.items) if (liveAgent(workspace, item)) owned.set(item, workspace);
  }
  const current = globalSkillsView.hidden ? selected?.active : undefined;
  const next = nextWaitingAgent(Array.from(owned.keys()), current);
  if (next && next !== current) select(owned.get(next), next);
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
  const menu = createActionMenu("", {
    icon: "more",
    name: () => t("ui.project_menu", { path: folder.path }),
    dismissOnOutsidePointerDown: true,
  });
  const terminal = document.createElement("button");
  bindMessage(terminal, "ui.new_terminal");
  const close = document.createElement("button");
  bindMessage(close, "ui.close_workspace");
  close.className = "menu-danger";
  const skills = document.createElement("button");
  bindMessage(skills, "ui.project_skills");
  const recentConversations = document.createElement("button");
  bindMessage(recentConversations, "agent_menu.history");
  recentConversations.onclick = () => void openRecentConversations(workspace);
  addActionGroup(menu.popover, name, terminal, recentConversations, skills, close);
  for (const [kind, label] of [["codex", "Codex"], ["claude", "Claude Code"]]) {
    const resume = document.createElement("button");
    const fresh = document.createElement("button");
    bindMessage(resume, "agent_menu.resume", { agent: label });
    bindMessage(fresh, "agent_menu.new", { agent: label });
    resume.onclick = () => void openProjectAgent(workspace, kind, true);
    fresh.onclick = () => void openProjectAgent(workspace, kind, false);
    addActionGroup(menu.popover, "", resume, fresh);
  }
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
    items: [], sequence: 0, opening: new Set(), lastOpen: 0, startingAgents: new Set(),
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
    menu.open();
  };
  button.onclick = () => select(workspace);
  workspace.dispose = () => {
    workspace.explorer.dispose();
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
  return !choosing && !closing && !restoring && !removingRecentFolder && !document.querySelector("dialog[open]");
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

function renderWorkspaceRecovery() {
  const view = element("workspace-recovery");
  const items = element("workspace-recovery-items");
  view.hidden = !restorationFailures.length && !recoveredDrafts.length;
  items.replaceChildren(...restorationFailures.map(({ path, error }) => {
    const line = document.createElement("p");
    bindText(line, () => path ? `${path} — ${renderMessage(error)}` : renderMessage(error));
    return line;
  }));
  for (const entry of recoveredDrafts) {
    const section = document.createElement("details");
    const label = document.createElement("summary");
    bindMessage(label, "workspace_restore.recovered_draft", { path: entry.path });
    const text = document.createElement("textarea");
    text.value = entry.draft.text;
    text.readOnly = true;
    bindMessage(text, "ui.file_contents", undefined, "aria-label");
    const discard = document.createElement("button");
    discard.type = "button";
    bindMessage(discard, "ui.discard");
    discard.onclick = async () => {
      if (!canInput() || await confirmDocument(entry.path, { save: false }) !== "discard") return;
      recoveredDrafts = recoveredDrafts.filter(draft => draft !== entry);
      renderWorkspaceRecovery();
    };
    section.append(label, text, discard);
    items.append(section);
  }
}

async function restoreLastWorkspace() {
  restoring = true;
  const surfaces = [document.querySelector("aside"), document.querySelector("main")];
  for (const surface of surfaces) surface.inert = true;
  try {
    const session = await invoke("load_workspace_session");
    if (!session) return;
    recoveredDrafts = session.recovered;
    const workspace = await restoreWorkspaces(session, async path => {
      const folder = await invoke("restore_folder", { path });
      const workspace = createWorkspace(folder);
      workspace.panel.hidden = workspace.tree.hidden = true;
      workspaces.set(folder.id, workspace);
      return workspace;
    }, (workspace, tab) => tab.kind === "terminal"
      ? newTerminal(workspace, tab.number, tab.codex)
      : openFile(workspace, tab.path, tab),
    (workspace, item) => activate(workspace, workspace.items.includes(item) ? item : workspace.active),
    (path, error, drafts) => {
      restorationFailures.push({ path, error });
      recoveredDrafts.push(...drafts);
    });
    updateTabLabels();
    if (workspace) select(workspace);
    void refreshExternalActivity();
  } catch (error) {
    restoreReadFailed = true;
    restorationFailures.push({ error });
  } finally {
    renderWorkspaceRecovery();
    restoring = false;
    for (const surface of surfaces) surface.inert = false;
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

function removeItem(workspace, item, focus) {
  const index = workspace.items.indexOf(item);
  if (index === -1) return false;
  workspace.items.splice(index, 1);
  item.dispose?.();
  item.row.remove();
  item.panel.remove();
  for (const entry of workspace.items) updateTab(entry);
  if (item === workspace.active) {
    const next = workspace.items[index] ?? workspace.items[index - 1];
    if (workspace === selected && updateTabActive()) workspace.active = next;
    else activate(workspace, next, focus);
  }
  renderAgents();
  return true;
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
    if (!workspace.items.includes(item)) return;
    await item.close?.();
    removeItem(workspace, item, true);
  } catch (error) {
    report(error);
  } finally {
    closing = false;
    focusTerminal(selected);
  }
}

async function closeWorkspace(quit = false, workspace = selected) {
  const sourceEditor = globalSkills.sourceViewer;
  if (closing || choosing || restoring || (!quit && !workspace) || document.querySelector("dialog[open]") ||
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
    const kept = new Set();
    let saveSource = false;
    if (quit && sourceEditor.dirty()) {
      const decision = await confirmDocument(sourceEditor.fullPath());
      if (decision === "cancel") return;
      saveSource = decision === "save";
    }
    for (const candidate of candidates) {
      for (const file of candidate.items.filter(item => item.dirty?.())) {
        const decision = await confirmDocument(file.fullPath(), { keep: quit });
        if (decision === "cancel") {
          candidate.active = file;
          select(candidate);
          return;
        }
        if (decision === "save") saves.push({ candidate, file });
        if (decision === "keep") kept.add(file);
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
    if (quit) {
      await Promise.all(candidates.flatMap(({ items }) => items.map(item => item.flushResumeReports?.())));
      const session = restoreReadFailed && !workspaces.size ? null
        : captureWorkspaces(workspaces.values(), selected, kept, recoveredDrafts);
      await invoke("quit", { session });
    }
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
bindNewTerminalGesture(element("tab-bar"), tabs, element("work-tab-gap"),
  () => canInput() && globalSkillsView.hidden ? selected : undefined, newTerminal);
// Shrinking the tab strip can clip the active tab without changing selection.
new ResizeObserver(() => {
  const active = updateTabActive() ? updateItem : selected?.active;
  active?.row.scrollIntoView({ block: "nearest", inline: "nearest" });
}).observe(tabs);
tabs.addEventListener("keydown", (event) => {
  const ordered = [...(selected?.items ?? [])];
  if (updateItem) ordered.push(updateItem);
  const current = ordered.findIndex(item => item.tab === event.target);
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
  const item = ordered[next];
  if (item === updateItem) activateUpdateTab(false);
  else activate(selected, item, false);
  item.tab.focus();
});
listen("quit-requested", () => closeWorkspace(true)).catch(report);
listen("external-activity-changed", refreshExternalActivity).then(refreshExternalActivity).catch(report);
listen("plugin-activity-changed", refreshPluginActivity).then(refreshPluginActivity).catch(report);
listen("agent-notification-clicked", handleNotificationClicks)
  .then(handleNotificationClicks).catch(report);
listen("agent-notification-permission", ({ payload }) => agentNotifications.permission(payload)).catch(report);
listen("open-agent-notification-settings", () => {
  if (canOpenFolder()) agentNotifications.settings();
}).catch(report);
listen("open-update-check", () => {
  if (canOpenFolder()) openUpdateTab();
}).catch(report);
updateButton.addEventListener("click", () => {
  if (canOpenFolder() && updateMonitor.available) openUpdateTab(updateMonitor.available);
});
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) void updateMonitor.checkWhenDue();
});
void updateMonitor.checkWhenDue();
let fileWatchWorkspace;
let fileWatchRevision = 0;
let fileWatchReady = false;
function updateFileWatch(retry = false) {
  const workspace = !document.hidden && element("trees").getClientRects().length ? selected : undefined;
  if (workspace === fileWatchWorkspace && !retry) return;
  fileWatchWorkspace = workspace;
  fileWatchReady = false;
  const revision = ++fileWatchRevision;
  void invoke("watch_workspace_files", { id: workspace?.id ?? null, revision }).then(started => {
    if (revision !== fileWatchRevision || !started) return;
    fileWatchReady = true;
    return workspace.explorer.changed([], true);
  }).catch(() => {});
}
await listen("workspace-files-changed", ({ payload }) => {
  const workspace = fileWatchWorkspace;
  if (!workspace || payload.id !== workspace.id || payload.revision !== fileWatchRevision) return;
  void workspace.explorer.changed(payload.folders, payload.rescan);
  if (payload.reset) updateFileWatch(true);
}).catch(report);
new ResizeObserver(() => updateFileWatch()).observe(element("trees"));
document.addEventListener("visibilitychange", () => updateFileWatch());
void restoreLastWorkspace();
window.addEventListener("compositionstart", () => { composing = true; }, true);
window.addEventListener("compositionend", () => { composing = false; }, true);
window.addEventListener("blur", () => { composing = false; });
window.addEventListener("keydown", (event) => {
  if (event.metaKey && event.shiftKey && !event.ctrlKey && !event.altKey &&
      event.code === "KeyJ" && !composing && !event.isComposing && event.keyCode !== 229 && canInput()) {
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) nextWaitingTerminal();
    return;
  }
  if (!event.isComposing && !event.target.closest?.(".sidebar-divider, .sidebar-resizer")) acknowledgeVisibleAgent();
  if (event.metaKey && !event.isComposing && event.key === "s" && selected?.active?.save &&
      globalSkillsView.hidden && !updateTabActive() && canInput()) {
    event.preventDefault();
    void selected.active.save();
  }
  if (event.metaKey && !event.isComposing && !event.repeat && event.key === "o") {
    event.preventDefault();
    event.stopPropagation();
    openFolder();
  }
}, true);
