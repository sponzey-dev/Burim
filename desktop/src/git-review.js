import { bindMessage, t } from "./i18n.js";

export function sameChange(a, b) {
  return a?.path === b.path && a.staged === b.staged;
}

export function changesForPath(entries, path) {
  return entries.filter(entry => entry.path === path || entry.previous === path);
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

function diffTab(project) {
  const panel = node("section");
  panel.className = "git-panel";
  const heading = node("div");
  heading.className = "git-heading";
  const note = node("p");
  note.setAttribute("role", "status");
  const body = node("div");
  body.className = "git-lines";
  body.tabIndex = 0;
  panel.append(heading, note, body);
  const tab = {
    kind: "git", panel, heading, note, body, project,
    name: () => t("git.tab", { name: tab.key.path.split("/").at(-1) }),
    focus: () => body.focus({ preventScroll: true }),
  };
  return tab;
}

function paintDiff(tab, result, jump) {
  const { body, note, heading, key } = tab;
  const entry = result?.entries?.find(e => sameChange(key, e));
  const comparison = result?.comparison;
  const data = comparison?.Ok;
  const caption = entry?.status === "untracked" ? "newBase" : key.staged ? "indexBase" : "diskBase";
  const location = node("div");
  const project = node("small", tab.project);
  project.title = tab.project;
  location.append(project, node("strong", fileLabel(entry ?? key)));
  heading.replaceChildren(location, message(caption, "span"));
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
  if (data && previous && data.base === previous.base && data.lines.length === previous.lines.length &&
      data.lines.every((line, i) => {
        const old = previous.lines[i];
        return line.old === old.old && line.new === old.new && line.text === old.text && line.ending === old.ending;
      })) return;
  const top = body.scrollTop, left = body.scrollLeft;
  const fragment = document.createDocumentFragment();
  let lastOld = 0, lastNew = 0;
  for (const line of data?.lines ?? []) {
    if ((line.new && line.new > lastNew + 1) || (line.old && line.old > lastOld + 1)) {
      const gap = node("div", "⋯");
      gap.className = "git-gap";
      fragment.append(gap);
    }
    if (line.new) lastNew = line.new;
    if (line.old) lastOld = line.old;
    const action = line.new && data.base;
    const row = node(action ? "button" : "div");
    row.className = "git-line " + (!line.new ? "removed" : !line.old ? "added" : "");
    row.append(node("span", line.old ?? ""), node("span", line.new ?? ""),
      node("b", !line.new ? "−" : !line.old ? "+" : " "), node("span", line.text));
    if (line.ending === "none") row.append(message("noNewline", "small"));
    else if (line.ending === "CRLF") row.append(node("small", "CRLF"));
    if (action) {
      bindMessage(row, "git.jump", { number: line.new }, "title");
      row.onclick = () => jump({ ...key, number: line.new, base: data.base, text: line.text });
    }
    fragment.append(row);
  }
  body.replaceChildren(fragment);
  body.scrollTop = top;
  body.scrollLeft = left;
}

export function setupGitReview({ toggle, list, tree, invoke, current, showTab, openLine }) {
  let owner;
  let timer;
  let recentNote;
  const tabFor = w => w?.items.find(item => item.kind === "git");
  const visible = () => !list.hidden || Boolean(tabFor(owner));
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
  function choose(entry) {
    if (owner !== current()) return;
    const tab = tabFor(owner) ?? diffTab(owner.path);
    tab.key = { path: entry.path, staged: entry.staged };
    tab.heading.textContent = fileLabel(entry);
    tab.display = undefined;
    tab.body.replaceChildren();
    bindMessage(tab.note, "git.loading");
    showTab(owner, tab);
    refresh();
  }
  const lookup = reviewQueue(
    ({ workspace }) => invoke("git_review", { id: workspace.id, selected: null, probe: false }),
    ({ workspace, path, note, tab }, result) => {
      const active = () => owner === workspace && current() === workspace &&
        recentNote === note && note.getClientRects().length && !document.hidden;
      if (!active() || workspace.active !== tab) return note.remove();
      const matches = changesForPath(result?.entries ?? [], path);
      function openMatch(entry) {
        if (!active()) return;
        note.remove();
        recentNote = undefined;
        choose(entry);
      }
      if (!matches.length) {
        const key = !result ? "recent_files.no_repo" : result.failed ? "git.failed" : "recent_files.no_diff";
        bindMessage(note, key);
      } else if (matches.length === 1) openMatch(matches[0]);
      else {
        note.replaceChildren(...matches.map(entry => {
          const button = message(entry.staged ? "indexBase" : "diskBase", "button");
          button.title = fileLabel(entry);
          button.onclick = () => openMatch(entry);
          return button;
        }));
      }
    });
  function compare(workspace, path, row) {
    if (owner !== workspace || workspace !== current()) return;
    recentNote?.remove();
    const note = recentNote = node("div");
    note.className = "recent-comparison";
    note.setAttribute("role", "status");
    note.append(message("loading", "span"));
    row.append(note);
    lookup({ workspace, path, note, tab: workspace.active });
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
