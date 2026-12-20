import { invoke } from "@tauri-apps/api/core";
import { bindMessage, bindText, renderMessage, t } from "./i18n.js";
import { addActionGroup, createActionMenu } from "./controls.js";

export function fileIcon(name) {
  const dot = name.lastIndexOf(".");
  const extension = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (/^(c|cpp|css|go|html|java|js|jsx|py|rb|rs|sh|swift|ts|tsx)$/.test(extension)) return "file-code";
  if (/^(md|mdx|rst|txt)$/.test(extension)) return "file-text";
  if (/^(csv|env|gitignore|ini|json|lock|toml|xml|yaml|yml)$/.test(extension)) return "file-data";
  if (/^(gif|ico|jpe?g|png|svg|webp)$/.test(extension)) return "file-image";
  return "file";
}

export function createDirectoryRequest(read, apply, fail) {
  let revision = 0;
  const load = async () => {
    const request = ++revision;
    try {
      const entries = await read();
      if (request !== revision) return false;
      apply(entries);
      return true;
    } catch (error) {
      if (request === revision) fail(error);
      return false;
    }
  };
  load.invalidate = () => { revision++; };
  return load;
}

export function fileRevealAction(id, button, rows, send = invoke) {
  const { path } = button.dataset;
  return async () => {
    if (rows.get(path) !== button || !button.getClientRects().length) return;
    await send("editor_reveal_file", { id, path });
  };
}

export function markRecentFile(button, deleted) {
  const active = deleted === false;
  button.toggleAttribute("data-recent", active);
  if (active) bindMessage(button, "recent_files.changed", { path: button.dataset.path }, "aria-label");
  else {
    bindText(button, "", "aria-label");
    button.removeAttribute("aria-label");
  }
}

function recentList(root, recent, open, compare) {
  const section = document.createElement("details");
  section.className = "recent-files";
  const title = document.createElement("summary");
  const warning = document.createElement("p");
  warning.setAttribute("role", "status");
  warning.className = "recent-warning";
  const list = document.createElement("div");
  const empty = document.createElement("p");
  bindMessage(empty, "recent_files.empty");
  section.append(title, empty, list);
  root.append(section, warning);
  const lines = new Map();
  function render(changes) {
    const count = String(recent.entries.size);
    if (title.dataset.count !== count) {
      title.dataset.count = count;
      bindMessage(title, "recent_files.title", { count });
    }
    warning.hidden = !recent.unavailable && !recent.gap;
    if (!warning.hidden) bindMessage(warning, recent.unavailable ? "recent_files.unavailable" : "recent_files.gap");
    empty.hidden = recent.entries.size > 0 || !warning.hidden;
    const note = list.querySelector(".recent-comparison");
    if (note && (!section.open || !changes || Object.hasOwn(changes, note.parentElement.dataset.path))) {
      note.remove();
    }
    if (!section.open) return;
    for (const [path, line] of lines) {
      if (recent.entries.has(path)) continue;
      line.remove();
      lines.delete(path);
    }
    const focus = list.contains(document.activeElement) && document.activeElement;
    let position = list.firstChild;
    for (const [path, deleted] of [...recent.entries].reverse()) {
      let line = lines.get(path);
      if (!line) {
        line = document.createElement("div");
        line.dataset.path = path;
        const file = document.createElement("button");
        file.textContent = file.title = path;
        file.onclick = () => open(path);
        const removed = document.createElement("small");
        bindMessage(removed, "git.deleted");
        const diff = document.createElement("button");
        diff.className = "recent-diff";
        bindMessage(diff, "recent_files.compare");
        bindMessage(diff, "recent_files.compare_path", { path }, "aria-label");
        diff.onclick = () => compare(path, line);
        line.append(file, removed, diff);
        lines.set(path, line);
      }
      line.firstChild.disabled = deleted;
      line.children[1].hidden = !deleted;
      if (line !== position) list.insertBefore(line, position);
      position = line.nextSibling;
    }
    if (focus && focus.isConnected && document.activeElement !== focus) focus.focus({ preventScroll: true });
  }
  section.ontoggle = () => render();
  render();
  return render;
}

