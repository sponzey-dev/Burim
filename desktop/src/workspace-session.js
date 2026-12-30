import { leaves, pinsFirst, show } from "./split-layout.js";

// Shells can exit between capture and the native write. Indices would then
// refer to unrelated tabs. These keys are local to one workspace.
function tabKey(item) {
  return item.kind === "terminal" ? "terminal:" + item.number : "editor:" + item.path;
}

function encode(node, leaf) {
  if (!node.axis) return leaf(node);
  const { axis, ratio, first, second } = node;
  return { axis, ratio, first: encode(first, leaf), second: encode(second, leaf) };
}

function captureGroups(tree, items) {
  return encode(tree.root, pane => {
    const members = pane.items.filter(item => items.includes(item));
    const pinned = members.filter(item => item.pinned).map(tabKey);
    return {
      items: members.map(tabKey),
      ...(pinned.length && { pinned }),
      active: items.includes(pane.active) ? tabKey(pane.active) : null,
      focused: pane === tree.focus,
    };
  });
}

// Only resolve references to objects that have already opened. A lost item
// prunes its branch. Corrupt geometry never replaces the working flat view.
function decode(saved, leaf, depth = 0) {
  if (!saved || typeof saved !== "object" || depth > 96) throw Error("Invalid split");
  if (!("axis" in saved)) return leaf(saved);
  const { axis, ratio } = saved;
  if (!["x","y"].includes(axis) || !Number.isFinite(ratio) || ratio <= 0 || ratio >= 1) {
    throw Error("Invalid divider");
  }
  const first = decode(saved.first, leaf, depth+1);
  const second = decode(saved.second, leaf, depth+1);
  return first && second ? {axis,ratio,first,second} : first ?? second;
}

function restoreGroups(tree, saved, opened) {
  const items = opened.filter(Boolean);
  const remaining = new Map(items.map(item => [tabKey(item),item]));
  if (remaining.size !== items.length) return false;
  let focus;
  const pinned = new Set();
  const seen = new Set();
  try {
    const root = decode(saved, entry => {
      if (!Array.isArray(entry.items)) throw Error("Invalid group");
      const members = [];
      for (const key of entry.items) {
        if (typeof key !== "string" || seen.has(key)) throw Error("Invalid tab");
        seen.add(key);
        if (remaining.has(key)) members.push(remaining.get(key));
        remaining.delete(key);
      }
      if (entry.items.length && !members.length) return;
      const active = members.find(item => tabKey(item) === entry.active) ?? members[0];
      if (Array.isArray(entry.pinned)) {
        const keys = new Set(entry.pinned);
        for (const item of members) if (keys.has(tabKey(item))) pinned.add(item);
      }
      const pane = {items:members,active};
      if (entry.focused) {
        if (focus) throw Error("Multiple focused groups");
        focus = pane;
      }
      return pane;
    });
    if (!root || remaining.size) return false;
    // Apply only after validating the complete layout. Old sessions omit pins.
    for (const item of items) item.pinned = pinned.has(item);
    for (const pane of leaves(root)) pinsFirst(pane.items);
    tree.root = root;
    tree.focus = focus ?? leaves(root)[0];
    return true;
  } catch {
    return false;
  }
}

function restoreBoard(board, saved, restored, selected) {
  const seen = new Set();
  if (saved) {
    try {
      const root = decode(saved, ({path}) => {
        if (typeof path !== "string" || seen.has(path)) throw Error("Invalid slot");
        seen.add(path);
        const workspace = restored.get(path);
        if (workspace) return {workspace};
      });
      const slots = leaves(root);
      const focus = selected ? slots.find(s => s.workspace === selected) : slots[0];
      if (focus) {
        Object.assign(board,{root,focus});
        return focus.workspace;
      }
    } catch {
      // Display the selected workspace alone, retaining all other workspaces.
    }
  }
  const fallback = selected ?? restored.values().next().value;
  if (fallback) show(board,fallback);
  return fallback;
}

function nameDraft(item) {
  const agent = item.agent;
  const draft = agent?.writingName ?? agent?.confirmName ?? agent?.failedName ?? agent?.pausedName ??
    (agent?.pendingName ? { id: agent.pendingTarget, value: agent.pendingName } : agent?.heldName);
  if (draft?.value && (draft.id || agent.name === "Claude Code")) {
    return { nameDraft: { agent: agent.name, id: draft.id ?? null, value: draft.value } };
  }
  if (item.nameDraft) return { nameDraft: item.nameDraft };
  const value = agent?.name === "Codex" ? draft?.value : item.codexDraft;
  return value ? { codexDraft: value } : {};
}

