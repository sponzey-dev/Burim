import { bindMessage, t } from "./i18n.js";
import { createGitDiff, lineTotals } from "./git-diff.js";
import { sideBySide } from "./work-review.js";

// The DOM keeps Git's removal-then-addition order. In split mode the two
// arrays use matching grid row numbers, including unpaired additions/deletions.
export function gitBlocks(lines) {
  const blocks = [];
  if (lines[0]?.old > 1 || lines[0]?.new > 1) blocks.push({gap:true});
  for (const pair of sideBySide(lines)) {
    if (pair.gap) blocks.push({gap:true});
    else if (!pair.changed) blocks.push({line:pair.before});
    else {
      if (pair.first) blocks.push({changed:true, before:[], after:[]});
      const block = blocks.at(-1);
      if (pair.before) block.before.push(pair.before);
      if (pair.after) block.after.push(pair.after);
    }
  }
  return blocks;
}

export function sameChange(a, b) {
  return a?.path === b.path && a.staged === b.staged;
}

export function fileNeighbors(entries, key) {
  const group = entries.filter(entry => entry.staged === key.staged);
  const index = group.findIndex(entry => sameChange(entry,key));
  if (index < 0) return [undefined,undefined];
  return [group[index - 1],group[index + 1]];
}

export function changesForPath(entries, path, {fromTree = false} = {}) {
  const direct = entries.filter(entry => entry.path === path);
  // Only a historical entry without a current counterpart can follow a rename.
  return direct.length || fromTree ? direct : entries.filter(entry => entry.previous === path);
}

// Only the current path owns a tree badge. A rename source can be a new file.
export function treeStatus(result) {
  const paths = new Map();
  if (!result || result.failed) return {kind: result ? "failed" : "none", paths};
  for (const entry of result.entries) {
    const changes = paths.get(entry.path) ?? [];
    if (entry.staged) changes.unshift(entry);
    else changes.push(entry);
    paths.set(entry.path, changes);
  }
  return {kind:"repo", paths};
}

export function lineRange(source, base, dirty, line) {
  if (!base || base !== line.base || dirty || !line.number) return null;
  let start = 0;
  for (let n = 1; n < line.number; n++) {
    start = source.indexOf("\n", start) + 1;
    if (!start) return null;
  }
  const newline = source.indexOf("\n", start);
  const end = newline < 0 ? source.length : newline;
  return source.slice(start, end) === line.text ? { start, end } : null;
}

// At most one status scan in flight. Keep the latest project and selection.
export function reviewQueue(read, paint) {
  let running = false;
  let pending;
  return async function request(next) {
    pending = next;
    if (running) return;
    running = true;
    try {
      while (pending) {
        const current = pending;
        pending = undefined;
        let result;
        try { result = await read(current); }
        catch { result = { failed: true }; }
        if (!pending) paint(current, result);
      }
    } finally {
      running = false;
    }
  };
}

function node(tag, text) {
  const el = document.createElement(tag);
  if (text !== undefined) el.textContent = text;
  return el;
}

function message(key, tag = "p", values) {
  const el = node(tag);
  bindMessage(el, "git." + key, values);
  return el;
}

function fileLabel(entry) {
  return entry.previous ? entry.previous + " → " + entry.path : entry.path;
}

function group(entry) {
  return entry.staged ? "staged" : "unstaged";
}

function paintList(list, entries, selected, choose) {
  const top = list.scrollTop;
  const focus = document.activeElement?.change;
  const fragment = document.createDocumentFragment();
  let restore;
  for (const staged of [true, false]) {
    const rows = entries.filter(e => e.staged === staged);
    if (!rows.length) continue;
    fragment.append(message(group(rows[0]), "h3", { count: rows.length }));
    for (const entry of rows) {
      const button = node("button");
      button.change = entry;
      button.dataset.status = entry.status;
      button.setAttribute("aria-current", String(sameChange(selected, entry)));
      button.append(message(entry.status, "small"), node("span", fileLabel(entry)));
      button.onclick = () => choose(entry);
      if (sameChange(focus, entry)) restore = button;
      fragment.append(button);
    }
  }
  if (!entries.length) fragment.append(message("clean"));
  list.replaceChildren(fragment);
  list.scrollTop = top;
  restore?.focus({ preventScroll: true });
}

