import { activateOnEnter, decorateButton, fileTool } from "./controls.js";
import { agentBuckets, agentChoice } from "./agent-state.js";
import { t } from "./i18n.js";

const searchKey = text => text.normalize("NFC").toLowerCase();

export function matchWorkspaces(workspaces, input) {
  const query = searchKey(input.trim());
  return workspaces.filter(w => !query || searchKey(w.name).includes(query) || searchKey(w.path).includes(query))
    .sort((a,b) => Number(!!b.searchPinned) - Number(!!a.searchPinned) ||
      (b.lastVisit ?? 0) - (a.lastVisit ?? 0));
}

export function pendingConversations(workspaces, input) {
  const query = searchKey(input.trim());
  const blocked = [], done = [];
  let total = 0;
  for (const workspace of workspaces) {
    const groups = agentBuckets(workspace.items);
    for (const kind of ["blocked", "done"]) {
      total += groups[kind].length;
      for (const item of groups[kind]) {
        const name = item.name();
        const agent = item.agent.name;
        if (query && ![workspace.name, workspace.path, name, agent].some(s => searchKey(s).includes(query))) continue;
        const status = kind === "done" ? "unread" : item.agentStatus.reason ?? "blocked";
        const entries = kind === "done" ? done : blocked;
        entries.push({workspace, item, name, agent, kind, status, valid:agentChoice(item, kind)});
      }
    }
  }
  return {total, matches: blocked.concat(done)};
}

export function pendingIndex(entries, previous) {
  if (!previous?.valid(previous.workspace.items)) return -1;
  return entries.findIndex(entry => entry.workspace === previous.workspace &&
    entry.item === previous.item && entry.kind === previous.kind);
}