export function captureWorkspaces(workspaces, selected, kept = new Set(), recovered = [], board) {
  return {
    version: 1,
    ...(board?.root?.axis && {layout: encode(board.root, slot => ({path: slot.workspace.path}))}),
    selected: selected?.path ?? null,
    recovered,
    workspaces: Array.from(workspaces, workspace => {
      const items = workspace.items.filter(item => item.kind === "terminal" || item.kind === "editor" || item.kind === "viewer");
      const index = items.indexOf(workspace.active);
      return {
        path: workspace.path,
        ...(workspace.agentsCollapsed && {agentsCollapsed: true}),
        ...(workspace.searchPinned && {searchPinned: true}),
        ...(workspace.layout && {layout: captureGroups(workspace.layout, items)}),
        active: index < 0 ? null : index,
        tabs: items.map(item => item.kind === "terminal"
          ? {
              kind: "terminal", number: item.number,
              ...(item.terminalId && { terminal: item.terminalId() }),
              ...(item.customName && { name: item.customName }),
              ...nameDraft(item),
            }
          : { kind: "editor", path: item.path, ...(item.kind === "editor" && kept.has(item) && { draft: item.draft() }) }),
      };
    }),
  };
}

export async function restoreWorkspaces(session, openFolder, openTab, activate, failed, board) {
  const seen = new Set();
  const restored = new Map();
  for (const entry of session.workspaces) {
    if (seen.has(entry.path)) continue;
    seen.add(entry.path);
    let workspace;
    try {
      workspace = await openFolder(entry.path);
    } catch (error) {
      failed(entry.path, error, entry.tabs.filter(tab => tab.draft).map(tab => ({
        path: `${entry.path}/${tab.path}`, draft: tab.draft,
      })));
      continue;
    }
    workspace.agentsCollapsed = entry.agentsCollapsed === true;
    workspace.searchPinned = entry.searchPinned === true;
    restored.set(entry.path, workspace);
    const items = [];
    for (const tab of entry.tabs) {
      try {
        items.push(await openTab(workspace, tab));
      } catch (error) {
        const path = `${entry.path}/${tab.path}`;
        failed(path, error, tab.draft ? [{ path, draft: tab.draft }] : []);
        items.push(undefined);
      }
    }
    const split = workspace.layout && entry.layout && restoreGroups(workspace.layout, entry.layout, items);
    activate(workspace, split ? workspace.layout.focus.active : items[entry.active] ?? items.find(Boolean));
  }
  const selected = restored.get(session.selected);
  return board ? restoreBoard(board, session.layout, restored, selected)
    : selected ?? restored.values().next().value;
}

// A WebView reload leaves the native workspace alive. Layout is only a hint:
// neither a stale tab number nor a saved Codex ID may start another process.
export function reloadSession(live, layout, retained) {
  const folders = new Map(live.map(folder => [folder.path, folder]));
  const workspaces = [];
  function restore(entry) {
    const folder = folders.get(entry.path);
    if (!folder) return;
    folders.delete(entry.path);
    const remaining = new Map(folder.tabs.map(tab => [tab.terminal, tab]));
    const tabs = [];
    let active = null;
    for (const [index, tab] of (entry.tabs ?? []).entries()) {
      if (tab.kind === "terminal") {
        const current = remaining.get(tab.terminal);
        if (!current) continue;
        remaining.delete(tab.terminal);
        tabs.push({kind:"terminal", ...current, name:tab.name, codexDraft:tab.codexDraft, nameDraft:tab.nameDraft});
      } else if (tab.kind === "editor") {
        tabs.push({kind:"editor", path:tab.path});
      } else continue;
      if (index === entry.active) active = tabs.length - 1;
    }
    for (const tab of remaining.values()) tabs.push({kind:"terminal", ...tab});
    workspaces.push({...entry, active, tabs});
  }
  for (const entry of layout?.workspaces ?? []) restore(entry);
  for (const path of folders.keys()) restore({path});
  const recovered = [...(retained?.recovered ?? [])];
  for (const entry of retained?.workspaces ?? []) {
    const workspace = workspaces.find(w => w.path === entry.path);
    for (const tab of entry.tabs) {
      if (tab.kind !== "editor" || !tab.draft) continue;
      const opened = workspace?.tabs.find(t => t.kind === "editor" && t.path === tab.path);
      if (opened) opened.draft = tab.draft;
      else recovered.push({ path: `${entry.path}/${tab.path}`, draft: tab.draft });
    }
  }
  return {version:1, selected:layout?.selected, layout:layout?.layout, recovered, workspaces};
}