function diffTab(project, navigate) {
  const panel = node("section");
  panel.className = "git-panel";
  const heading = node("div");
  heading.className = "git-heading";
  const note = node("p");
  note.setAttribute("role", "status");
  const body = node("div");
  body.className = "git-lines";
  body.tabIndex = 0;
  const view = createGitDiff(panel, body, direction => navigate(tab,direction));
  panel.append(heading, view.tools, note, body);
  const tab = {
    kind: "git", panel, heading, note, body, project, view, dispose: view.dispose,
    name: () => t("git.tab", { name: tab.key.path.split("/").at(-1) }),
    focus: () => body.focus({ preventScroll: true }),
  };
  return tab;
}

function paintDiff(tab, result, jump) {
  const { note, heading, key } = tab;
  const entry = result?.entries?.find(e => sameChange(key, e));
  tab.neighbors = fileNeighbors(result?.entries ?? [],key);
  tab.view.enableFiles(tab.neighbors);
  const comparison = result?.comparison;
  const data = comparison?.Ok;
  const caption = entry?.status === "untracked" ? "newBase" : key.staged ? "indexBase" : "diskBase";
  const location = node("div");
  const project = node("small", tab.project);
  project.title = tab.project;
  const path = node("strong", fileLabel(entry ?? key));
  path.title = path.textContent;
  location.append(project, path);
  heading.replaceChildren(location, message(caption, "span"));
  const totals = lineTotals(data);
  if (totals) {
    const stats = node("output");
    stats.className = "git-stats";
    bindMessage(stats, "git.totals", totals, "aria-label");
    stats.append(node("span", "+" + totals.added), node("span", "−" + totals.removed));
    heading.append(stats);
  }
  let notice = null;
  if (result?.failed) notice = "failed";
  else if (!entry) notice = "gone";
  else if (!data) notice = comparison?.Err ?? "unreadable";
  else if (!data.lines.length) notice = "same";
  else if (!data.base && entry.status !== "deleted") notice = "noMatch";
  bindMessage(note, notice ? "git." + notice : null);
  // Status events from unrelated paths must not disrupt a keyboard selection.
  const previous = tab.display;
  tab.display = data;
  const previousPath = tab.oldPath;
  tab.oldPath = entry?.previous;
  if (data && previous && tab.oldPath === previousPath &&
      data.sources?.[0] === previous.sources?.[0] && data.sources?.[1] === previous.sources?.[1] &&
      data.base === previous.base && data.lines.length === previous.lines.length &&
      data.lines.every((line, i) => {
        const old = previous.lines[i];
        return line.old === old.old && line.new === old.new && line.text === old.text && line.ending === old.ending;
      })) return;
  const openLine = data?.base ? line => jump({
    ...key, number: line.new, base: data.base, text: line.text,
  }) : null;
  tab.view.render(gitBlocks(data?.lines ?? []), openLine, data?.sources, entry);
}