export function createExplorer(root, id, open, recent, compare) {
  let selected;
  let refreshing;
  let changing;
  let rescan = false;
  const changedFolders = new Set();
  const rows = new Map();
  const renderList = recentList(root, recent, open, compare);
  let marked = new Set();
  function renderRecent(changes) {
    renderList(changes);
    const next = new Set();
    for (const [path, deleted] of recent.entries) {
      if (deleted) continue;
      next.add(path);
      const button = rows.get(path);
      if (!marked.has(path) && button && !button.hasAttribute("aria-expanded")) markRecentFile(button, false);
    }
    for (const path of marked) {
      const button = rows.get(path);
      if (!next.has(path) && button?.hasAttribute("data-recent")) markRecentFile(button, true);
    }
    marked = next;
  }
  let fileMenu;
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  status.hidden = true;

  function mark(path) {
    if (!path) return;
    rows.get(selected)?.removeAttribute("aria-current");
    selected = path;
    rows.get(path)?.setAttribute("aria-current", "true");
  }

  function branch(parent, path, depth) {
    const current = { parent, children: new Map(), stale: true };
    let notice;
    function message(key, error) {
      notice?.remove();
      notice = document.createElement("div");
      const detail = document.createElement("p");
      notice.append(detail);
      if (!error) bindMessage(detail, key);
      else {
        bindText(detail, () => renderMessage(error));
        const retry = document.createElement("button");
        retry.className = "tree-retry";
        bindMessage(retry, "ui.retry_tree", { path: path || "/" });
        retry.onclick = () => void load(current, true);
        notice.append(retry);
      }
      parent.append(notice);
    }
    current.read = createDirectoryRequest(
      () => invoke("editor_list", { id, path }),
      entries => {
        if (current.disposed) return;
        current.stale = false;
        notice?.remove();
        notice = undefined;
        const { children } = current;
        const next = new Map();
        const focused = document.activeElement;
        for (const entry of entries) {
          const node = children.get(entry.path);
          if (node && Boolean(node.folder) !== entry.directory) {
            remove(node);
            children.delete(entry.path);
          }
        }
        let position = parent.firstChild;
        for (const entry of entries.sort((a, b) => Number(b.directory) - Number(a.directory))) {
          const node = children.get(entry.path) ?? row(entry, depth);
          next.set(entry.path, node);
          for (const item of [node.button, node.folder?.parent].filter(Boolean)) {
            if (item !== position) parent.insertBefore(item, position);
            position = item.nextSibling;
          }
        }
        for (const [entry, node] of children) {
          if (!next.has(entry)) remove(node);
        }
        current.children = next;
        if (!entries.length) message("ui.empty_folder");
        if (focused?.isConnected && parent.contains(focused) && focused !== document.activeElement) {
          focused.focus({ preventScroll: true });
        }
      },
      error => {
        if (current.disposed) return;
        current.stale = true;
        message(null, error);
      },
    );
    return current;
  }

  function showFileMenu(button) {
    const menu = createActionMenu(() => t("editor.reveal_file"), {
      contextTarget: button, dismissOnOutsidePointerDown: true,
    });
    const action = document.createElement("button");
    bindMessage(action, "editor.reveal_file");
    const reveal = fileRevealAction(id, button, rows);
    action.onclick = async () => {
      status.hidden = true;
      try {
        await reveal();
      } catch {
        if (top.disposed) return;
        bindText(status, () => button.dataset.path + " — " + t("editor.reveal_failed"));
        status.hidden = false;
      }
    };
    addActionGroup(menu.popover, null, action);
    document.body.append(menu.container);
    menu.popover.addEventListener("toggle", event => {
      if (event.newState !== "closed") return;
      menu.container.remove();
      if (fileMenu === menu) fileMenu = undefined;
    });
    fileMenu = menu;
    menu.open();
  }

  function row(entry, depth) {
    const button = document.createElement("button");
    button.className = "tree-row";
    const name = entry.path.split("/").at(-1);
    const icon = document.createElement("span");
    icon.className = `tree-icon ${entry.directory ? "tree-folder" : fileIcon(name)}`;
    icon.setAttribute("aria-hidden", "true");
    const label = document.createElement("span");
    label.className = "tree-label";
    label.textContent = name;
    button.append(icon, label);
    button.title = entry.path;
    button.dataset.path = entry.path;
    rows.set(entry.path, button);
    if (!entry.directory) {
      if (recent.entries.get(entry.path) === false) markRecentFile(button, false);
      button.onclick = () => open(entry.path);
      button.oncontextmenu = event => {
        event.preventDefault();
        showFileMenu(button);
      };
      button.onkeydown = event => {
        if (event.isComposing || !(event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) return;
        event.preventDefault();
        showFileMenu(button);
      };
      if (selected === entry.path) mark(selected);
      return { button };
    }
    const group = document.createElement("div");
    group.className = "tree-group";
    group.style.setProperty("--tree-depth", depth + 1);
    group.hidden = true;
    const folder = branch(group, entry.path, depth + 1);
    button.setAttribute("aria-expanded", "false");
    button.onclick = () => {
      group.hidden = !group.hidden;
      button.setAttribute("aria-expanded", String(!group.hidden));
      if (!group.hidden) void refreshVisible(folder, false);
    };
    return { button, folder };
  }

  function remove(node) {
    if (fileMenu?.trigger === node.button) fileMenu.popover.hidePopover();
    rows.delete(node.button.dataset.path);
    node.button.remove();
    if (node.folder) {
      disposeBranch(node.folder);
      node.folder.parent.remove();
    }
  }

  function disposeBranch(current) {
    current.disposed = true;
    for (const node of current.children.values()) remove(node);
  }

  function load(current, force = false) {
    if (current.disposed) return Promise.resolve(false);
    if (current.pending && !force) return current.pending;
    current.parent.setAttribute("aria-busy", "true");
    const pending = current.read().finally(() => {
      if (current.pending !== pending) return;
      current.pending = undefined;
      current.parent.removeAttribute("aria-busy");
    });
    current.pending = pending;
    return pending;
  }

  function invalidate(current) {
    current.stale = true;
    current.read.invalidate();
    current.pending = undefined;
    current.parent.removeAttribute("aria-busy");
    for (const node of current.children.values()) if (node.folder) invalidate(node.folder);
  }

  async function refreshVisible(current, force = true) {
    if (current.disposed) return false;
    if ((force || current.stale) && !await load(current, force)) return false;
    const visible = [...current.children.values()].flatMap(({ folder }) =>
      folder && !folder.parent.hidden ? [refreshVisible(folder, force)] : []);
    return (await Promise.all(visible)).every(Boolean);
  }

  const tree = document.createElement("div");
  root.append(status, tree);
  const top = branch(tree, "", 0);

  function refresh() {
    if (refreshing) return refreshing;
    status.hidden = false;
    bindMessage(status, "editor.files_refreshing");
    invalidate(top);
    refreshing = refreshVisible(top).then(ok => {
      bindMessage(status, ok ? "editor.files_refreshed" : "editor.files_refresh_failed");
      return ok;
    }).finally(() => { refreshing = undefined; });
    return refreshing;
  }

  function visibleFolder(path) {
    let folder = top;
    let key = "";
    for (const part of path ? path.split("/") : []) {
      key = key ? `${key}/${part}` : part;
      folder = folder.children.get(key)?.folder;
      if (!folder) return undefined;
      if (folder.parent.hidden) {
        invalidate(folder);
        return undefined;
      }
    }
    return folder;
  }

  async function drainChanges() {
    while (!top.disposed && (rescan || changedFolders.size)) {
      if (refreshing) await refreshing;
      const all = rescan;
      const folders = [...changedFolders].sort((a, b) => a.split("/").length - b.split("/").length);
      rescan = false;
      changedFolders.clear();
      if (all) {
        invalidate(top);
        await refreshVisible(top);
      } else {
        for (const path of folders) {
          const folder = visibleFolder(path);
          if (folder) await load(folder, true);
        }
      }
    }
  }

  function changed(folders, all = false) {
    for (const folder of folders) changedFolders.add(folder);
    rescan ||= all;
    changing ??= drainChanges().finally(() => {
      changing = undefined;
      if (!top.disposed && (rescan || changedFolders.size)) return changed([]);
    });
    return changing;
  }

  tree.onkeydown = event => {
    const current = event.target;
    const visible = Array.from(tree.querySelectorAll("button")).filter(row => row.clientHeight);
    const index = visible.indexOf(current);
    if (index < 0 || event.isComposing) return;
    const expanded = current.getAttribute("aria-expanded");
    let next;
    switch (event.key) {
      case "ArrowDown": next = visible[index + 1]; break;
      case "ArrowUp": next = visible[index - 1]; break;
      case "ArrowRight":
        if (expanded === "false") current.click();
        else if (expanded) next = current.nextElementSibling.querySelector("button");
        break;
      case "ArrowLeft":
        if (expanded === "true") current.click();
        else if (current.parentElement !== tree) next = current.parentElement.previousElementSibling;
        break;
      case "Home": next = visible[0]; break;
      case "End": next = visible.at(-1); break;
      default: return;
    }
    event.preventDefault();
    next?.focus();
  };
  void load(top);
  return { mark, refresh, changed, renderRecent, dispose: () => disposeBranch(top) };
}
