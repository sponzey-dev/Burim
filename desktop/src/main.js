import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Terminal } from "@xterm/xterm";
import { createAgentPicker, createAgentSummary } from "./agent-summary.js";
import {
  advanceAgentState, agentBuckets, agentGroupView, agentInteraction, isCurrentAgent, nextWaitingAgent, terminalState,
} from "./agent-state.js";
import { changedCodexChat, checkingLink, draftAction, mergeSave, recoverCodex, recheckLink, restoreNameDraft, saveView, risks, needsConfirmation } from "./conversation-save.js";
import { createAgentNotifications } from "./agent-notifications.js";
import { createTerminal } from "./terminal.js";
import { createUpdateMonitor, createUpdatePanel } from "./update.js";
import "@xterm/xterm/css/xterm.css";
import { setupGitReview } from "./git-review.js";
import { createViewer } from "./viewer.js";
import { fileView } from "./document-preview.js";
import { affectsDocument } from "./editor-refresh.js";
import { createEditor } from "./editor.js";
import { offset as languageOffset } from "./language-server.js";
import { createEditorFontSettings } from "./editor-font.js";
import { confirmAgentInstall, confirmDocument, confirmTrash } from "./file-dialogs.js";
import { renderExternalActivity } from "./external.js";
import { createRecentFolders } from "./recent.js";
import { findGithubSkill } from "./github-skill.js";
import { createSkillDiagnostics } from "./skill-diagnostics.js";
import { createSkillsPanel } from "./skills.js";
import { openPresets } from "./preset-dialog.js";
import { createExplorer } from "./explorer.js";
import { RecentFiles, routeFileEvent } from "./recent-files.js";
import { editState } from "./workspace-replace.js";
import { createWorkspaceSearch } from "./workspace-search.js";
import { openSelectedFile } from "./workspace-file.js";
import { createQuickOpen } from "./quick-open.js";
import { createConversationQuickOpen } from "./conversation-quick-open.js";
import { rememberWorkspacePosition, revealWorkspaceTarget, setupSidebar, updateWorkspaceCount } from "./sidebar-layout.js";
import { agentLabels, sidebarLabels } from "./sidebar-labels.js";
import { workspacePanes, surface, directionButtons, fits, revealPane, adjacentPane, bindWorkspaceDrag } from "./split-view.js";
import { bindMiddleClickClose, closeSavedFiles, otherSavedFiles } from "./tab-strip.js";
import { createWorkReview, completedReview, renderReviewButton } from "./work-review.js";
import { ClosedFiles, Locations } from "./navigation.js";
import { tabSwitch, bindSwitchKeys, renderSwitch } from "./tab-switch.js";
import { layout, move, put, remove, owner, togglePin, leaves, show, dismiss, displayRoot, equalize, toggleZoom } from "./split-layout.js";
import { captureWorkspaces, reloadSession, restoreWorkspaces } from "./workspace-session.js";
import { bindWorkspaceSwitch } from "./workspace-switch.js";
import { discover, additions, uniqueCandidate, visibleForAssignment } from "./conversation-discovery.js";
import { destination as recoveryDestination } from "./recovery.js";
import { bindMessage, bindText, renderMessage, setLocale, t, translateTree } from "./i18n.js";
import {
  activateOnEnter, addActionGroup, closeActionMenu, createActionMenu, decorateButton, describeButton, fileTool, fitFileTools, installIconHints,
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
const updateButton = decorateButton(element("update-available"), "update", t("update.title"));
const updateMonitor = createUpdateMonitor(() => invoke("update_check"), release => {
  updateButton.hidden = !release;
  if (release) describeButton(updateButton, () => t("update.open_available", { version: release.version }));
});
const hints = installIconHints();
const workspaceSearch = createWorkspaceSearch(element("file-search"), invoke, openSearchResult,
  (origin, path) => closing || workspaces.get(origin.id) !== origin
    ? { reason: "busy" }
    : editState(origin, path, workspaces.values(), [...recoveredDrafts, ...recoveryCopies]));
const quickOpen = createQuickOpen(element("quick-open"), invoke, openQuickOpenPath);
const workspaceFilesToggle = document.querySelector('[aria-controls="trees"]');
const workspaceSearchToggle = element("search-workspace-files");
const gitToggle = element("git-toggle");
for (const [id, icon, key] of [
  ["new-file", "file", "tree.file"],
  ["new-folder", "folder", "tree.folder"],
  ["refresh-workspace-files", "refresh", "editor.files_refresh"],
  ["collapse-files", "collapse", "nav.collapse"],
  ["search-workspace-files", "search", "file_search.open"],
  ["git-toggle", "branch", "git.open"],
]) fileTool(element(id), icon, () => t(key));
fitFileTools(workspaceFilesToggle, element("review-tools"), element("file-tools"), () => t("editor.more_files"));
const gitReview = setupGitReview({
  toggle: gitToggle, list: element("git-changes"), tree: element("trees"), invoke,
  current: () => selected, openLine: openGitLine,
  showTab(workspace, tab) {
    if (!workspace.items.includes(tab)) addItem(workspace, tab);
    else {
      updateTab(tab);
      activate(workspace, tab);
    }
  },
});
gitToggle.onclick = () => {
  if (!canOpenFolder() || !selected) return;
  if (element("git-changes").hidden) {
    workspaceFilesToggle.setAttribute("aria-expanded", "true");
    closeWorkspaceSearch();
    gitReview.open();
  } else gitReview.close();
  updateFileWatch();
};
function closeWorkspaceSearch() {
  workspaceSearch.close();
  workspaceSearchToggle.setAttribute("aria-pressed", "false");
  const trees = element("trees");
  const wasHidden = trees.hidden;
  trees.hidden = workspaceFilesToggle.getAttribute("aria-expanded") === "false";
  if (wasHidden && !trees.hidden) gitReview.changed();
}
for (const header of document.querySelectorAll(".side-section button[aria-controls][aria-expanded]")) {
  const content = element(header.getAttribute("aria-controls"));
  header.onclick = () => {
    const expanded = header.getAttribute("aria-expanded") === "true";
    header.setAttribute("aria-expanded", String(!expanded));
    if (header === workspaceFilesToggle) {
      gitReview.close();
      closeWorkspaceSearch();
    }
    else content.hidden = expanded;
  };
}
workspaceSearchToggle.onclick = () => {
  if (!canOpenFolder() || !selected) return;
  if (!element("file-search").hidden) {
    closeWorkspaceSearch();
    return;
  }
  workspaceFilesToggle.setAttribute("aria-expanded", "true");
  gitReview.close();
  workspaceSearchToggle.setAttribute("aria-pressed", "true");
  element("trees").hidden = true;
  workspaceSearch.show(selected);
};
element("collapse-files").onclick = () => selected?.explorer.collapse();
element("refresh-workspace-files").onclick = () => {
  if (!canOpenFolder() || !selected) return;
  const workspace = selected;
  refreshOpenDocuments(workspace);
  gitReview.refresh();
  void workspace.explorer.refresh().then(ok => {
    if (ok && selected === workspace && watched.size < fileWatchTargets.length) updateFileWatch(true);
  });
};
function showFileTree() {
  workspaceFilesToggle.setAttribute("aria-expanded", "true");
  gitReview.close();
  closeWorkspaceSearch();
}
for (const id of ["new-file", "new-folder"]) {
  element(id).onclick = () => {
    if (!selected || composing || !canOpenFolder()) return;
    showFileTree();
    selected.explorer.create(id === "new-folder");
  };
}
function workspaceRootMenu(event) {
  if (event.type === "keydown" && event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
  if (!selected || event.isComposing || !canOpenFolder()) return;
  showFileTree();
  selected.explorer.rootMenu(event);
}
workspaceFilesToggle.addEventListener("contextmenu", workspaceRootMenu);
workspaceFilesToggle.addEventListener("keydown", workspaceRootMenu);
setupSidebar(document.querySelector(".sidebar-panes"), document.body, element("sidebar-resizer"));
const list = element("workspaces");
const tabs = element("work-tabs");
const panels = element("panels");
const board = document.createElement("div");
board.id = "workspace-board";
panels.append(board);
const slots = { root: null, focus: null };
const frameSize = [300, 205];
const outer = surface(board, slots, ...frameSize, "split.resize_workspace");
const editorFont = createEditorFontSettings(element("editor-settings"), invoke, panels.style, report);
await editorFont.load();
const dialog = element("confirm");
const terminalNameDialog = element("terminal-tab-name");
let terminalNameTarget;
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
const workspaceHeading = document.querySelector(".sidebar-heading h1");
updateWorkspaceCount(workspaceHeading, workspaces);
const labels = sidebarLabels();
let visitSequence = 0;
const workspaceSwitcher = bindWorkspaceSwitch(element("search-workspaces"), element("workspace-search"), orderedWorkspaces,
  () => canOpenFolder() && !composing, jumpToWorkspace);
const scanCodex = workspace => discover(workspaces, workspace, () =>
  invoke("find_missing_conversations", { id: workspace.id, codexOnly: true }));
function prepareConversations(workspace) {
  const scope = [...workspaces.keys()].join(",");
  const promise = scanCodex(workspace).catch(() => null);
  workspace.prefetch = { scope, promise };
}
const openConversationPicker = createConversationQuickOpen(element("conversation-quick-open"), {
  scanLocal: scanCodex,
  listConversations: workspace => invoke("recent_project_conversations", { id: workspace.id }),
  isOpen: workspace => workspaces.get(workspace.id) === workspace,
  openConversation: openProjectAgent,
});
const agentNotifications = createAgentNotifications(invoke, element, report);
document.addEventListener("burim-language-changed", () => {
  updateTerminalStrings();
  for (const workspace of workspaces.values()) {
    renderExternalActivity(workspace.external, workspace.external.scan, workspace.external.folder);
    workspace.review.translate();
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
let refreshingExternal;
let rescan = false;
let externalRefreshPending = false;
let notificationTarget;
let processingNotificationClicks = Promise.resolve();
let composing = false;
let restoring = false;
let restoreReadFailed = false;
const restorationFailures = [];
let recoveredDrafts = [];
let recoveryCopies = [];
const switchPanel = element("tab-switch");
const recentTabs = tabSwitch(() => orderedWorkspaces().flatMap(workspace =>
  leaves(workspace.layout.root).flatMap(pane => pane.items.map(item => ({workspace, item})))));
const cancelSwitch = bindSwitchKeys(window,
  () => selected && globalSkillsView.hidden && !updateTabActive() && !composing &&
    !removingRecentFolder && canInput(),
  direction => {
    recentTabs.step(selected.active, direction);
    renderSwitch(switchPanel, recentTabs, t);
  },
  () => {
    const target = recentTabs.finish(selected.active);
    renderSwitch(switchPanel, recentTabs, t);
    if (target) jumpToWorkspace(target.workspace, target.item);
  },
  () => {
    recentTabs.cancel();
    renderSwitch(switchPanel, recentTabs, t);
  });

function forgetTab(item) {
  recentTabs.forget(item);
  if (recentTabs.candidate) renderSwitch(switchPanel, recentTabs, t);
  else cancelSwitch();
}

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

function probeCodex(workspace, item, retry = false) {
  const agent = item.agent;
  return recoverCodex(agent, async params => {
    const linked = await invoke("recover_codex", { id: workspace.id, ...params });
    if (linked && item.agent === agent) await refreshExternalActivity(true);
    return linked;
  }, retry);
}

async function probeAfterResume(workspace, item) {
  const agent = item.agent;
  const revision = agent.save.revision;
  // The first Enter may only have opened the CLI's conversation picker.
  for (const delay of [0, 2500, 10000, 20000]) {
    if (delay) await new Promise(resolve => setTimeout(resolve, delay));
    if (item.agent !== agent || !liveAgent(workspace, item) ||
        agent.save.revision !== revision || !agent.save.canAssign) return;
    if (await probeCodex(workspace, item, delay > 0)) return;
  }
}

function observedChat(agent) {
  return { pid: agent.pid, started: agent.started, id: agent.save.id };
}

function recheckReported(workspace, item, retry = false) {
  const agent = item.agent;
  return recheckLink(agent, async save => {
    const args = { id: workspace.id, terminal: agent.terminalId, observer: observedChat(agent) };
    const linked = agent.name === "Codex"
      ? await invoke("recheck_codex", { ...args, revision: save.revision, selection: null })
          .then(tab => tab === agent.terminalId)
      : await invoke("recheck_claude", args);
    if (item.agent !== agent || agent.save.id !== save.id || agent.save.revision !== save.revision) return false;
    if (linked) await refreshExternalActivity(true);
    return linked;
  }, retry);
}

async function waitForRecord(workspace, item) {
  const agent = item.agent;
  const { id, revision } = agent.save;
  // A transcript may appear after SessionStart. Bound the retries, including
  // the case where the history was removed after a successful link.
  for (const delay of [0, 2500, 10000, 20000]) {
    if (delay) await new Promise(resolve => setTimeout(resolve, delay));
    if (item.agent !== agent || !liveAgent(workspace, item) ||
        agent.save.state !== "unknown" || agent.save.awaitingRecord || agent.save.id !== id || agent.save.revision !== revision) return;
    try {
      if (await recheckReported(workspace, item, delay > 0)) return;
    } catch (error) {
      if (error?.key !== "agent_menu.conversation_missing") return;
    }
  }
}

function refreshExternalActivity(force = false) {
  externalRefreshPending = true;
  rescan ||= force === true;
  if (!workspaces.size) return Promise.resolve();
  return refreshingExternal ??= readActivity();
}

async function readActivity() {
  let restorePosition;
  try {
    while (externalRefreshPending && workspaces.size) {
      externalRefreshPending = false;
      const refresh = rescan;
      rescan = false;
      const { status, folders, terminals } = await invoke("external_activity", { refresh })
        .catch(() => ({ status: "unavailable", folders: {}, terminals: {} }));
      // A newer scan or a change to the open folders supersedes this response.
      if (externalRefreshPending) continue;
      restorePosition = rememberWorkspacePosition(list);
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
          const previousName = item.name();
          if (item.agent?.terminalId !== terminalId || item.agent?.pid !== agent?.pid ||
              item.agent?.started !== agent?.started || item.agent?.name !== agent?.name) {
            if (item.agent?.failedName) item.launchError.hidden = true;
            if (item.agent?.name === "Codex") item.codexStatus.reset();
            item.agentStatus = undefined;
            item.agent = agent && { ...agent, terminalId };
            if (item.agent) restoreNameDraft(item, item.agent);
          } else if (agent) {
            // A single Codex process can switch conversations. Discard
            // the old request without removing a newly arrived one.
            if (changedCodexChat(item.agent, agent)) {
              workspace.review.invalidate(item);
              if (item.agentStatus?.blocked && item.agentStatus.request === item.codexStatus.current()?.request) {
                item.codexStatus.reset();
              }
              item.agentStatus = undefined;
            }
            const hadFailedName = item.agent.failedName;
            mergeSave(item.agent, agent);
            if (hadFailedName && !item.agent.failedName) item.launchError.hidden = true;
          }
          item.agentObserved = Boolean(agent);
          if (agent?.save?.id && agent.save.state === "unknown" && !agent.save.awaitingRecord && !item.agent.linkProbe) {
            void waitForRecord(workspace, item);
          }
          if (agent?.save?.canAssign && !agent.save.manualOnly && item.agent.probe?.revision !== agent.save.revision) {
            void probeAfterResume(workspace, item).catch(() => {});
          }
          if (item.recovery && (item.agent?.conversation?.id === item.recovery ||
              (item.agent?.save?.state === "failed" && item.agent.save.id === item.recovery))) {
            delete item.recovery;
            item.launchError.hidden = true;
          }
          if (item.agent?.conversation) {
            item.agent.identified = true;
            if (item.agent.save?.state === "saved" && item.agent.pendingName && !item.agent.savingName) {
              item.agent.nameRequest = applyPendingName(workspace, item);
            }
          }
          if (previousName !== item.name()) updateTab(item);
          if (item.agent) updateAgentState(workspace, item);
        }
      }
    }
  } finally {
    refreshingExternal = undefined;
    renderAgents(false, restorePosition);
    recentConversationRequest?.refreshTarget?.();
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

function paintBoard() {
  const visible = new Set(leaves(displayRoot(slots)).map(slot => slot.workspace));
  // The split renderer changes frame.hidden itself. Capture transitions first.
  const revealed = [...visible].filter(item => item.frame.hidden);
  outer.render(slot => slot.workspace.frame);
  for (const item of workspaces.values()) {
    item.cancelDrag();
    const current = item === selected;
    item.tree.hidden = !current;
    if (item.button.getAttribute("aria-current") !== String(current)) {
      item.button.setAttribute("aria-current", String(current));
      labels.refresh(item.button.firstChild);
    }
    item.button.toggleAttribute("data-visible", visible.has(item));
    item.frame.hidden = !visible.has(item);
    item.frame.toggleAttribute("data-current", current);
    item.frame.firstChild.hidden = !slots.root?.axis;
    item.balance.disabled = Boolean(slots.zoomed);
    item.zoom.hidden = Boolean(slots.zoomed);
    item.restore.hidden = !slots.zoomed;
    if (!item.frame.hidden && !current) item.panes.render();
  }
  for (const item of revealed) refreshOpenDocuments(item);
}

function select(workspace, target = workspace?.active, focus = true) {
  cancelSwitch();
  closeActionMenu();
  if (workspace !== selected) selected?.explorer.interrupt();
  if (workspace !== selected) selected?.explorer.cancelEdit();
  if (workspace !== selected) quickOpen.close();
  if (workspace !== selected && !element("file-search").hidden) closeWorkspaceSearch();
  if (!globalSkillsView.hidden) {
    globalSkills.leave();
    globalSkillsView.hidden = true;
    globalSkillsButton.setAttribute("aria-pressed", "false");
  }
  const switched = selected !== workspace;
  selected = workspace;
  if (switched && workspace && !restoring) workspace.lastVisit = ++visitSequence;
  if (switched) {
    const tools = element("review-tools");
    tools.replaceChildren(...(workspace?.review.controls ?? []));
    translateTree(tools);
    gitReview.refresh();
    workspace?.explorer.renderRecent();
    if (workspace && fileWatchTargets.includes(workspace)) void workspace.explorer.changed([], true);
  }
  if (workspace) show(slots, workspace);
  paintBoard();
  for (const id of ["explorer", "search-workspaces", "agent-input-filter", "agent-done-filter", "new-terminal"]) element(id).hidden = !workspace;
  element("work-tab-gap").hidden = !workspace;
  element("tab-bar").hidden = !updateItem;
  element("empty").hidden = Boolean(workspace);
  if (workspace) {
    activate(workspace, target, focus);
  } else {
    if (updateItem) setTabSelected(updateItem, false);
    element("no-tabs").hidden = panels.hidden = true;
    markActiveAgent();
    element("open-empty").focus();
  }
  updateFileWatch();
}

// Search, notifications and keyboard jumps may target an off-screen row.
// Ordinary selection and split-pane focus never move the workspace list.
function jumpToWorkspace(workspace, item) {
  select(workspace, item);
  const agent = item && workspace.agentRows.querySelector('.agent-row > button[aria-current="true"]');
  revealWorkspaceTarget(list, workspace.button, agent);
}

function toggleGlobalSkills() {
  closeActionMenu();
  quickOpen.close();
  closePlugins();
  recentFolders.close();
  if (!globalSkillsView.hidden) return select(selected);
  if (!element("file-search").hidden) closeWorkspaceSearch();
  selected?.button.setAttribute("aria-current", "false");
  for (const id of ["explorer", "tab-bar", "empty", "no-tabs", "panels"]) element(id).hidden = true;
  globalSkillsView.hidden = false;
  globalSkillsButton.setAttribute("aria-pressed", "true");
  markActiveAgent();
  void globalSkills.refresh();
}

function updateTab(item) {
  const name = item.name();
  item.label.textContent = name;
  const title = [item.path || name, item.pinned && t("tabs.pinned")].filter(Boolean).join(" · ");
  item.tab.title = title;
  item.row.classList.toggle("pinned", !!item.pinned);
  item.row.classList.toggle("dirty", Boolean(item.dirty?.()));
  item.tab.setAttribute("aria-label", title + (item.dirty?.() ? " · " + t("editor.modified") : ""));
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
    board.hidden = true;
  }
  setTabSelected(updateItem, true);
  markActiveAgent();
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
  element("tab-bar").hidden = true;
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
  if (item) put(workspace.layout, item);
  workspace.panes.render();
  if (workspace !== selected || !globalSkillsView.hidden) return;
  cancelSwitch();
  if (item && !restoring) recentTabs.visit(item);
  if (updateItem) setTabSelected(updateItem, false);
  markActiveAgent();
  board.hidden = panels.hidden = false;
  element("no-tabs").hidden = true;
  if (!item) {
    if (focus) {
      const pane = workspace.panes.element(workspace.layout.focus);
      pane?.querySelector(".pane-empty button").focus();
      revealPane(pane);
      revealPane(workspace.frame);
    }
    return;
  }
  if (focus) item.row.scrollIntoView({ block: "nearest", inline: "nearest" });
  workspace.explorer?.reveal(item.path);
  if (item.offset) workspace.locations.visit(item.path, item.offset(), "open");
  item.resize?.();
  if (!watched.has(workspace.id)) item.refreshDisk?.();
  if (isCurrentAgent(item) && updateAgentState(workspace, item, true)) renderAgents();
  if (!focus) return;
  // Route the next keystroke immediately. A later frame may reveal the pane
  // but must not take focus back from a search box, menu or another input.
  const ready = canInput() && (!item.terminal || item.terminal.textarea);
  if (ready) item.focus?.();
  requestAnimationFrame(() => {
    if (workspace === selected && workspace.active === item && !updateTabActive() && canInput() && globalSkillsView.hidden) {
      // Closing the old tab temporarily disables input. Only fill an empty focus.
      if (!ready && document.activeElement === document.body) item.focus?.();
      revealPane(workspace.panes.element(workspace.layout.focus));
      revealPane(workspace.frame);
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
  bindMiddleClickClose(row, onClose);
  row.append(tab, remove);
  updateTab(item);
}

function terminalTabName(value) {
  return typeof value === "string" ? value.replace(/[\r\n]+/g, " ").trim() || undefined : undefined;
}

function closeTerminalName() {
  terminalNameTarget = undefined;
  terminalNameDialog.close();
}

function openNameEditor(item, { title, value, previousName, hint, placeholder, apply }) {
  closeActionMenu();
  terminalNameTarget = item;
  const input = element("terminal-tab-name-input");
  const saveButton = element("terminal-tab-name-save");
  const closeButton = element("terminal-tab-name-close");
  const error = element("terminal-tab-name-error");
  const previous = element("terminal-tab-name-previous");
  const active = () => terminalNameTarget === item && terminalNameDialog.open;
  let composingName = false;
  const setSaving = saving => {
    input.readOnly = saving;
    saveButton.disabled = closeButton.disabled = saving;
  };
  const save = async () => {
    if (!active() || saveButton.disabled) return;
    error.hidden = true;
    setSaving(true);
    try {
      const afterClose = await apply(input.value);
      if (active()) {
        closeTerminalName();
        afterClose?.();
      }
    } catch (detail) {
      if (active()) {
        bindText(error, () => renderMessage(detail));
        error.hidden = false;
      }
    } finally {
      if (active()) setSaving(false);
    }
  };
  bindMessage(element("terminal-tab-name-title"), title);
  input.value = value ?? "";
  bindText(input, placeholder, "placeholder");
  previous.hidden = !previousName && !hint;
  bindMessage(previous, previousName ? "agent_menu.previous_burim_name" : hint ?? null, { name: previousName });
  error.hidden = true;
  setSaving(false);
  input.oncompositionstart = () => { composingName = true; };
  input.oncompositionend = () => { composingName = false; };
  input.onkeydown = event => {
    if (event.key === "Enter" && !composingName && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      void save();
    }
  };
  saveButton.onclick = save;
  closeButton.onclick = closeTerminalName;
  terminalNameDialog.oncancel = event => {
    event.preventDefault();
    if (!saveButton.disabled && !composingName) closeTerminalName();
  };
  terminalNameDialog.showModal();
  input.select();
}

function editTerminalName(workspace, item) {
  if (!canOpenFolder() || workspace !== selected || !workspace.items.includes(item)) return;
  if (item.agentObserved && isCurrentAgent(item)) {
    return editAgentConversationName(workspace, item);
  }
  openNameEditor(item, {
    title: "terminal.tab_name", value: item.customName, placeholder: item.defaultName,
    apply(value) {
      if (workspaces.get(workspace.id) !== workspace || !workspace.items.includes(item)) return;
      item.customName = terminalTabName(value);
      updateTab(item);
      renderAgents();
    },
  });
}

function saveConversationName(workspace, conversation, name, agent = null, deferred = false, revision = null, expectedName = null) {
  return invoke("set_recent_conversation_name", {
    id: workspace.id, agent: conversation.agent, conversationId: conversation.id, name, deferred, revision, expectedName,
    terminal: agent?.terminalId ?? null, observer: agent && observedChat(agent), cwd: conversation.cwd ?? null,
  });
}

// A pending title belongs to this observed process, not to the reusable
// terminal. A new PID, start time or terminal replaces the agent object.
async function applyPendingName(workspace, item, approval = null) {
  const agent = item.agent;
  const { conversation, save } = agent;
  const value = approval?.value ?? agent.pendingName;
  const current = () => item.agent === agent && agent.conversation?.id === conversation.id &&
    agent.save?.revision === save.revision;
  const action = approval ? "apply" : draftAction(agent);
  const draft = { id: conversation.id, previous: conversation.name ?? "", value };
  delete agent.confirmName;
  agent.savingName = true;
  agent.writingName = { id: conversation.id, value };
  try {
    if (action === "unchanged") return;
    if (action === "confirm") {
      agent.confirmName = draft;
      return;
    }
    const name = await saveConversationName(workspace, conversation, value, agent,
      action === "check-age", save.revision, approval?.previous ?? null);
    if (current()) {
      agent.conversation.name = name;
      void refreshExternalActivity();
    }
  } catch (detail) {
    if (current()) {
      if (action === "check-age" && detail?.key === "agent_menu.name_confirm") {
        agent.confirmName = draft;
      } else {
        agent.failedName = { id: conversation.id, value };
        bindText(item.launchError, () => renderMessage(detail));
        item.launchError.hidden = false;
      }
    }
  } finally {
    if (current()) {
      delete agent.pendingName;
      delete agent.pendingTarget;
      delete agent.pendingBlank;
      delete agent.restoredName;
    }
    delete agent.writingName;
    agent.savingName = false;
    if (item.agent === agent) {
      updateTab(item);
      renderAgents();
    }
  }
}

function confirmDraft(workspace, item, apply) {
  const agent = item.agent;
  const draft = agent?.confirmName;
  if (!draft || !liveAgent(workspace, item) || agent.savingName || agent.conversation?.id !== draft.id) return;
  if (apply) agent.nameRequest = applyPendingName(workspace, item, draft);
  else {
    agent.pausedName = draft;
    delete agent.confirmName;
  }
  renderAgents();
}

function editAgentConversationName(workspace, item) {
  if (!canOpenFolder() || !liveAgent(workspace, item)) return;
  const agent = item.agent;
  const conversation = agent.save?.state === "saved" ? agent.conversation : null;
  if (checkingLink(agent) || agent.savingName || (!agent.conversation && agent.identified)) return;
  const terminal = item.terminalId();
  const { revision, id: target } = agent.save;
  const failed = conversation && agent.failedName?.id === conversation.id ? agent.failedName.value : null;
  openNameEditor(item, {
    title: "agent_menu.history_name_label",
    value: failed ?? agent.confirmName?.value ?? agent.pausedName?.value ?? agent.pendingName ??
      conversation?.name ?? conversation?.legacyName,
    previousName: conversation?.legacyName,
    hint: conversation ? null : agent.save.canAssign ? "agent_menu.assign_hint"
      : target ? "agent_menu.name_after_link" : "agent_menu.name_first_message",
    placeholder: () => t("agent_menu.history_name_label"),
    async apply(value) {
      if (!liveAgent(workspace, item) || item.agent !== agent || item.terminalId() !== terminal ||
          agent.save?.revision !== revision || agent.save?.id !== target ||
          (agent.save?.state === "saved" ? agent.conversation?.id : undefined) !== conversation?.id) throw { key: "agent_menu.conversation_changed" };
      if (!conversation) {
        delete agent.restoredName;
        agent.pendingName = value.trim() || undefined;
        agent.pendingTarget = target;
        agent.pendingBlank = agent.save.empty ? revision : null;
        updateTab(item);
        renderAgents();
        if (agent.pendingName && agent.save.state === "unknown") {
          if (target) {
            await recheckReported(workspace, item, true);
          } else if (agent.save.canAssign) {
            if (await probeCodex(workspace, item, true)) return;
            if (item.agent !== agent || agent.save.revision !== revision) return;
            return () => void openRecentConversations(workspace, true, item);
          }
        }
        return;
      }
      const name = value.trim();
      agent.savingName = true;
      agent.writingName = { id: conversation.id, value: name };
      try {
        await saveConversationName(workspace, conversation, name || null, agent, false, revision, conversation.name ?? "");
        if (item.agent !== agent || agent.save?.revision !== revision || agent.save.id !== target) return;
        delete agent.confirmName;
        delete agent.pausedName;
        if (agent.failedName) {
          delete agent.failedName;
          item.launchError.hidden = true;
        }
        void refreshExternalActivity();
      } catch (error) {
        if (item.agent === agent && agent.save?.revision === revision && agent.save.id === target && name) {
          agent.failedName = agent.writingName;
        }
        throw error;
      } finally {
        delete agent.writingName;
        agent.savingName = false;
        if (item.agent === agent) renderAgents();
      }
    },
  });
}

function tabMenu(event, workspace, item) {
  if (event.type === "keydown" && event.key !== "ContextMenu" &&
      !(event.shiftKey && event.key === "F10")) return;
  event.preventDefault();
  event.stopPropagation();
  const pane = owner(workspace.layout, item);
  if (!pane || !canOpenFolder() || composing || event.isComposing) return;
  const menu = createActionMenu(() => item.name(), {contextTarget: item.tab});
  function action(key, run) {
    const button = document.createElement("button");
    bindMessage(button, key);
    button.onclick = () => {
      if (!canOpenFolder() || composing || workspaces.get(workspace.id) !== workspace ||
          owner(workspace.layout, item) !== pane) return;
      run();
    };
    return button;
  }
  const commands = [];
  if (["terminal", "editor", "viewer"].includes(item.kind)) {
    commands.push(action(item.pinned ? "tabs.unpin" : "tabs.pin", () => {
      if (!togglePin(workspace.layout, item)) return;
      updateTab(item);
      workspace.panes.render();
      item.tab.focus({ preventScroll: true });
      item.row.scrollIntoView({block:"nearest", inline:"nearest"});
    }));
  }
  if (item.kind === "terminal") {
    commands.push(action("tabs.rename", () => editTerminalName(workspace, item)));
  }
  addActionGroup(menu.popover, null, ...commands);
  const reopen = action("tabs.reopen", () => reopenFile(workspace, pane));
  reopen.disabled = !workspace.closedFiles.available;
  const targets = otherSavedFiles(pane, item);
  const others = action("tabs.close_others", () => closeOthers(workspace, pane, item, targets));
  others.disabled = !targets.length;
  addActionGroup(menu.popover, null, reopen, others);
  document.body.append(menu.container);
  menu.popover.addEventListener("toggle", e => {
    if (e.newState === "closed") menu.container.remove();
  });
  menu.open(event);
}

function addItem(workspace, item, show = true, destination = workspace.layout.focus) {
  mountTab(item, () => select(workspace, item), () => closeItem(workspace, item));
  workspace.panes.bindDrag(item);
  if (item.kind === "terminal") {
    const menu = decorateButton(document.createElement("button"), "more",
      () => t("terminal.tab_name_for", { tab: item.defaultName() }));
    menu.type = "button";
    menu.setAttribute("aria-haspopup", "dialog");
    menu.onclick = () => {
      if (workspace !== selected) select(workspace, item, false);
      editTerminalName(workspace, item);
    };
    item.row.insertBefore(menu, item.remove);
  }
  if (["terminal", "editor", "viewer"].includes(item.kind)) {
    item.tab.oncontextmenu = item.tab.onkeydown = event => tabMenu(event, workspace, item);
  }
  workspace.items.push(item);
  put(workspace.layout, item, destination, show);
  for (const entry of workspace.items) updateTab(entry);
  if (show) activate(workspace, item);
  else workspace.panes.render();
  return item;
}

function newTerminal(workspace, savedTab, projectAgent, location) {
  if (!workspace || closing) return;
  const { number: savedNumber, codex, name } = savedTab ?? {};
  const number = savedNumber ?? workspace.sequence + 1;
  workspace.sequence = Math.max(workspace.sequence, number);
  const receivesInput = () => workspace === selected && workspace.active === item &&
    globalSkillsView.hidden && !updateTabActive() && canInput();
  const item = createTerminal(workspace, number, receivesInput, () => {
    updateTab(item);
    renderAgents();
  }, () => {
    if (workspaces.get(workspace.id) !== workspace) return;
    const focused = item.panel.contains(document.activeElement) || item.row.contains(document.activeElement)
      || terminalNameTarget === item;
    if (removeItem(workspace, item, focused)) {
      void item.close()?.catch(report);
    }
  }, async ({ web, path, line, column, external }) => {
    if (external) return invoke("reveal_terminal_file", { id: workspace.id, path: external });
    if (web) return invoke("editor_preview_open_web", { url: web });
    const active = () => receivesInput() && workspaces.get(workspace.id) === workspace;
    if (!active() || await invoke("open_terminal_file", { id: workspace.id, path }) !== "editor") return;
    const file = await openFile(workspace, path, undefined, active, error => { throw error; });
    if (file && selected === workspace && workspace.active === file) {
      if (line) file.revealLocation?.(line, column);
    }
  });
  item.customName = terminalTabName(name);
  item.codexDraft = savedTab?.codexDraft;
  item.nameDraft = savedTab?.nameDraft;
  item.terminal.onWriteParsed(() => {
    if (isCurrentAgent(item) && updateAgentState(workspace, item)) renderAgents();
  });
  addItem(workspace, item, savedNumber == null && !projectAgent?.fromRecent);
  return item.mount(codex, () => isCurrentAgent(item) && item.agentObserved &&
    item.agent.name === "Codex" && !item.agentStatus?.blocked, projectAgent, location, savedTab?.terminal)
    .then(() => workspace.items.includes(item) ? item : undefined, error => {
      if (projectAgent || location || savedTab?.terminal != null) removeItem(workspace, item, true);
      throw error;
    });
}

async function openProjectAgent(workspace, kind, resume, recent) {
  closeActionMenu();
  if (!(recent ? recent.active() : canOpenFolder())) return;
  if (workspace.startingAgents.has(kind)) {
    recent?.showError({ key: "agent_menu.starting" });
    return;
  }
  const source = selected;
  const skillsHidden = globalSkillsView.hidden;
  const revision = source?.lastOpen;
  const destination = workspace.layout.focus;
  const origin = selected === workspace && !updateTabActive() && globalSkillsView.hidden
    && workspace.active?.kind === "terminal" ? workspace.active : undefined;
  let chooseLocal = false;
  workspace.startingAgents.add(kind);
  workspace.launchError.hidden = true;
  if (origin) origin.launchError.hidden = true;
  try {
    const conversation = resume ? await invoke("project_conversation", {
      id: workspace.id, agent: kind, conversationId: recent?.id ?? null, cwd: recent?.cwd ?? null, source: recent?.source ?? null,
      fileKey: recent?.fileKey ?? null, automatic: Boolean(recent?.automatic),
    }) : null;
    if (!(recent ? recent.active() : canOpenFolder())) return;
    if (workspaces.get(workspace.id) !== workspace) throw { key: "error.workspace_closed" };
    if (!recent && (source !== selected || source?.lastOpen !== revision ||
        workspace.layout.focus !== destination || globalSkillsView.hidden !== skillsHidden)) return;
    if (conversation?.terminal != null) {
      const item = workspace.items.find(item => item.terminalId?.() === conversation.terminal);
      if (!item) throw { key: "agent_menu.conversation_changed" };
      recent?.close();
      if (recent) jumpToWorkspace(workspace, item);
      else select(workspace, item);
    } else {
      const install = conversation?.confirm_install;
      if (install) {
        if (!await confirmAgentInstall(install.executable)) return;
        if (workspaces.get(workspace.id) !== workspace || (recent ? !recent.active() :
            !canOpenFolder() || source !== selected || source?.lastOpen !== revision ||
            workspace.layout.focus !== destination || globalSkillsView.hidden !== skillsHidden)) return;
      }
      if (!recent) select(workspace);
      const item = await newTerminal(workspace, undefined, {
        kind, resume: conversation?.id ?? null, fromRecent: Boolean(recent), confirmedInstall: install,
        cwd: conversation?.cwd ?? null, source: recent?.source ?? null,
        fileKey: recent?.fileKey ?? null, automatic: Boolean(recent?.automatic),
      });
      if (recent?.active()) {
        if (!item) throw { key: "agent_menu.conversation_changed" };
        recent.close();
        jumpToWorkspace(workspace, item);
      }
    }
  } catch (error) {
    if (!recent && resume && kind === "codex" && error?.key === "agent_menu.no_conversation" &&
        selected === source && source?.lastOpen === revision && workspace.layout.focus === destination &&
        globalSkillsView.hidden === skillsHidden) chooseLocal = true;
    else if (recent?.active()) recent.showError(error);
    else if (workspaces.get(workspace.id) === workspace) {
      const originVisible = origin && selected === workspace && workspace.active === origin &&
        globalSkillsView.hidden && !updateTabActive();
      const alert = originVisible ? origin.launchError : workspace.launchError;
      bindText(alert, () => renderMessage(error));
      alert.hidden = false;
    }
  } finally {
    workspace.startingAgents.delete(kind);
  }
  if (chooseLocal) await openRecentConversations(workspace, false, null, true);
}

async function openRecentConversations(workspace, findMissing = false, target = null, resumeLast = false) {
  closeActionMenu();
  if (!canOpenFolder() || workspaces.get(workspace.id) !== workspace) return;
  const origin = target?.agent;
  if (target) {
    await refreshExternalActivity(true);
    if (!canOpenFolder() || !liveAgent(workspace, target) || target.agent !== origin ||
        origin.save.state === "saved") return;
  }
  const revision = origin?.save?.revision;
  const draft = origin?.pendingName;
  const assign = Boolean(origin?.save?.canAssign);
  const dialog = recentConversationDialog;
  const form = dialog.querySelector("form");
  const fields = form.querySelector("fieldset");
  const save = element("recent-conversations-save");
  const find = element("recent-conversations-find");
  const close = element("recent-conversations-close");
  const path = element("recent-conversations-project");
  const search = element("recent-conversations-search");
  const status = element("recent-conversations-status");
  const error = element("recent-conversations-error");
  const list = element("recent-conversations-list");
  const request = recentConversationRequest = {};
  dialog.onclose = () => {
    if (!dialog.open && recentConversationRequest === request) recentConversationRequest = undefined;
  };
  const active = () => dialog.open && recentConversationRequest === request;
  const showError = detail => {
    error.hidden = !detail;
    bindText(error, detail ? () => renderMessage(detail) : "");
  };
  const rows = [];
  let saving = false;
  let selecting = false;
  const draftName = input => input.value.trim() || null;
  let searched = false;
  let partialRead = false;
  let loading = true;
  const hasChanged = ({ entry, input }) => input && draftName(input) !== (entry.name ?? null);
  const orderRows = () => {
    // Keep the original confirmation order within both groups, including after unpinning.
    const ordered = [...rows].sort((a, b) => Number(Boolean(a.entry.source)) - Number(Boolean(b.entry.source))
      || Number(b.entry.pinned) - Number(a.entry.pinned));
    ordered.forEach(({ row }, index) => {
      const current = list.children[index];
      if (row !== current) list.insertBefore(row, current ?? null);
    });
  };
  const updateSearch = () => {
    const query = search.value.trim().toLowerCase();
    for (const { entry, row, agent } of rows) {
      row.hidden = ![entry.name, agent, entry.cwd, entry.id, draft].some(value => value?.toLowerCase().includes(query));
    }
    const found = rows.some(({ entry }) => target || entry.source);
    status.hidden = !loading && (partialRead || rows.some(({ row }) => !row.hidden) && (!searched || found));
    const key = loading ? "agent_menu.history_loading" : searched && !found ? "agent_menu.history_none_found"
      : rows.length ? "agent_menu.history_no_matches" : "agent_menu.history_empty";
    bindMessage(status, key);
  };
  const updateControls = () => {
    fields.disabled = saving || selecting;
    search.disabled = fields.disabled;
    save.disabled = fields.disabled || !rows.some(hasChanged);
    find.disabled = loading || fields.disabled;
    close.disabled = fields.disabled;
  };
  form.onsubmit = async event => {
    event.preventDefault();
    if (save.disabled || !active()) return;
    saving = true;
    updateControls();
    showError();
    let savedName = false;
    try {
      for (const { entry, input } of rows.filter(hasChanged)) {
        entry.name = await saveConversationName(workspace, entry, draftName(input));
        savedName = true;
        if (!active()) return;
        input.value = entry.name ?? "";
      }
    } catch (detail) {
      if (active()) showError(detail);
    } finally {
      saving = false;
      if (savedName) void refreshExternalActivity();
      if (active()) {
        updateSearch();
        updateControls();
      }
    }
  };
  close.onclick = () => dialog.close();
  dialog.oncancel = event => {
    if (fields.disabled) event.preventDefault();
  };
  save.hidden = Boolean(target) || resumeLast;
  const blocked = target && !assign && !origin.save.id;
  bindText(path, target ? () => [workspace.path, t(blocked ? "agent_menu.link_unavailable" :
    assign ? "agent_menu.assign_hint" : "agent_menu.recheck_hint"),
    draft && t("agent_menu.recheck_draft", { name: draft })].filter(Boolean).join(" · ") : workspace.path);
  list.replaceChildren();
  search.value = "";
  search.hidden = true;
  search.oninput = event => { if (!event.isComposing) updateSearch(); };
  search.oncompositionend = updateSearch;
  updateControls();
  showError();
  status.hidden = false;
  bindMessage(status, "agent_menu.history_loading");
  dialog.showModal();
  const load = async missing => {
    loading = true;
    updateControls();
    showError();
    updateSearch();
    try {
      if (resumeLast) {
        const local = await scanCodex(workspace);
        if (!active()) return;
        if (!local) throw { key: "agent_menu.conversation_changed" };
        partialRead = local.partial;
        if (partialRead) showError({ key: "agent_menu.history_partial" });
        for (const { row } of rows.splice(0)) row.remove();
        append(local.entries);
        const candidate = !missing && uniqueCandidate(local);
        if (candidate) {
          selecting = true;
          updateControls();
          try {
            await openProjectAgent(workspace, "codex", true, {
              ...candidate, automatic: true, active, showError, close: () => dialog.close(),
            });
          } finally { selecting = false; }
        }
        return;
      }
      const { entries, partial } = missing
        ? await invoke("find_missing_conversations", { id: workspace.id, forAssignment: assign })
        : await invoke("recent_project_conversations", { id: workspace.id });
      if (!active() || workspaces.get(workspace.id) !== workspace) return;
      partialRead = partial;
      if (partialRead) showError({ key: "agent_menu.history_partial" });
      if (missing) {
        searched = true;
        for (let i = rows.length - 1; i >= 0; i--) {
          if (rows[i].entry.source) rows.splice(i, 1)[0].row.remove();
        }
      }
      append(additions(rows, entries));
      if (!missing && !findMissing) {
        const cached = workspace.prefetch;
        delete workspace.prefetch;
        const scope = [...workspaces.keys()].join(",");
        const joining = Boolean(workspace.scanning);
        const first = cached?.scope === scope ? await cached.promise : null;
        if (!active() || workspaces.get(workspace.id) !== workspace) return;
        if (first && scope === [...workspaces.keys()].join(",")) {
          append(additions(rows, first.entries));
          updateSearch();
          if (joining) {
            partialRead ||= first.partial;
            if (partialRead) showError({ key: "agent_menu.history_partial" });
            return;
          }
        }
        const local = await scanCodex(workspace);
        if (!active() || workspaces.get(workspace.id) !== workspace) return;
        partialRead ||= !local || local.partial;
        if (partialRead) showError({ key: "agent_menu.history_partial" });
        if (local && !selecting) {
          const focused = rows.find(r => r.entry.source && r.row.contains(document.activeElement))?.entry.id;
          for (let i = rows.length - 1; i >= 0; i--) {
            if (rows[i].entry.source) rows.splice(i, 1)[0].row.remove();
          }
          append(additions(rows, local.entries));
          if (focused) rows.find(r => r.entry.id === focused)?.row.querySelector("button")?.focus({ preventScroll: true });
        }
      }
      if (missing) {
        list.scrollTop = 0;
        search.focus();
      }
    } catch (detail) {
      partialRead = true;
      if (active()) showError(detail);
    } finally {
      loading = false;
      if (active()) {
        updateControls();
        updateSearch();
      }
    }
  };
  const append = entries => {
    for (const entry of entries) {
      if (target && (entry.agent !== "codex" || (assign && !visibleForAssignment(entry)))) continue;
      const row = document.createElement("li");
      const agent = entry.agent === "codex" ? "Codex" : "Claude Code";
      const description = () => {
        const date = entry.modifiedAt ?? entry.confirmedAt;
        const when = date == null ? t("agent_menu.history_legacy")
          : new Date(date).toLocaleString(document.documentElement.lang);
        const folder = entry.cwd !== workspace.path ? entry.cwd?.slice(workspace.path.length + 1) : null;
        const label = [entry.source && t(typeof entry.source === "object" ? "agent_menu.history_record_only" : "agent_menu.history_local"), (entry.source || target) && entry.name, agent,
          folder, when, entry.id.slice(-8)].filter(Boolean).join(" · ");
        if (target) return t(assign ? "agent_menu.assign" : "agent_menu.recheck", { conversation: label });
        return entry.open ? `${label} · ${t("agent_menu.history_open")}` : label;
      };
      const button = document.createElement("button");
      button.type = "button";
      bindText(button, description);
      if (blocked) button.disabled = true;
      if (!target) bindText(button, () => t("agent_menu.history_open_for", { conversation: description() }), "aria-label");
      button.onclick = async () => {
        if (fields.disabled || !active()) return;
        selecting = true;
        updateControls();
        showError();
        try {
          if (target) {
            if (!liveAgent(workspace, target) || target.agent !== origin || origin.save?.revision !== revision ||
                Boolean(origin.save?.canAssign) !== assign) {
              throw { key: "agent_menu.conversation_changed" };
            }
            const terminal = await invoke("recheck_codex", {
              id: workspace.id, terminal: origin.terminalId, revision, selection: {
                pid: origin.pid, started: origin.started, cwd: entry.cwd, assign,
                conversationId: entry.id, source: entry.source, fileKey: entry.fileKey,
              },
            });
            await refreshExternalActivity(true);
            if (!active()) return;
            const item = workspace.items.find(i => i.terminalId?.() === terminal);
            if (!item || item.agent?.save?.id !== entry.id) throw { key: "agent_menu.conversation_changed" };
            dialog.close();
            jumpToWorkspace(workspace, item);
            return;
          }
          await openProjectAgent(workspace, entry.agent, true, {
            id: entry.id, cwd: entry.cwd, source: entry.source, fileKey: entry.fileKey, active, showError, close: () => dialog.close(),
          });
        } catch (detail) {
          if (active()) showError(detail);
          if (target) void refreshExternalActivity(true);
        } finally {
          selecting = false;
          if (active()) updateControls();
        }
      };
      if (target || entry.source) {
        button.className = "missing-conversation";
        row.append(button);
        rows.push({ entry, row, agent });
        list.append(row);
        continue;
      }
      const input = document.createElement("input");
      input.type = "text";
      input.value = entry.name ?? "";
      bindText(input, () => entry.name || !entry.legacyName ? t("agent_menu.history_name_label")
        : t("agent_menu.previous_burim_name", { name: entry.legacyName }), "placeholder");
      bindText(input, () => t("agent_menu.history_name_for", { conversation: description() }), "aria-label");
      input.oninput = updateControls;
      input.onkeydown = event => {
        if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) {
          event.preventDefault();
          form.requestSubmit();
        }
      };
      const pin = document.createElement("button");
      pin.type = "button";
      pin.className = "recent-conversation-pin";
      const updatePin = () => {
        pin.setAttribute("aria-pressed", String(entry.pinned));
        bindMessage(pin, entry.pinned ? "agent_menu.history_unpin" : "agent_menu.history_pin");
        bindText(pin, () => t(entry.pinned ? "agent_menu.history_unpin_for" : "agent_menu.history_pin_for",
          { conversation: description() }), "aria-label");
      };
      updatePin();
      pin.onclick = async () => {
        if (fields.disabled || !active()) return;
        saving = true;
        updateControls();
        showError();
        try {
          const pinned = !entry.pinned;
          await invoke("set_recent_conversation_pinned", {
            id: workspace.id, agent: entry.agent, conversationId: entry.id, cwd: entry.cwd, pinned,
          });
          if (!active()) return;
          entry.pinned = pinned;
          updatePin();
          orderRows();
        } catch (detail) {
          if (active()) showError(detail);
        } finally {
          saving = false;
          if (active()) {
            updateControls();
            pin.focus();
          }
        }
      };
      rows.push({ entry, input, row, agent });
      row.append(input, button, pin);
      list.append(row);
    }
    orderRows();
    search.hidden = rows.length === 0;
  };
  find.onclick = () => { if (!find.disabled && active()) void load(true); };
  if (target) {
    // Discard the entire old picker, including its click handlers, on a new report.
    request.refreshTarget = () => {
      if (!active() || selecting) return;
      if (target.agent !== origin || !liveAgent(workspace, target) || origin.save.state === "saved") {
        dialog.close();
      } else if (revision !== origin.save.revision || assign !== Boolean(origin.save.canAssign)) {
        dialog.close();
        void openRecentConversations(workspace, true, target);
      }
    };
  }
  // Direct assignment needs a fresh file identity for saved rows too.
  await load(assign);
  if (!assign && findMissing && active()) await load(true);
}

async function openGitLine(workspace, line, current) {
  const active = () => current() && canOpenFolder() && !updateTabActive() && globalSkillsView.hidden;
  if (!active()) return false;
  const { path, base } = line;
  const valid = await invoke("editor_check_search_result", { id: workspace.id, path, base }).catch(() => false);
  if (!valid || !active()) return false;
  const item = await openFile(workspace, path, undefined, active);
  if (!item || workspace !== selected || workspace.active !== item) return false;
  if (!item.revealGitLine) return false;
  item.revealGitLine(line);
  return true;
}

async function openSearchResult(workspace, hit, query, current) {
  const active = () => current() && workspace === selected && canOpenFolder();
  if (!active()) return false;
  if (!await invoke("editor_check_search_result", { id: workspace.id, path: hit.path, base: hit.base })) return false;
  if (!active()) return false;
  const item = await openFile(workspace, hit.path, undefined, active);
  return active() && workspace.active === item && item?.revealSearchResult?.(hit, query);
}

function showQuickOpen() {
  if (!selected || !canOpenFolder() || !globalSkillsView.hidden || updateTabActive() || composing) return false;
  closeActionMenu();
  quickOpen.open(selected);
  return true;
}

function showConversationQuickOpen() {
  if (!workspaces.size || !canOpenFolder() || composing) return false;
  closeActionMenu();
  quickOpen.close();
  void openConversationPicker(Array.from(workspaces.values()));
  return true;
}

async function openQuickOpenPath(workspace, path, current) {
  const active = () => current() && workspace === selected && canOpenFolder() && !updateTabActive();
  return openSelectedFile(workspace, path, active, invoke, async () => {
    const item = await openFile(workspace, path, undefined, active, () => {});
    if (!item || !active() || workspace.active !== item) return false;
    // WebKit otherwise restores the previous pane's focus when the picker closes.
    item.tab.focus({ preventScroll: true });
    return true;
  });
}

async function changeTreePath(workspace, target, destination, name) {
  const files = workspace.items.filter(item => (item.kind === "editor" || item.kind === "viewer") &&
    (item.path === target.path || item.path.startsWith(target.path + "/")));
  if (workspace.mutating || workspace.opening.size || files.some(item => item.busy())) {
    throw { key: "tree.in_use" };
  }
  const locked = [];
  const trash = name === undefined;
  if (trash) {
    const dirty = files.find(item => item.dirty());
    if (dirty) throw { key: "tree.unsaved", args: { path: dirty.path } };
  }
  workspace.mutating = true;
  try {
    if (trash) {
      const title = t(target.directory ? "tree.trash_folder" : "tree.trash_file");
      if (!await confirmTrash(workspace.path + "/" + target.path, title)) return false;
      if (selected !== workspace || files.some(item => item.busy() || item.dirty())) {
        throw { key: "tree.in_use" };
      }
    }
    for (const item of files) {
      item.lockPath(true);
      locked.push(item);
    }
    await Promise.all(files.map(item => item.flushRecovery?.()));
    if (trash) {
      await invoke("tree_trash", { target });
      workspace.locations.relocate(target.path);
      workspace.closedFiles.relocate(target.path);
      for (const item of files) removeItem(workspace, item, false);
      return true;
    }
    const result = await invoke("tree_move", { target, destination, name });
    workspace.locations.relocate(target.path, result);
    workspace.closedFiles.relocate(target.path, result);
    for (const item of files) item.moved(result + item.path.slice(target.path.length));
    await Promise.all(files.map(item => item.flushRecovery?.()));
    for (const item of workspace.items) updateTab(item);
    return result;
  } finally {
    workspace.mutating = false;
    for (const item of locked) if (workspace.items.includes(item)) item.lockPath(false);
  }
}

function reopenFile(workspace, pane) {
  if (!workspace || selected !== workspace || pane !== workspace.layout.focus ||
      !canInput() || composing || !globalSkillsView.hidden || updateTabActive()) return;
  void workspace.closedFiles.reopen(async path => {
    const origin = workspace.active;
    let failed = false;
    let revision = workspace.lastOpen;
    const current = () => selected === workspace && workspace.layout.focus === pane &&
      workspace.active === origin && workspace.lastOpen === revision && canOpenFolder() &&
      globalSkillsView.hidden && !updateTabActive();
    const pending = openFile(workspace, path, undefined, current, error => {
      failed = true;
      report(error);
    });
    revision = workspace.lastOpen;
    return !!(await pending) || failed;
  }).catch(report);
}

async function openFile(workspace, path, savedTab, active, onError = report, { drop, mode, definition } = {}) {
  if (closing || workspace.mutating || workspace.opening.has(path) || active?.() === false) return;
  if (definition && fileView(path)) return;
  const previous = workspace.items.find(item => item.path === path);
  if (previous) {
    if (definition && !previous.canDefine?.(definition)) return;
    if (drop) move(workspace.layout, previous, drop.pane, drop.side, {fromTree:true});
    if (!savedTab) select(workspace, previous);
    if (mode === "source") previous.showSource?.();
    if (mode === "preview") previous.showPreview?.();
    return previous;
  }
  workspace.opening.set(path, false);
  const destination = drop?.pane ?? workspace.layout.focus;
  const request = ++workspace.lastOpen;
  try {
    const savedDraft = savedTab?.draft;
    const draftBase = savedDraft ? { target: savedDraft.target, base: savedDraft.base } : null;
    const viewer = !savedDraft && fileView(path) ? await createViewer(workspace, path) : null;
    const doc = viewer ? null : await invoke("editor_open", { id: workspace.id, path, draftBase });
    if (workspaces.get(workspace.id) !== workspace || active?.() === false || !leaves(workspace.layout.root).includes(destination) ||
        (definition && languageOffset(doc.text, definition) == null)) {
      if (viewer) viewer.dispose();
      else if (workspaces.get(workspace.id) === workspace) await invoke("editor_close", { id: workspace.id, documentId: doc.id });
      return;
    }
    const item = viewer ?? createEditor(workspace, doc, () => updateTab(item), savedDraft,
      (target, current, definition) => openFile(workspace, target, undefined, () =>
        workspace === selected && workspace.active === item && !updateTabActive() && globalSkillsView.hidden &&
        (!current || current()), definition ? () => {} : report, { definition }),
      () => !workspace.frame.hidden && !document.hidden, mode);
    if (drop) {
      addItem(workspace,item,false,destination);
      if (drop.side) move(workspace.layout, item, destination, drop.side, {fromTree:true});
      select(workspace,item);
    } else addItem(workspace, item, !savedTab && workspace === selected && request === workspace.lastOpen && globalSkillsView.hidden, destination);
    if (!workspace.frame.hidden) {
      if (workspace.opening.get(path) || (!viewer && watched.has(workspace.id))) item.refreshDisk();
      updateFileWatch();
    }
    return item;
  } catch (detail) {
    if (savedTab) throw detail;
    if (workspace === selected && active?.() !== false) onError({ key: "editor.open_failed", args: { path, detail } });
  } finally {
    workspace.opening.delete(path);
  }
}

function updateTabLabels() {
  labels.update(Array.from(workspaces.values(), w => ({span: w.button.firstChild, name: w.name})));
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
      workspace.sidebarPath.textContent = label;
      workspace.sidebarPath.hidden = !label;
    }
  }
}

function setupAgents(workspace, badge) {
  workspace.updateCounts = createAgentSummary(workspace, agentPicker, canOpenFolder);
  workspace.button.id = "workspace-" + workspace.id;
  workspace.agents.id = "agents-" + workspace.id;
  workspace.agents.setAttribute("aria-labelledby", workspace.button.id);
  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "agent-toggle";
  toggle.hidden = true;
  toggle.setAttribute("aria-controls", workspace.agents.id);
  fileTool(toggle, "down", t("ui.collapse_agents", {path: workspace.path}));
  toggle.onmousedown = event => event.preventDefault();
  toggle.onclick = () => {
    if (toggle.hidden) return;
    if (workspace.agents.contains(document.activeElement)) toggle.focus({preventScroll:true});
    workspace.agentsCollapsed = !workspace.agentsCollapsed;
    renderAgents();
  };
  workspace.agentToggle = toggle;
  workspace.button.before(toggle);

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
  workspace.agents.append(workspace.agentRows, details);
}

function updateAgentState(workspace, item, acknowledge = false) {
  const previous = item.agentStatus;
  const seen = (acknowledge || (!previous?.unread && item.panel.contains(document.activeElement))) &&
    selected === workspace && workspace.active === item &&
    globalSkillsView.hidden && !item.panel.hidden && document.hasFocus() && canInput();
  const observed = item.agentObserved ? terminalState(item) : { state: "unknown" };
  if (observed.state === "working" && item.agent?.name === "Codex" && !item.codexStatus.current()) {
    workspace.review.invalidate(item);
  }
  item.agentStatus = advanceAgentState(previous, observed, seen);
  return previous?.state !== item.agentStatus.state || previous?.unread !== item.agentStatus.unread ||
    previous?.blocked !== item.agentStatus.blocked || previous?.reason !== item.agentStatus.reason ||
    previous?.request !== item.agentStatus.request;
}

function acknowledgeVisibleAgent() {
  const item = selected?.active;
  if (isCurrentAgent(item) && item.agentStatus?.unread && updateAgentState(selected, item, true)) {
    renderAgents();
  }
}

window.addEventListener("pointerdown", event => {
  if (agentInteraction(selected?.active, event)) acknowledgeVisibleAgent();
});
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

function markActiveAgent() {
  const workspace = globalSkillsView.hidden && !updateTabActive() ? selected : undefined;
  const tabId = workspace?.active?.tab.id;
  const button = tabId && !workspace.agents.hidden ? Array.from(workspace.agentRows.children)
    .find(row => !row.hidden && row.dataset.key === tabId)?.firstElementChild : null;
  const previous = list.querySelector('.agent-row > button[aria-current="true"]');
  if (previous === button) return;
  previous?.removeAttribute("aria-current");
  button?.setAttribute("aria-current", "true");
  if (previous) labels.refresh(previous.firstChild);
  if (button) labels.refresh(button.firstChild);
}

const agentPicker = createAgentPicker(element("agent-choices"), w => workspaces.get(w.id) === w, select);
const agentFilters = {blocked: element("agent-input-filter"), done: element("agent-done-filter")};
let agentFilter;
// Keep the temporary view out of each workspace's saved collapse preference.
const foldAgents = element("fold-agents");
let foldAll = false;
foldAgents.onmousedown = event => event.preventDefault();
foldAgents.onkeydown = activateOnEnter;
foldAgents.onclick = () => {
  foldAll = !foldAll;
  renderAgents(false, rememberWorkspacePosition(list, foldAll));
};
fileTool(agentFilters.blocked, "filter", () => t("ui.agent_input_filter"));
fileTool(agentFilters.done, "done", () => t("ui.agent_done_filter"));
for (const [kind, button] of Object.entries(agentFilters)) {
  button.onclick = () => {
    agentFilter = agentFilter === kind ? undefined : kind;
    for (const [key, control] of Object.entries(agentFilters)) {
      control.setAttribute("aria-pressed", String(key === agentFilter));
    }
    renderAgents();
  };
}

async function recoverSave(workspace, item) {
  if (!canOpenFolder() || !isCurrentAgent(item)) return;
  const agent = item.agent;
  const { action } = saveView(agent, item.agentObserved);
  if (action === "find") {
    if (agent.save?.state === "unknown" && agent.save.id && item.agentObserved) {
      const { id, revision } = agent.save;
      try {
        if (await recheckReported(workspace, item, true)) return;
      } catch (error) {
        if (!liveAgent(workspace, item) || item.agent !== agent || agent.save.id !== id ||
            agent.save.revision !== revision || agent.save.state !== "unknown") return;
        if (!["agent_menu.conversation_missing", "agent_menu.codex_not_current"].includes(error?.key)) return report(error);
      }
      if (!liveAgent(workspace, item) || item.agent !== agent || agent.save.id !== id ||
          agent.save.revision !== revision || agent.save.state !== "unknown") return;
    }
    return openRecentConversations(workspace, true, agent.name === "Codex" ? item : null);
  }
  if (action !== "retry" || agent.retrying) return;
  const { retry, id: conversationId, failedAt } = agent.save;
  delete agent.retryError;
  agent.retrying = true;
  renderAgents();
  try {
    await invoke("retry_conversation_save", {
      id: workspace.id, terminal: agent.terminalId, conversationId, retry, failedAt, revision: agent.save.revision,
      agent: agent.name === "Codex" ? "codex" : "claude",
    });
  } catch (detail) {
    if (agent.save?.retry === retry && agent.save.failedAt === failedAt) {
      agent.retryError = { detail, missing: ["agent_menu.conversation_missing", "agent_menu.conversation_changed"].includes(detail?.key) };
    }
  } finally {
    agent.retrying = false;
    await refreshExternalActivity(true);
  }
}

function updateReviewButton(w, item, row, label) {
  const run = completedReview(w, item);
  let button = row.querySelector(".agent-review");
  if (!run) {
    button?.remove();
    return;
  }
  const { key } = run;
  if (button?.dataset.key !== String(key)) {
    button?.remove();
    button = document.createElement("button");
    button.onclick = () => {
      if (canOpenFolder() && workspaces.get(w.id) === w) w.review.openCompleted(item, key);
    };
    row.firstElementChild.after(button);
  }
  renderReviewButton(button, run, label);
}

function renderAgents(refreshBadge = false, restorePosition = rememberWorkspacePosition(list)) {
  const filter = agentFilters[agentFilter];
  updateWorkspaceCount(workspaceHeading, workspaces);
  if (!workspaces.size) foldAll = false;
  foldAgents.hidden = !workspaces.size;
  foldAgents.disabled = Boolean(filter);
  fileTool(foldAgents, foldAll ? "restoreAgents" : "foldAgents",
    () => t(foldAll ? "ui.restore_agent_groups" : "ui.fold_all_agents"));
  const focused = document.activeElement;
  const focusedInList = focused.closest(".agent-group");
  list.toggleAttribute("data-agent-filter", Boolean(filter));
  let hasAgents = false;
  let emptyMessage = "ui.no_agents";
  const agents = [];
  let waiting = 0;
  for (const w of workspaces.values()) {
    const previous = new Map(Array.from(w.agentRows.children, row => [row.dataset.key, row]));
    const titles = [];
    const groups = agentBuckets(w.items);
    const matches = filter && new Set(groups[agentFilter]);
    for (const item of w.items) {
      if (!isCurrentAgent(item)) continue;
      agents.push({ workspace: w, item });
      const state = item.agentStatus?.state ?? "unknown";
      const needsInput = state === "blocked";
      const key = item.tab.id;
      let row = previous.get(key);
      if (!row) {
        row = document.createElement("div");
        row.className = "agent-row";
        row.dataset.key = key;
        const open = document.createElement("button");
        open.type = "button";
        open.append(document.createElement("span"), document.createElement("small"));
        open.onclick = () => {
          if (canOpenFolder() && workspaces.get(w.id) === w && w.items.includes(item) && isCurrentAgent(item)) {
            select(w, item);
          }
        };
        const rename = decorateButton(document.createElement("button"), "editor", t("agent_menu.history_name_label"));
        rename.type = "button";
        rename.onkeydown = activateOnEnter;
        rename.setAttribute("aria-haspopup", "dialog");
        rename.onclick = () => editAgentConversationName(w, item);
        const recover = document.createElement("button");
        recover.type = "button";
        recover.className = "recover-save";
        recover.onclick = () => void recoverSave(w, item);
        const confirm = document.createElement("div");
        confirm.className = "confirm-name";
        confirm.innerHTML = '<span></span><button type="button"></button><button type="button"></button>';
        const [, apply, cancel] = confirm.children;
        bindMessage(apply, "agent_menu.name_apply");
        bindMessage(cancel, "ui.cancel");
        apply.onclick = () => confirmDraft(w, item, true);
        cancel.onclick = () => confirmDraft(w, item, false);
        row.append(open, rename, recover, confirm);
        w.agentRows.append(row);
      }
      previous.delete(key);
      const [open, rename, recover, confirm] = row.querySelectorAll(":scope > :not(.agent-review)");
      const draft = item.agent.confirmName;
      confirm.hidden = !draft;
      if (!draft) confirm.firstChild.textContent = "";
      else {
        confirm.firstChild.textContent = t("agent_menu.name_compare", {
          previous: draft.previous || draft.id.slice(-8), next: draft.value,
        });
      }
      const label = item.agent.name + " · " + item.name();
      updateReviewButton(w, item, row, label);
      titles.push({span:open.firstChild, name:label, number:item.number});
      const view = saveView(item.agent, item.agentObserved);
      const reason = t("agent_menu.save_" + view.state + "_hint");
      const error = item.agent.retryError && renderMessage(item.agent.retryError.detail);
      const statusLabel = needsInput ? item.agentStatus.reason ?? state : state;
      open.lastChild.textContent = [t("ui.agent_" + statusLabel), !checkingLink(item.agent) && t("agent_menu.save_" + view.state),
        view.name && t("agent_menu." + view.name), error].filter(Boolean).join(" · ");
      const terminal = t("ui.terminal") + " " + item.number;
      open.dataset.sidebarHint = [label, w.path, terminal + " · " + open.lastChild.textContent,
        view.action && reason].filter(Boolean).join("\n");
      open.setAttribute("aria-label", label + " · " + terminal);
      open.setAttribute("aria-description", [w.path, open.lastChild.textContent, reason].join(" · "));
      row.dataset.save = view.state;
      recover.hidden = !view.action;
      if (view.action) {
        recover.disabled = Boolean(item.agent.retrying);
        recover.textContent = t("agent_menu.save_" + view.action);
        describeButton(recover, [label, recover.textContent, reason].join(" · "));
      }
      const canRename = item.agentObserved && !checkingLink(item.agent) && !item.agent.savingName &&
        (Boolean(item.agent.conversation) || !item.agent.identified);
      rename.setAttribute("aria-disabled", String(!canRename));
      describeButton(rename, t(canRename ? "agent_menu.edit_conversation_name" : "agent_menu.name_waiting",
        { conversation: label }));
      row.dataset.state = state;
      row.hidden = Boolean(matches && !matches.has(item));
    }
    for (const row of previous.values()) {
      labels.remove(row.firstChild.firstChild);
      row.remove();
    }
    labels.update(titles, agentLabels(titles));
    w.updateCounts(groups);
    waiting += groups.blocked.length;
    const group = agentGroupView(w.agentRows.childElementCount, w.external.folder?.rows?.length,
      matches?.size, w.agentsCollapsed, Boolean(filter), foldAll);
    w.agents.hidden = !group.visible;
    hasAgents ||= group.present;
    const toggle = w.agentToggle;
    toggle.hidden = !group.toggle;
    if (toggle.hidden && focused === toggle) (filter ?? w.button).focus({preventScroll:true});
    toggle.setAttribute("aria-expanded", String(group.visible));
    describeButton(toggle, t(w.agentsCollapsed ? "ui.expand_agents" : "ui.collapse_agents", {path:w.path}));
    if (w.external.scan === "unavailable") emptyMessage = "external.unavailable";
    else if (w.external.scan === "checking" && emptyMessage === "ui.no_agents") emptyMessage = "external.checking";
  }
  const status = element("agent-list-status");
  status.hidden = hasAgents || !workspaces.size || (!filter && emptyMessage === "ui.no_agents");
  if (filter) emptyMessage = agentFilter === "done" ? "ui.no_unread_agents" : "ui.no_confirmed_agent_requests";
  const text = status.hidden ? "" : t(emptyMessage);
  if (status.textContent !== text) status.textContent = text;
  if (focusedInList && (!focused.isConnected || focused.closest("[hidden]") ||
      (filter && focused.closest(".external-activity")))) (filter ?? (foldAll ? foldAgents : agentFilters.blocked)).focus({ preventScroll: true });
  agentPicker.refresh();
  workspaceSwitcher.refresh();
  hints.refresh();
  markActiveAgent();
  restorePosition?.();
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
    jumpToWorkspace(workspace, item);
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
  if (next && next !== current) jumpToWorkspace(owned.get(next), next);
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

function orderedWorkspaces() {
  const byGroup = new Map(Array.from(workspaces.values(), w => [w.group, w]));
  return Array.from(list.children, group => byGroup.get(group)).filter(Boolean);
}

function createWorkspace(folder) {
  const name = folder.path.split("/").at(-1) || "/";
  const item = document.createElement("li");
  const button = document.createElement("button");
  button.className = "workspace";
  button.innerHTML = '<span></span><span class="folder-path"></span><span class="external-count"></span>';
  const [title, sidebarPath, externalBadge] = button.children;
  title.textContent = name;
  externalBadge.id = "external-" + folder.id;
  button.dataset.sidebarHint = name + "\n" + folder.path;
  button.setAttribute("aria-label", folder.path);
  button.setAttribute("aria-describedby", externalBadge.id);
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
  const presets = document.createElement("button");
  bindMessage(presets, "preset.title");
  presets.setAttribute("aria-haspopup", "dialog");
  presets.onkeydown = activateOnEnter;
  presets.onclick = () => {
    if (!canOpenFolder() || composing) return;
    const origin = selected, active = origin?.active;
    const valid = () => workspaces.get(workspace.id) === workspace && selected === origin && !closing;
    openPresets(workspace, invoke, valid, () => {
      if (!valid() || !canInput() || selected !== origin || origin?.active !== active ||
          !globalSkillsView.hidden || updateTabActive()) return;
      active?.focus?.();
      if (origin) revealPane(origin.panes.element(origin.layout.focus));
    });
  };
  addActionGroup(menu.popover, name, terminal, recentConversations, presets, skills, close);
  for (const [kind, label] of [["codex", "Codex"], ["claude", "Claude Code"]]) {
    const resume = document.createElement("button");
    const fresh = document.createElement("button");
    bindMessage(resume, "agent_menu.resume", { agent: label });
    bindMessage(fresh, "agent_menu.new", { agent: label });
    resume.onclick = () => void openProjectAgent(workspace, kind, true);
    fresh.onclick = () => void openProjectAgent(workspace, kind, false);
    addActionGroup(menu.popover, "", resume, fresh);
  }
  const launchError = document.createElement("p");
  launchError.className = "agent-launch-error";
  launchError.setAttribute("role", "alert");
  launchError.hidden = true;
  const directClose = decorateButton(document.createElement("button"), "close",
    () => t("ui.close_workspace_named", { path: folder.path }));
  directClose.type = "button";
  directClose.classList.add("workspace-close");
  const titleRow = document.createElement("div");
  titleRow.className = "workspace-title";
  titleRow.append(button);
  item.append(titleRow, menu.container, directClose, launchError);
  list.append(item);

  const panel = document.createElement("section");
  panel.className = "session";
  const frame = document.createElement("section");
  frame.className = "workspace-frame";
  frame.hidden = true;
  const heading = document.createElement("div");
  heading.className = "workspace-heading";
  const label = document.createElement("button");
  label.textContent = name + " · " + folder.path;
  label.title = folder.path;
  label.onclick = () => select(workspace);
  const zoom = decorateButton(document.createElement("button"), "zoom", () => t("split.zoom_workspace"));
  const restore = decorateButton(document.createElement("button"), "restore", () => t("split.restore_workspace"));
  zoom.onclick = restore.onclick = () => {
    if (!canOpenFolder() || composing) return;
    const slot = leaves(slots.root).find(s => s.workspace === workspace);
    if (toggleZoom(slots, slot)) select(workspace);
  };
  const hide = decorateButton(document.createElement("button"), "close", () => t("split.hide"));
  hide.onclick = () => {
    if (!canOpenFolder() || !slots.root?.axis) return;
    dismiss(slots, workspace);
    select(slots.focus.workspace);
  };
  const balance = decorateButton(document.createElement("button"), "balance", () => t("split.balance_workspaces"));
  balance.onclick = () => {
    if (!canOpenFolder() || composing || !equalize(slots)) return;
    outer.arrange();
    activate(selected, selected.active);
  };
  heading.append(label, balance, zoom, restore, hide);
  frame.append(heading, panel);
  board.append(frame);
  const tree = document.createElement("div");
  const agents = document.createElement("section");
  agents.className = "agent-group";
  element("trees").append(tree);
  item.append(agents);
  const workspace = {
    ...folder, name, menu, button, group: item, sidebarPath, frame, panel, tree, agents, launchError, zoom, restore, balance,
    items: [], layout: layout(), get active() { return this.layout.focus.active; },
    sequence: 0, opening: new Map(), lastOpen: 0, startingAgents: new Set(),
  };
  workspace.cancelDrag = bindWorkspaceDrag(workspace, slots, frameSize,
    () => !board.hidden && !composing && canInput() && !removingRecentFolder &&
      workspaces.get(workspace.id) === workspace,
    (target, side) => {
      if (show(slots, workspace, side, target)) select(workspace);
    });
  const canSplit = side => selected && frame.hidden && fits(selected.frame, side, ...frameSize);
  const directions = directionButtons("split.workspace", side => {
    if (!canOpenFolder() || composing || !canSplit(side) || !workspaces.has(workspace.id)) return;
    show(slots, workspace, side);
    select(workspace);
  });
  addActionGroup(menu.popover, "", ...directions);
  menu.popover.addEventListener("beforetoggle", event => {
    if (event.newState !== "open") return;
    for (const entry of directions) entry.disabled = !canSplit(entry.dataset.side);
  });
  workspace.closedFiles = new ClosedFiles();
  workspace.panes = workspacePanes(workspace, {
    reopen: pane => reopenFile(workspace, pane),
    create: newTerminal, setTab: setTabSelected,
    allowed: () => canOpenFolder() && !composing && workspaces.has(workspace.id),
    selected: pane => selected === workspace && workspace.layout.focus === pane,
    focus(pane, focus) {
      if (!leaves(workspace.layout.root).includes(pane)) return;
      workspace.layout.focus = pane;
      if (workspace !== selected) select(workspace, pane.active, focus);
      else activate(workspace, pane.active, focus);
    },
  });
  workspace.locations = new Locations();
  workspace.showFolder = dir => {
    if (workspace !== selected || !canOpenFolder()) return;
    workspaceFilesToggle.setAttribute("aria-expanded","true");
    gitReview.close();
    closeWorkspaceSearch();
    void workspace.explorer.reveal(dir,true);
  };
  workspace.navigate = async delta => {
    const history = workspace.locations;
    if (composing || history.replaying || !canOpenFolder() || selected !== workspace) return;
    const start = history.index;
    const origin = workspace.active;
    const current = () => selected === workspace && workspace.active === origin && !workspace.mutating;
    history.replaying = true;
    try {
      for (let entry; (entry = history.step(delta));) {
        const file = await openFile(workspace,entry.path,undefined,current,()=>{});
        if (file && selected === workspace && workspace.active === file) {
          file.visit?.(entry.offset);
          return;
        }
        if (!current()) break;
      }
      history.index = start;
    } finally { history.replaying = false; }
  };
  workspace.recent = new RecentFiles();
  workspace.explorer = createExplorer(tree, folder.id, path => {
    const active = () => selected === workspace && canOpenFolder() && !workspace.tree.hidden;
    if (active()) void openFile(workspace, path, undefined, active);
  }, workspace.recent, (path, row, badge) => {
    if (canOpenFolder()) gitReview.compare(workspace, path, row, badge);
  }, {
    openSelected(path, stillSelected, mode) {
      const active = () => selected === workspace && canOpenFolder() && !tree.hidden && stillSelected();
      void openSelectedFile(workspace, path, active, invoke,
        () => openFile(workspace, path, undefined, active, report, { mode })
      ).catch(detail => {
        if (active()) report({ key: "editor.open_failed", args: { path, detail } });
      });
    },
    bindFile(button, path) {
      workspace.panes.bindFile(button,(pane,side,valid) => {
        const origin = workspace.active;
        const current = () => selected === workspace && workspace.active === origin &&
          !workspace.tree.hidden && canOpenFolder() && !workspace.mutating && valid();
        void openFile(workspace,path,undefined,current,report,{drop:{pane,side}});
      });
    },
    selectedId: () => selected?.id,
    active: () => selected === workspace && canOpenFolder() && !tree.hidden && !workspace.mutating,
    terminal: target => newTerminal(workspace, undefined, undefined, target),
    async copy(target, destination, name) {
      if (workspace.mutating) throw { key: "tree.in_use" };
      workspace.mutating = true;
      try { return await invoke("tree_copy", { target, destination, name }); }
      finally { workspace.mutating = false; }
    },
    trash: target => changeTreePath(workspace, target),
    move: (target, destination, name) => changeTreePath(workspace, target, destination, name),
    changed() {
      if (selected === workspace) {
        gitReview.refresh();
        quickOpen.close();
        if (!element("file-search").hidden) closeWorkspaceSearch();
      }
    },
  });
  workspace.review = createWorkReview(workspace,invoke,tab => {
    if (!workspace.items.includes(tab)) addItem(workspace,tab,false);
    select(workspace,tab);
  }, (line,current)=>openGitLine(workspace,line,()=>selected===workspace && current()), path => {
    const origin = workspace.active;
    void openFile(workspace,path,undefined,() => selected===workspace && workspace.active===origin && canOpenFolder());
  }, () => renderAgents(), (path, head, trigger, current) => {
    gitReview.compare(workspace, path, head, trigger, () => canOpenFolder() && current());
  });
  setupAgents(workspace, externalBadge);
  terminal.onclick = () => {
    if (!canOpenFolder() || workspaces.get(workspace.id) !== workspace) return;
    select(workspace);
    void newTerminal(workspace);
  };
  skills.onclick = () => invoke("open_project_skills", { id: folder.id }).catch(report);
  const closeFolder = () => {
    if (workspaces.get(workspace.id) === workspace) void closeWorkspace(false, workspace);
  };
  close.onclick = directClose.onclick = closeFolder;
  item.oncontextmenu = (event) => {
    if (agents.contains(event.target)) return;
    event.preventDefault();
    menu.open(event);
  };
  button.onclick = () => select(workspace);
  workspace.dispose = () => {
    labels.remove(button.firstChild);
    for (const row of workspace.agentRows.children) labels.remove(row.firstChild.firstChild);
    workspace.cancelDrag();
    workspace.panes.dispose();
    workspace.review.dispose();
    workspace.explorer.dispose();
    for (const entry of workspace.items) {
      entry.dispose?.();
      entry.row.remove();
    }
    item.remove();
    tree.remove();
    frame.remove();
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

async function openWorkspace(path, revision = null, recover = false) {
  const folder = recover ? await invoke("restore_folder", { path })
    : await invoke("register_folder", { path, revision });
  let workspace = workspaces.get(folder.id);
  if (workspace) {
    select(workspace);
  } else {
    workspace = createWorkspace(folder);
    workspaces.set(folder.id, workspace);
    renderAgents();
    updateTabLabels();
    select(workspace);
    prepareConversations(workspace);
    await newTerminal(workspace);
    void refreshExternalActivity();
  }
  if (folder.history_error) {
    report({ key: "ui.recent_save_failed", args: { detail: folder.history_error } });
  }
}

async function readRecoveryCopies() {
  try {
    const { entries, unreadable } = await invoke("load_recovery");
    if (unreadable) restorationFailures.push({ error: { key: "recovery.unreadable" } });
    for (const entry of entries) {
      const space = [...workspaces.values()].find(w => w.path === entry.root);
      const item = space?.items.find(i => i.path === entry.path);
      // The ordinary session already restored this exact retained draft.
      if (recoveryDestination(entry, space?.path, item) === "duplicate") {
        try {
          await invoke("discard_recovery", { token: entry.token });
          continue;
        } catch (error) {
          restorationFailures.push({ error });
        }
      }
      recoveryCopies.push(entry);
    }
  } catch {
    restorationFailures.push({ error: { key: "recovery.unreadable" } });
  }
}

async function recoverFile(entry) {
  let space = [...workspaces.values()].find(w => w.path === entry.root);
  if (!space) {
    await openWorkspace(entry.root, null, true);
    space = [...workspaces.values()].find(w => w.path === entry.root);
  }
  if (!space || space.mutating) return false;
  const item = await openFile(space, entry.path);
  const state = recoveryDestination(entry, space.path, item);
  if (state === "occupied" || state === "duplicate") {
    select(space, item);
    throw { key: "recovery.occupied" };
  }
  if (state !== "restore" || !await item.recover(entry)) return false;
  select(space, item);
  return true;
}

function renderWorkspaceRecovery() {
  const view = element("workspace-recovery");
  const items = element("workspace-recovery-items");
  view.hidden = !restorationFailures.length && !recoveredDrafts.length && !recoveryCopies.length;
  const title = view.querySelector("summary");
  title.dataset.i18n = recoveryCopies.length ? "recovery.title" : "workspace_restore.incomplete";
  title.textContent = t(title.dataset.i18n);
  items.replaceChildren(...restorationFailures.map(({ path, error }) => {
    const line = document.createElement("p");
    bindText(line, () => path ? `${path} — ${renderMessage(error)}` : renderMessage(error));
    return line;
  }));
  for (const entry of [...recoveryCopies, ...recoveredDrafts]) {
    const path = entry.token ? entry.root.replace(/\/$/, "") + "/" + entry.path : entry.path;
    const section = document.createElement("details");
    const label = document.createElement("summary");
    bindMessage(label, "workspace_restore.recovered_draft", { path });
    const text = document.createElement("textarea");
    text.value = entry.draft.text;
    text.readOnly = true;
    bindMessage(text, "ui.file_contents", undefined, "aria-label");
    const discard = document.createElement("button");
    discard.type = "button";
    bindMessage(discard, "ui.discard");
    const error = document.createElement("p");
    error.hidden = true;
    async function decide(restore) {
      if (!canOpenFolder()) return;
      choosing = true;
      try {
        if (restore) {
          if (!await recoverFile(entry)) throw { key: "recovery.unavailable" };
        } else {
          if (await confirmDocument(path, { save: false }) !== "discard") return;
          if (entry.token) await invoke("discard_recovery", { token: entry.token });
        }
        recoveryCopies = recoveryCopies.filter(copy => copy !== entry);
        recoveredDrafts = recoveredDrafts.filter(draft => draft !== entry);
        renderWorkspaceRecovery();
      } catch (detail) {
        error.hidden = false;
        bindMessage(error, detail?.key === "recovery.occupied" ? detail.key
          : restore ? "recovery.unavailable" : "recovery.write_failed");
      } finally {
        choosing = false;
      }
    }
    discard.onclick = () => decide(false);
    section.append(label, error, text);
    if (entry.token) {
      const restore = document.createElement("button");
      restore.className = "primary";
      bindMessage(restore, "recovery.restore");
      restore.onclick = () => decide(true);
      section.append(restore);
    }
    section.append(discard);
    items.append(section);
  }
}

// This WebView's tab layout is disposable. Do not put file contents, terminal
// output, process arguments or a conversation resume command in browser storage.
const reloadKey = "burim.reload-layout";
window.addEventListener("pagehide", () => {
  if (restoring || closing) return;
  try {
    const frame = captureWorkspaces(orderedWorkspaces(), selected, new Set(), [], slots);
    sessionStorage.setItem(reloadKey, JSON.stringify(frame));
  } catch { /* Native tabs can still be attached without a layout. */ }
});

async function sessionForWindow() {
  const live = await invoke("live_workspace_tabs");
  if (live == null) return invoke("load_workspace_session");
  const retained = await invoke("load_workspace_session", { draftsOnly: true }).catch(error => {
    restoreReadFailed = true;
    restorationFailures.push({ error });
  });
  try {
    return reloadSession(live, JSON.parse(sessionStorage.getItem(reloadKey)), retained);
  } catch {
    return reloadSession(live, null, retained);
  }
}

async function restoreLastWorkspace() {
  restoring = true;
  const surfaces = [document.querySelector("aside"), document.querySelector("main")];
  for (const surface of surfaces) surface.inert = true;
  try {
    const session = await sessionForWindow();
    if (!session) return;
    recoveredDrafts = session.recovered;
    const workspace = await restoreWorkspaces(session, async path => {
      const folder = await invoke("restore_folder", { path });
      const workspace = createWorkspace(folder);
      workspace.tree.hidden = true;
      workspaces.set(folder.id, workspace);
      return workspace;
    }, (workspace, tab) => tab.kind === "terminal"
      ? newTerminal(workspace, tab)
      : openFile(workspace, tab.path, tab),
    (workspace, item) => {
      workspace.items.forEach(updateTab);
      activate(workspace, workspace.items.includes(item) ? item : workspace.active);
    },
    (path, error, drafts) => {
      restorationFailures.push({ path, error });
      recoveredDrafts.push(...drafts);
    }, slots);
    updateTabLabels();
    if (workspace) select(workspace);
    for (const space of workspaces.values()) prepareConversations(space);
    void refreshExternalActivity();
  } catch (error) {
    restoreReadFailed = true;
    restorationFailures.push({ error });
  } finally {
    updateWorkspaceCount(workspaceHeading, workspaces);
    await readRecoveryCopies();
    renderWorkspaceRecovery();
    if (recoveryCopies.length) element("workspace-recovery").open = true;
    restoring = false;
    if (selected) selected.lastVisit = ++visitSequence;
    if (selected?.active) recentTabs.visit(selected.active);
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
    for (const space of workspaces.values()) {
      delete space.prefetch;
      delete space.scanning;
    }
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

function confirmClose(quit, workspaces, single = false, warnings = []) {
  bindMessage(element("confirm-title"), single ? "ui.end_item" : quit ? "ui.quit_question" : "ui.close_question");
  const text = warnings.length ? [t("agent_menu.save_quit"), ...warnings.map(w => w.label), ""] : [];
  element("confirm-paths").textContent = [...text, ...workspaces.map(({ path }) => path)].join("\n");
  element("confirm-paths").scrollTop = 0;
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
  if (terminalNameTarget === item) closeTerminalName();
  workspace.items.splice(index, 1);
  forgetTab(item);
  const wasActive = item === workspace.active;
  remove(workspace.layout, item);
  item.dispose?.();
  if (workspace === selected && item.kind === "git") gitReview.refresh();
  if ((item.refreshDisk || item.kind === "git") && !workspace.frame.hidden) updateFileWatch();
  item.row.remove();
  item.panel.remove();
  for (const entry of workspace.items) updateTab(entry);
  if (wasActive && !updateTabActive()) activate(workspace, workspace.active, focus);
  else workspace.panes.render();
  renderAgents();
  return true;
}

async function finishTabClose(workspace, item, focus) {
  await item.close?.();
  if (removeItem(workspace, item, focus)) workspace.closedFiles.record(item);
}

async function closeOthers(workspace, pane, keep, targets) {
  if (workspace.mutating || !canOpenFolder() || workspace !== selected) return;
  if (targets.includes(pane.active) && otherSavedFiles(pane, keep).includes(pane.active)) {
    select(workspace, keep);
  }
  closing = true;
  try {
    await closeSavedFiles(pane, keep, targets, item => finishTabClose(workspace, item, false));
  } catch (error) {
    report(error);
  } finally {
    closing = false;
    focusTerminal(selected);
  }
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
      if (decision === "cancel") return;
      if (decision === "save" && !await item.save()) {
        select(workspace, item);
        return;
      }
    }
    if (!workspace.items.includes(item)) return;
    await finishTabClose(workspace, item, true);
  } catch (error) {
    report(error);
  } finally {
    closing = false;
    focusTerminal(selected);
  }
}

async function quitRisks(candidates) {
  const items = candidates.flatMap(w => w.items);
  await refreshExternalActivity(true);
  // A resumed process can finish reading its history between scheduled probes.
  // Join any active check before deciding which tabs still need a warning.
  await Promise.allSettled(candidates.flatMap(workspace => workspace.items
    .filter(item => liveAgent(workspace, item) && item.agent.save?.state === "unknown")
    .map(item => item.agent.save.id ? recheckReported(workspace, item, true) : probeCodex(workspace, item, true))));
  const names = items.map(item => item.agent?.nameRequest).filter(Boolean);
  if (names.length) await Promise.allSettled(names);
  return candidates.flatMap(w => w.items.flatMap(item => {
    if (!isCurrentAgent(item)) return [];
    const agent = item.agent;
    return risks(agent, item.agentObserved).map(risk => ({
      ...risk, label: [w.path, agent.name, item.name(), t("agent_menu." + risk.reason)].join(" · "),
    }));
  }));
}

async function closeWorkspace(quit = false, workspace = selected) {
  const locked = [];
  const sourceEditor = globalSkills.sourceViewer;
  if (closing || choosing || restoring || (!quit && !workspace) || document.querySelector("dialog[open]") ||
      (quit && sourceEditor.busy())) return;
  const candidates = quit ? orderedWorkspaces() : [workspace];
  if (candidates.some(w => w.mutating || w.opening.size || w.items.some(item => item.busy?.()))) return;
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
    let warnings = quit ? await quitRisks(candidates) : [];
    if ((sessions.length || warnings.length) && !await confirmClose(quit, sessions, false, warnings)) return;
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
        if (decision === "cancel") return;
        if (decision === "save") saves.push({ candidate, file });
        if (decision === "keep") kept.add(file);
      }
    }
    if (saveSource && !await sourceEditor.save()) return;
    for (const {candidate, file} of saves) {
      if (!await file.save()) {
        select(candidate, file);
        return;
      }
    }
    for (const space of candidates) {
      for (const item of space.items.filter(item => item.kind === "editor")) {
        item.lockPath(true);
        locked.push(item);
      }
    }
    await Promise.all(locked.map(item => item.flushRecovery()));
    if (quit) {
      for (;;) {
        const current = await quitRisks(candidates);
        if (!needsConfirmation(warnings, current)) break;
        if (!await confirmClose(true, sessions, false, current)) return;
        warnings = current;
      }
      const session = restoreReadFailed && !workspaces.size ? null
        : captureWorkspaces(orderedWorkspaces(), selected, kept, recoveredDrafts, slots);
      await invoke("quit", { session });
      locked.length = 0;
    }
    else {
      for (const item of locked) await item.retireKept();
      await invoke("close_workspace", { id: workspace.id });
      locked.length = 0;
      workspaces.delete(workspace.id);
      for (const item of workspace.items) forgetTab(item);
      workspace.dispose();
      updateTabLabels();
      dismiss(slots, workspace);
      if (workspace === selected) select(slots.focus?.workspace ?? orderedWorkspaces()[0]);
      else {
        paintBoard();
        updateFileWatch();
      }
      renderAgents();
      void refreshExternalActivity();
    }
  } catch (error) {
    report(error);
  } finally {
    for (const item of locked) item.lockPath(false);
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
listen("open-editor-settings", () => {
  if (canOpenFolder()) {
    closeActionMenu();
    editorFont.open();
  }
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
let fileWatchTargets = [];
let fileWatchRevision = 0;
let watched = new Set();
function refreshOpenDocuments(workspace, paths) {
  if (!workspace || workspace.frame.hidden || document.hidden) return;
  // A viewer is registered only after its first image has decoded.
  for (const path of workspace.opening.keys()) {
    if (!paths || affectsDocument([path], paths)) workspace.opening.set(path, true);
  }
  for (const item of workspace.items) item.refreshDisk?.(paths);
}
function updateFileWatch(retry = false) {
  const targets = [...workspaces.values()];
  if (!retry && targets.length === fileWatchTargets.length && targets.every((w, i) => w === fileWatchTargets[i])) return;
  fileWatchTargets = targets;
  const revision = ++fileWatchRevision;
  const subscriptions = targets.map(w => [w.id, w.watchRevision ??= revision]);
  void invoke("watch_workspace_files", { targets: subscriptions, revision }).catch(() => []).then(started => {
    if (revision !== fileWatchRevision) return;
    watched = new Set(started);
    for (const w of targets) {
      w.recent.unavailable = !watched.has(w.id);
      if (w.recent.unavailable) { w.recent.gap = true; w.review.gap(); }
      refreshOpenDocuments(w);
    }
    selected?.explorer.renderRecent();
    if (selected && watched.has(selected.id)) return selected.explorer.changed([], true);
  }).catch(() => {});
}
await listen("workspace-files-changed", ({ payload }) => {
  const workspace = routeFileEvent(workspaces, payload);
  if (!workspace) return;
  if (payload.reset || payload.rescan) workspace.review.gap();
  if (payload.reset) {
    workspace.watchRevision = undefined;
    if (workspace === selected) gitReview.refresh();
    return updateFileWatch(true);
  }
  if (workspace === selected && !document.hidden) {
    if (payload.rescan || Object.keys(payload.recent).length) {
      workspace.explorer.renderRecent(payload.rescan ? undefined : payload.recent);
    }
    if (gitToggle.hidden && (payload.rescan || payload.paths.includes(".git"))) gitReview.refresh();
    else gitReview.changed();
    if (payload.rescan || payload.folders.length) {
      void workspace.explorer.changed(payload.folders, payload.rescan);
    }
  }
  refreshOpenDocuments(workspace, payload.rescan ? undefined : new Set(payload.paths));
}).catch(report);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  if (watched.size < fileWatchTargets.length) updateFileWatch(true);
  selected?.explorer.renderRecent();
  if (selected) void selected.explorer.changed([], true);
  for (const slot of leaves(slots.root)) refreshOpenDocuments(slot.workspace);
  gitReview.refresh();
});
window.addEventListener("focus", () => {
  for (const slot of leaves(slots.root)) refreshOpenDocuments(slot.workspace);
  gitReview.refresh();
});
await listen("quick-open-file", showQuickOpen).catch(report);
await listen("quick-open-conversation", showConversationQuickOpen).catch(report);
void restoreLastWorkspace();
window.addEventListener("compositionstart", () => { composing = true; }, true);
window.addEventListener("compositionend", () => { composing = false; }, true);
window.addEventListener("blur", () => { composing = false; });
window.addEventListener("keydown", (event) => {
  if (event.metaKey && event.altKey && !event.ctrlKey && !event.shiftKey &&
      ["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(event.key) &&
      !composing && !event.isComposing && event.keyCode !== 229 && canInput() &&
      globalSkillsView.hidden && !updateTabActive() && selected &&
      event.target.closest?.(".work-pane") && !event.target.closest("input, select, textarea:not(.xterm-helper-textarea)")) {
    event.preventDefault();
    event.stopImmediatePropagation();
    const next = adjacentPane(slots,event.key);
    if (next) {
      event.target.dispatchEvent(new Event("burim-pane-leave"));
      next.workspace.layout.focus = next.pane;
      jumpToWorkspace(next.workspace, next.pane.active);
    }
    return;
  }
  if (event.metaKey && event.shiftKey && !event.ctrlKey && !event.altKey && event.code === "KeyT" &&
      !composing && !event.isComposing && event.keyCode !== 229 && canInput() &&
      globalSkillsView.hidden && !updateTabActive() && selected) {
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) reopenFile(selected, selected.layout.focus);
    return;
  }
  if (event.metaKey && !event.ctrlKey && !event.altKey && event.code === "KeyP" &&
      !event.isComposing && event.keyCode !== 229) {
    const opened = event.shiftKey ? showConversationQuickOpen() : showQuickOpen();
    if (opened) {
      event.preventDefault();
      event.stopImmediatePropagation();
      return;
    }
  }
  if (event.metaKey && !event.shiftKey && !event.ctrlKey && !event.altKey &&
      event.key.toLowerCase() === "f" && !composing && !event.isComposing &&
      event.keyCode !== 229 && canInput() && globalSkillsView.hidden && !updateTabActive() &&
      selected?.active?.openFind?.()) {
    event.preventDefault();
    event.stopImmediatePropagation();
    return;
  }
  if (event.metaKey && event.shiftKey && !event.ctrlKey && !event.altKey &&
      event.code === "KeyJ" && !composing && !event.isComposing && event.keyCode !== 229 && canInput()) {
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) nextWaitingTerminal();
    return;
  }
  if (!event.isComposing && agentInteraction(selected?.active, event)) acknowledgeVisibleAgent();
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
