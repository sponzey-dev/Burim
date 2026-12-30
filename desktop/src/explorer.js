import { hasTextPreview } from "./document-preview.js";
import { navigateTree } from "./navigation.js";
import { invoke } from "@tauri-apps/api/core";
import { bindMessage, bindText, renderMessage, t } from "./i18n.js";
import { addActionGroup, createActionMenu, describeButton, fileTool } from "./controls.js";

export function fileIcon(name) {
  const dot = name.lastIndexOf(".");
  const extension = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (/^(c|cpp|css|go|html?|java|js|jsx|py|rb|rs|sh|swift|ts|tsx)$/.test(extension)) return "file-code";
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

export function menuContext(id, path, directory) {
  return { id, path, directory, dir: directory ? path : path.split("/").slice(0, -1).join("/") };
}

export function currentContext(context, id, visible, button, rows) {
  return visible && context.id === id && (!context.path || rows.get(context.path) === button) &&
    button.getClientRects().length > 0;
}

const gitCodes = {
  modified:"M", added:"A", untracked:"U", renamed:"R", conflict:"!", unreadable:"?", deleted:"D",
};

export function fileDecoration(state, path, deleted) {
  const changes = state?.paths.get(path) ?? [];
  return {
    recent: state?.kind === "none" && deleted === false,
    code: changes.map(entry => gitCodes[entry.status]).join(""),
    changes,
  };
}

function gitDescription(path, changes) {
  const details = changes.map(entry => {
    const base = entry.status === "untracked" ? "newBase" : entry.staged ? "indexBase" : "diskBase";
    const source = entry.previous ? " (" + entry.previous + ")" : "";
    return t("git." + entry.status) + source + " · " + t("git." + base);
  });
  return [t("recent_files.compare_path", {path}), ...details].join(" · ");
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

export function recentRow(path, open, compare) {
  const line = document.createElement("div");
  line.dataset.path = path;
  const file = document.createElement("button");
  file.textContent = file.title = path;
  file.onclick = () => open(path);
  const removed = document.createElement("small");
  bindMessage(removed, "git.deleted");
  const diff = document.createElement("button");
  diff.className = "recent-diff";
  fileTool(diff, "diff", () => t("recent_files.compare_path", { path }));
  diff.onclick = () => compare(path, line);
  line.append(file, removed, diff);
  return line;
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
        line = recentRow(path, open, compare);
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

export function createExplorer(root, id, open, recent, compare, actions) {
  let selected;
  let lastRevealed;
  let commandRevision = 0;
  let refreshing;
  let changing;
  let rescan = false;
  const changedFolders = new Set();
  const rows = new Map();
  const renderList = recentList(root, recent, open, compare);
  let gitStatus;
  const gitError = document.createElement("p");
  gitError.setAttribute("role", "status");
  gitError.hidden = true;
  bindMessage(gitError, "git.failed");
  root.append(gitError);
  function decorateFile(button) {
    const path = button.dataset.path;
    const {code, changes, recent: dot} = fileDecoration(gitStatus, path, recent.entries.get(path));
    if (button.hasAttribute("data-recent") !== dot) markRecentFile(button, !dot);
    const line = button.parentElement;
    let badge = line.querySelector(".tree-git");
    if (!code) {
      if (badge === document.activeElement) button.focus({preventScroll:true});
      badge?.remove();
      return;
    }
    if (!badge) {
      badge = document.createElement("button");
      badge.className = "tree-git icon-only";
      badge.onclick = () => compare(path, line, badge);
      button.after(badge);
    }
    badge.dataset.status = changes[0].status;
    badge.textContent = code;
    describeButton(badge, () => gitDescription(path, changes));
  }
  function setGitStatus(state) {
    const previous = gitStatus;
    gitStatus = state;
    gitError.hidden = state.kind !== "failed";
    for (const [path, button] of rows) {
      if (button.hasAttribute("aria-expanded")) continue;
      if (state.paths.has(path) || previous?.paths.has(path) ||
          button.hasAttribute("data-recent") || recent.entries.has(path)) decorateFile(button);
    }
  }
  let marked = new Set();
  function renderRecent(changes) {
    renderList(changes);
    const next = new Set(recent.entries.keys());
    if (gitStatus?.kind === "none") {
      for (const path of new Set([...marked, ...next])) {
        const button = rows.get(path);
        if (button && !button.hasAttribute("aria-expanded")) decorateFile(button);
      }
    }
    marked = next;
  }
  let fileMenu;
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  status.hidden = true;

  let revealRevision = 0;
  const interrupt = () => { revealRevision++; };
  function collapse() {
    interrupt();
    if (selected?.includes("/")) mark(selected.split("/")[0]);
    for (const button of rows.values()) {
      if (button.getAttribute("aria-expanded") === "true") {
        button.setAttribute("aria-expanded", "false");
        button.nextElementSibling.hidden = true;
      }
    }
  }
  async function reveal(path, focus = false) {
    const revision = ++revealRevision;
    if (!focus && path && path !== lastRevealed) {
      lastRevealed = path;
      mark(path);
    }
    const current = () => revision === revealRevision && !root.hidden && !top.disposed;
    if (!path) {
      if (focus) { root.scrollTop = 0; tree.focus({preventScroll:true}); }
      return;
    }
    const entry = await navigateTree(top, path, current,
      folder => folder.pending ?? (folder.stale ? load(folder) : true),
      (_, {folder,button}) => {
        folder.parent.hidden = false;
        button.setAttribute("aria-expanded", "true");
      });
    if (!entry || !current()) return;
    if (focus) entry.button.focus({preventScroll:true});
    const box = root.getBoundingClientRect(), row = entry.button.getBoundingClientRect();
    if (row.top < box.top) root.scrollTop += row.top - box.top;
    else if (row.bottom > box.bottom) root.scrollTop += row.bottom - box.bottom;
  }

  function mark(path) {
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
      if (!error && path) notice.oncontextmenu = event => menuEvent(event, rows.get(path), path);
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
          for (const item of [node.line ?? node.button, node.folder?.parent].filter(Boolean)) {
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

  let editing;
  let transfer;
  function editName(parent, label, initial, directory, commit, before) {
    if (editing?.busy) return;
    editing?.cancel();
    const box = document.createElement("div");
    const input = document.createElement("input");
    const error = document.createElement("p");
    input.className = "tree-name";
    input.spellcheck = false;
    input.value = initial;
    bindMessage(input, label, {}, "aria-label");
    error.className = "tree-name-error";
    error.setAttribute("role", "alert");
    error.hidden = true;
    box.append(input, error);
    parent.insertBefore(box, before ?? parent.firstChild);
    function finish() {
      box.remove();
      if (editing === request) editing = undefined;
    }
    const request = editing = { cancel() { if (!request.busy) finish(); } };
    input.onkeydown = async event => {
      event.stopPropagation();
      if (event.isComposing || event.keyCode === 229 || request.busy) return;
      if (event.key === "Escape") {
        event.preventDefault();
        finish();
        (before ?? rows.get(selected) ?? tree).focus();
        return;
      }
      if (event.key !== "Enter") return;
      event.preventDefault();
      if (!actions.active() || (initial && input.value === initial)) return finish();
      request.busy = input.readOnly = true;
      try {
        await commit(input.value);
        finish();
      } catch (detail) {
        request.busy = input.readOnly = false;
        bindText(error, () => renderMessage(detail));
        error.hidden = false;
        if (actions.active()) input.focus();
      }
    };
    input.focus();
    const dot = initial.lastIndexOf(".");
    input.setSelectionRange(0, !directory && dot > 0 ? dot : initial.length);
    input.scrollIntoView({ block: "nearest" });
  }

  async function destination(dir) {
    const button = rows.get(dir);
    if (button?.getAttribute("aria-expanded") === "false") button.click();
    const folder = visibleFolder(dir);
    if (folder?.pending) await folder.pending;
    if (!folder || folder.disposed || !actions.active()) throw { key: "tree.changed" };
    return folder.parent;
  }

  async function revealResult(path, folders) {
    actions.changed();
    await changed(folders);
    if (!actions.active()) return;
    mark(path);
    rows.get(path)?.scrollIntoView({ block: "nearest" });
    rows.get(path)?.focus();
  }

  function fileCommands(button, path, directory) {
    editing?.cancel();
    const revision = ++commandRevision;
    const context = menuContext(id, path, directory);
    const valid = () => revision === commandRevision && !top.disposed &&
      currentContext(context, actions.selectedId(), actions.active(), button, rows);
    const snapshot = invoke("tree_target", { id, path, directory }).then(
      target => ({ target }), error => ({ error }));
    async function execute(run) {
      status.hidden = true;
      try {
        const { target, error } = await snapshot;
        if (!valid()) return;
        if (error) throw error;
        await run(target);
      } catch (detail) {
        if (top.disposed || revision !== commandRevision) return;
        reportCommandError(path, detail);
      }
    }
    function create(isDir) {
      return execute(async target => {
        const parent = await destination(context.dir);
        if (!valid()) return;
        editName(parent, isDir ? "tree.folder" : "tree.file", "", isDir, async name => {
          if (!valid()) throw { key: "tree.changed" };
          const result = await invoke("tree_create", { target, name, directory: isDir });
          await revealResult(result, [context.dir]);
          if (!isDir && actions.active()) open(result);
        });
      });
    }
    return { context, execute, create };
  }

  function reportCommandError(path, detail) {
    bindMessage(status, "tree.error", { path: path || ".", detail });
    status.hidden = false;
    status.scrollIntoView({ block: "nearest" });
  }

  function create(isDir) {
    if (!actions.active() || editing?.busy) return;
    const button = selected ? rows.get(selected) : tree;
    if (!button?.getClientRects().length) return reportCommandError(selected, { key: "tree.changed" });
    const directory = !selected || button.hasAttribute("aria-expanded");
    return fileCommands(button, selected || "", directory).create(isDir);
  }

  function showFileMenu(button, path, directory, event) {
    if (!actions.active() || editing?.busy) return;
    const commands = fileCommands(button, path, directory);
    const { context } = commands;
    const menu = createActionMenu(() => t("editor.workspace_files"), {
      contextTarget: button, dismissOnOutsidePointerDown: true,
    });
    function entry(key, run) {
      const action = document.createElement("button");
      bindMessage(action, key);
      action.onclick = run;
      return action;
    }
    const command = (key, run) => entry(key, () => commands.execute(run));
    const createEntry = (key, isDir) => entry(key, () => commands.create(isDir));
    if (!directory && hasTextPreview(path)) {
      const openAs = mode => () => actions.openSelected(path,
        () => selected === path && rows.get(path) === button, mode);
      addActionGroup(menu.popover, null, command("tree.view", openAs("preview")),
        command("tree.edit_text", openAs("source")));
    }
    addActionGroup(menu.popover, null, createEntry("tree.file", false), createEntry("tree.folder", true));
    const location = action => target => invoke("tree_location", { target, action });
    addActionGroup(menu.popover, null, command("editor.reveal_file", location("reveal")),
      command("tree.terminal", actions.terminal));
    addActionGroup(menu.popover, null, command("tree.absolute", location("absolute")),
      command("tree.relative", location("relative")));
    const source = transfer;
    const original = source?.target.path;
    const sourceParent = original?.split("/").slice(0, -1).join("/");
    const paste = command("tree.paste", async target => {
      const parent = await destination(context.dir);
      const initial = original.split("/").at(-1);
      async function pasteAs(name) {
        if (source !== transfer) throw { key: "tree.changed" };
        const result = source.cut
          ? await actions.move(source.target, target, name)
          : await actions.copy(source.target, target, name);
        if (source.cut && source === transfer) transfer = undefined;
        await revealResult(result, [sourceParent, context.dir]);
      }
      if (sourceParent === context.dir) {
        editName(parent, "tree.copy_name", initial, source.target.directory, pasteAs);
      } else await pasteAs(initial);
    });
    paste.disabled = !source || (source.cut && sourceParent === context.dir) ||
      context.dir === original || context.dir.startsWith(original + "/");
    const selectSource = cut => target => { transfer = { target, cut }; };
    const transferCommands = path ? [command("tree.cut", selectSource(true)), command("tree.copy", selectSource(false))] : [];
    addActionGroup(menu.popover, null, ...transferCommands, paste);
    if (path) {
      const rename = command("tree.rename", target => {
        const initial = path.split("/").at(-1);
        editName(button.parentElement, "tree.rename", initial, directory, async name => {
          const result = await actions.move(target, null, name);
          await revealResult(result, [path.split("/").slice(0, -1).join("/")]);
        }, button);
      });
      addActionGroup(menu.popover, null, rename);
      const trash = command("tree.trash", async target => {
        if (!await actions.trash(target)) return;
        if (transfer?.target.path === path || transfer?.target.path.startsWith(path + "/")) transfer = undefined;
        actions.changed();
        await changed([path.split("/").slice(0, -1).join("/")]);
      });
      trash.className = "menu-danger";
      addActionGroup(menu.popover, null, trash);
    }
    menu.popover.onkeydown = event => {
      if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key) || event.isComposing) return;
      event.preventDefault();
      const entries = [...menu.popover.querySelectorAll("button:enabled")];
      const offset = event.key === "ArrowUp" ? -1 : 1;
      const index = event.key === "Home" ? 0 : event.key === "End" ? entries.length - 1
        : (entries.indexOf(document.activeElement) + offset + entries.length) % entries.length;
      entries[index].focus();
      entries[index].scrollIntoView({ block: "nearest" });
    };
    document.body.append(menu.container);
    menu.popover.addEventListener("toggle", event => {
      if (event.newState !== "closed") return;
      menu.container.remove();
      if (fileMenu === menu) fileMenu = undefined;
    });
    fileMenu = menu;
    menu.open(event);
  }

  function menuEvent(event, button, path = "", directory = true) {
    if (event.isComposing || (event.type === "keydown" && event.key !== "ContextMenu" &&
        !(event.shiftKey && event.key === "F10"))) return;
    event.preventDefault();
    event.stopPropagation();
    showFileMenu(button, path, directory, event);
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
    button.onfocus = () => mark(entry.path);
    if (selected === entry.path) mark(selected);
    button.oncontextmenu = button.onkeydown = event => menuEvent(event, button, entry.path, entry.directory);
    if (!entry.directory) {
      const line = document.createElement("div");
      line.className = "tree-file";
      line.append(button);
      decorateFile(button);
      actions.bindFile?.(button, entry.path);
      button.onclick = () => {
        mark(entry.path);
        actions.openSelected(entry.path, () => selected === entry.path && rows.get(entry.path) === button);
      };
      return { button, line };
    }
    const group = document.createElement("div");
    group.className = "tree-group";
    group.style.setProperty("--tree-depth", depth + 1);
    group.hidden = true;
    const folder = branch(group, entry.path, depth + 1);
    button.setAttribute("aria-expanded", "false");
    button.onclick = () => {
      interrupt();
      button.focus({ preventScroll: true });
      mark(entry.path);
      group.hidden = !group.hidden;
      button.setAttribute("aria-expanded", String(!group.hidden));
      if (!group.hidden) void refreshVisible(folder, false);
    };
    return { button, folder };
  }

  function remove(node) {
    if (fileMenu?.trigger === node.button) fileMenu.popover.hidePopover();
    rows.delete(node.button.dataset.path);
    (node.line ?? node.button).remove();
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
  tree.tabIndex = 0;
  root.onclick = event => {
    if (event.target === root || event.target === tree) mark(undefined);
  };
  root.oncontextmenu = event => {
    if (event.target === root || (tree.contains(event.target) && !event.target.closest("input,button"))) {
      menuEvent(event, tree);
    }
  };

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
    if (current === tree) menuEvent(event, tree);
    const visible = Array.from(tree.querySelectorAll(".tree-row, .tree-retry")).filter(row => row.clientHeight);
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
        else next = current.closest(".tree-group")?.previousElementSibling;
        break;
      case "Home": next = visible[0]; break;
      case "End": next = visible.at(-1); break;
      default: return;
    }
    event.preventDefault();
    next?.focus();
  };
  void load(top);
  return { mark, reveal, collapse, interrupt, refresh, changed, renderRecent, setGitStatus, create,
    cancelEdit() { commandRevision++; editing?.cancel(); },
    rootMenu: event => menuEvent(event, event.currentTarget),
    dispose() {
      fileMenu?.popover.hidePopover();
      disposeBranch(top);
    },
  };
}