export function setupGitReview({ toggle, list, tree, invoke, current, showTab, openLine }) {
  let owner;
  let timer;
  let recentNote;
  const tabFor = w => w?.items.find(item => item.kind === "git");
  const visible = () => !tree.hidden || !list.hidden || Boolean(tabFor(owner));
  function close() {
    if (list.hidden) return;
    toggle.setAttribute("aria-pressed", "false");
    list.replaceChildren();
    list.hidden = true;
    tree.hidden = false;
  }
  const request = reviewQueue(
    ({ workspace, key, probe }) => invoke("git_review", { id: workspace.id, selected: key, probe }),
    ({ workspace, tab, key, probe }, result) => {
      if (workspace !== current() || workspace !== owner || document.hidden) return;
      toggle.hidden = result === null;
      if (!result) close();
      // A successful probe has no entries, even in a dirty repository.
      if (!probe || !result || result.failed) workspace.explorer.setGitStatus(treeStatus(result));
      if (probe) return;
      if (!list.hidden) {
        if (result?.failed) list.replaceChildren(message("failed"));
        else paintList(list, result.entries, key, choose);
      }
      if (tab && tab === tabFor(workspace) && key === tab.key) {
        paintDiff(tab, result, async line => {
          const active = () => workspace === current() && workspace.active === tab &&
            tab.key === key && tabFor(workspace) === tab;
          if (active() && !await openLine(workspace, line, active) && active()) {
            bindMessage(tab.note, "git.noMatch");
          }
        });
      }
    });
  function refresh() {
    clearTimeout(timer);
    timer = undefined;
    const workspace = current();
    if (owner !== workspace) {
      recentNote?.remove();
      recentNote = undefined;
      close();
      toggle.hidden = true;
      owner = workspace;
    }
    if (!workspace || document.hidden) return;
    const tab = tabFor(workspace);
    request({ workspace, tab, key: tab?.key ?? null, probe: !visible() });
  }
  function navigate(tab, direction) {
    if (owner !== current() || tab !== tabFor(owner) || owner.active !== tab) return;
    const target = tab.neighbors[direction];
    if (target) choose(target);
  }
  function choose(entry) {
    if (!owner || owner !== current()) return;
    const tab = tabFor(owner) ?? diffTab(owner.path, navigate);
    tab.key = { path: entry.path, staged: entry.staged };
    tab.neighbors = [];
    tab.view.enableFiles(tab.neighbors);
    if (!list.hidden) {
      for (const button of list.querySelectorAll("button")) {
        const active = sameChange(button.change, entry);
        button.setAttribute("aria-current", String(active));
        if (active) button.scrollIntoView({block:"nearest"});
      }
    }
    tab.heading.textContent = fileLabel(entry);
    tab.display = undefined;
    tab.view.render([]);
    bindMessage(tab.note, "git.loading");
    showTab(owner, tab);
    refresh();
  }
  const lookup = reviewQueue(
    ({ workspace }) => invoke("git_review", { id: workspace.id, selected: null, probe: false }),
    ({ workspace, path, note, tab, trigger, fromTree, valid }, result) => {
      const active = () => owner === workspace && current() === workspace && workspace.active === tab &&
        recentNote === note && note.getClientRects().length && !document.hidden && (!valid || valid());
      if (!active()) return note.remove();
      const matches = changesForPath(result?.entries ?? [], path, {fromTree});
      function openMatch(entry) {
        if (!active()) return note.remove();
        note.remove();
        recentNote = undefined;
        choose(entry);
      }
      if (!matches.length) {
        const key = !result ? "recent_files.no_repo" : result.failed ? "git.failed" : "recent_files.no_diff";
        bindMessage(note, key);
        if (document.activeElement === trigger) note.focus();
      } else if (matches.length === 1) openMatch(matches[0]);
      else {
        note.replaceChildren(...matches.map(entry => {
          const button = message(entry.staged ? "indexBase" : "diskBase", "button");
          button.title = fileLabel(entry);
          button.onclick = () => openMatch(entry);
          return button;
        }));
        if (document.activeElement === trigger) note.children[0].focus();
      }
    });
  function compare(workspace, path, row, badge, valid) {
    if (owner !== workspace || workspace !== current() || (valid && !valid())) return;
    recentNote?.remove();
    const note = recentNote = node("div");
    note.className = "recent-comparison";
    note.setAttribute("role", "status");
    note.tabIndex = -1;
    const trigger = badge ?? row.querySelector(".recent-diff");
    note.onkeydown = event => {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      note.remove();
      if (recentNote === note) recentNote = undefined;
      const target = trigger?.getClientRects().length ? trigger : row.querySelector(".tree-row");
      target?.focus();
    };
    note.append(message("loading", "span"));
    row.append(note);
    // A work interval contains historical paths, just like Recent changes.
    lookup({ workspace, path, note, tab: workspace.active, trigger, fromTree: Boolean(badge && !valid), valid });
  }
  function open() {
    list.hidden = false;
    tree.hidden = true;
    toggle.setAttribute("aria-pressed", "true");
    list.replaceChildren(message("loading"));
    refresh();
  }
  function changed() {
    if (!visible() || timer) return;
    timer = setTimeout(() => { timer = undefined; refresh(); }, 180);
  }
  return { open, close, refresh, changed, compare };
}