export function bindWorkspaceSwitch(trigger, dialog, ordered, allowed, select) {
  const input = dialog.querySelector("input");
  const list = dialog.querySelector("ul");
  const status = dialog.querySelector("[role=status]");
  const close = decorateButton(dialog.querySelector("header button"), "close", () => t("ui.cancel"));
  const [projects, conversations] = dialog.querySelectorAll(".workspace-modes button");
  let origin, composing, compositionQuery, index, matches, pending, total;

  function cancel() {
    if (composing) return;
    dialog.close();
    if (origin?.isConnected) origin.focus({preventScroll:true});
  }
  function choose(entry) {
    if (!dialog.open || composing || !entry || !matches.includes(entry)) return;
    if (pending) {
      if (!ordered().includes(entry.workspace) || !entry.valid(entry.workspace.items)) return refresh();
      dialog.close();
      return select(entry.workspace, entry.item);
    }
    if (!ordered().includes(entry)) return cancel();
    dialog.close();
    select(entry);
  }
  function highlight(next) {
    list.children[index]?.removeAttribute("data-selected");
    index = next;
    const row = list.children[index];
    if (row) {
      row.setAttribute("data-selected", "");
      row.scrollIntoView({block:"nearest"});
      status.textContent = pending ? row.firstChild.innerText : matches[index].path;
    } else if (!pending) status.textContent = t("workspace_search.empty");
    else if (!total) status.textContent = t("workspace_search.no_pending");
    else if (!matches.length) status.textContent = t("workspace_search.no_match");
    else status.textContent = t("workspace_search.changed");
    status.classList.toggle("visually-hidden", Boolean(row));
  }

  function renderPending(live = false, force = false) {
    const result = pendingConversations(ordered(), input.value);
    const previous = live && matches[index];
    // Agent polls often leave the entire list unchanged. Keep focused buttons and clicks intact.
    if (live && !force && result.total === total && matches.length === result.matches.length &&
        matches.every((old, i) => {
          const next = result.matches[i];
          return old.workspace === next.workspace && old.item === next.item &&
            old.name === next.name && old.agent === next.agent && old.valid(old.workspace.items);
        })) return;
    const focused = list.contains(document.activeElement);
    ({matches, total} = result);
    list.replaceChildren();
    for (const [i, entry] of matches.entries()) {
      const row = document.createElement("li");
      const open = document.createElement("button");
      const badge = document.createElement("span");
      badge.className = "conversation-state " + entry.kind;
      badge.textContent = t("ui.agent_" + entry.status);
      const details = document.createElement("small");
      details.textContent = entry.workspace.path + " · " + entry.agent + " · " + t("ui.terminal") + " " + entry.item.number;
      open.append(badge, entry.workspace.name + " · " + entry.name, details);
      open.onclick = () => choose(entry);
      open.onkeydown = activateOnEnter;
      open.onfocus = () => highlight(i);
      row.append(open);
      list.append(row);
    }
    highlight(live ? pendingIndex(matches, previous) : 0);
    if (focused) (list.children[index]?.firstChild ?? input).focus({preventScroll:true});
  }

  function refresh() {
    if (dialog.open && pending && !composing) renderPending(true);
  }

  function render(keep) {
    if (pending) return renderPending();
    matches = matchWorkspaces(ordered(), input.value);
    list.replaceChildren();
    for (const workspace of matches) {
      const row = document.createElement("li");
      const open = document.createElement("button");
      const path = document.createElement("small");
      path.textContent = workspace.path;
      open.append(workspace.name, path);
      open.onclick = () => choose(workspace);
      open.onkeydown = activateOnEnter;
      const pin = document.createElement("button");
      fileTool(pin, "pin", () => t(workspace.searchPinned ? "workspace_search.unpin" : "workspace_search.pin",
        {path:workspace.path}));
      pin.setAttribute("aria-pressed", String(Boolean(workspace.searchPinned)));
      pin.onkeydown = activateOnEnter;
      pin.onclick = () => {
        if (!dialog.open || !ordered().includes(workspace)) return cancel();
        const keyboard = document.activeElement === pin;
        workspace.searchPinned = !workspace.searchPinned;
        render(workspace);
        (keyboard ? list.children[index].lastChild : input).focus({preventScroll:true});
      };
      row.append(open, pin);
      list.append(row);
    }
    highlight(keep ? matches.indexOf(keep) : 0);
  }

  function setMode(showPending) {
    pending = showPending;
    projects.setAttribute("aria-pressed", String(!pending));
    conversations.setAttribute("aria-pressed", String(pending));
    const key = pending ? "workspace_search.pending_query" : "workspace_search.query";
    input.dataset.i18nAria = input.dataset.i18nPlaceholder = key;
    input.placeholder = t(key);
    input.setAttribute("aria-label", input.placeholder);
    render();
    input.focus();
  }
  projects.onkeydown = conversations.onkeydown = activateOnEnter;
  projects.onclick = () => setMode(false);
  conversations.onclick = () => setMode(true);
  document.addEventListener("burim-language-changed", () => {
    if (dialog.open && pending) renderPending(true, true);
  });
  input.addEventListener("compositionstart", () => {
    composing = true;
    compositionQuery = input.value;
  });
  input.addEventListener("compositionend", () => {
    composing = false;
    if (!dialog.open) return;
    if (pending && input.value === compositionQuery) refresh();
    else render();
  });
  input.oninput = event => {
    if (!composing && !event.isComposing) render();
  };
  input.onkeydown = event => {
    if (composing || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) choose(matches[index]);
    } else if (matches.length && ["ArrowDown","ArrowUp"].includes(event.key)) {
      event.preventDefault();
      const down = event.key === "ArrowDown";
      highlight(index < 0 ? (down ? 0 : matches.length - 1) :
        (index + (down ? 1 : -1) + matches.length) % matches.length);
    }
  };
  dialog.oncancel = event => {
    event.preventDefault();
    cancel();
  };
  dialog.onclose = () => {
    if (dialog.open) return;
    list.replaceChildren();
    origin = matches = undefined;
  };
  close.onclick = cancel;
  fileTool(trigger, "search", () => t("workspace_search.title"));
  trigger.onmousedown = event => event.preventDefault();
  trigger.onkeydown = activateOnEnter;
  trigger.onclick = () => {
    if (!allowed()) return;
    origin = document.activeElement;
    composing = false;
    input.value = "";
    dialog.showModal();
    setMode(false);
  };
  return {refresh};
}
