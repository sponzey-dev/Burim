import { activateOnEnter, decorateButton, fileTool } from "./controls.js";
import { agentBuckets, agentChoice } from "./agent-state.js";
import { completedReview, renderReviewButton } from "./work-review.js";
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
        const review = kind === "done" ? completedReview(workspace, item) : undefined;
        const since = item.agentStatus.waitSince;
        entries.push({workspace, item, name, agent, kind, status, review, since, valid:agentChoice(item, kind)});
      }
    }
  }
  blocked.sort((a,b) => (a.since ?? Infinity) - (b.since ?? Infinity));
  return {total, matches: blocked.concat(done)};
}

export function pendingIndex(entries, previous) {
  if (!previous?.valid(previous.workspace.items)) return -1;
  return entries.findIndex(entry => entry.workspace === previous.workspace &&
    entry.item === previous.item && entry.kind === previous.kind && entry.review?.key === previous.review?.key);
}

export function bindWorkspaceSwitch(trigger, dialog, ordered, allowed, select) {
  const input = dialog.querySelector("input");
  const list = dialog.querySelector("ul");
  const status = dialog.querySelector("[role=status]");
  const close = decorateButton(dialog.querySelector("header button"), "close", () => t("ui.cancel"));
  const [projects, conversations] = dialog.querySelectorAll(".workspace-modes button");
  let origin, composing, compositionQuery, index, matches, pending, total;
  let elapsedTimer;

  function updateElapsed() {
    clearTimeout(elapsedTimer);
    if (!dialog.open || !pending || document.hidden) return;
    const now = performance.now();
    let delay = Infinity;
    for (const [i, entry] of matches.entries()) {
      if (entry.kind !== "blocked" || entry.since == null) continue;
      const elapsed = Math.max(0, now - entry.since);
      const minutes = Math.floor(elapsed / 60000);
      const badge = list.children[i].querySelector(".conversation-state");
      const duration = minutes ? t("workspace_search.wait_minutes", {minutes}) : t("workspace_search.wait_now");
      const label = t("ui.agent_" + entry.status) + " · " + duration;
      if (badge.textContent !== label) badge.textContent = label;
      delay = Math.min(delay, 60000 - elapsed % 60000);
    }
    if (Number.isFinite(delay)) elapsedTimer = setTimeout(updateElapsed, Math.ceil(delay));
  }
  document.addEventListener("visibilitychange", updateElapsed);

  function cancel() {
    if (composing) return;
    dialog.close();
    if (origin?.isConnected) origin.focus({preventScroll:true});
  }
  function choose(entry, review = false) {
    if (!dialog.open || composing || !entry || !matches.includes(entry)) return;
    if (pending) {
      const {workspace, item} = entry;
      if (!ordered().includes(workspace) || !entry.valid(workspace.items)) return refresh();
      const current = entry.kind === "done" ? completedReview(workspace, item) : undefined;
      if (current?.key !== entry.review?.key || (review && current?.state === "loading")) return refresh();
      dialog.close();
      if (review) return workspace.review.openCompleted(item, entry.review.key);
      return select(workspace, item);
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
            old.review?.key === next.review?.key && old.review?.state === next.review?.state &&
            old.review?.count === next.review?.count &&
            old.name === next.name && old.agent === next.agent && old.valid(old.workspace.items);
        })) return;
    const focused = list.contains(document.activeElement);
    const reviewing = focused && document.activeElement.classList.contains("agent-review");
    ({matches, total} = result);
    list.replaceChildren();
    for (const [i, entry] of matches.entries()) {
      const row = document.createElement("li");
      const open = document.createElement("button");
      const badge = document.createElement("span");
      badge.className = "conversation-state " + entry.kind;
      badge.textContent = t("ui.agent_" + entry.status);
      if (entry.kind === "blocked") badge.title = t("workspace_search.wait_basis");
      const details = document.createElement("small");
      details.textContent = entry.workspace.path + " · " + entry.agent + " · " + t("ui.terminal") + " " + entry.item.number;
      open.append(badge, entry.workspace.name + " · " + entry.name, details);
      open.onclick = () => choose(entry);
      open.onkeydown = activateOnEnter;
      open.onfocus = () => highlight(i);
      row.append(open);
      if (entry.review) {
        const inspect = document.createElement("button");
        renderReviewButton(inspect, entry.review, [entry.name, details.textContent].join(" · "));
        inspect.onclick = () => choose(entry, true);
        inspect.onfocus = open.onfocus;
        row.append(inspect);
      }
      list.append(row);
    }
    updateElapsed();
    highlight(live ? pendingIndex(matches, previous) : 0);
    if (focused) {
      const row = list.children[index];
      const target = reviewing ? row?.querySelector(".agent-review:enabled") : row?.firstChild;
      if (reviewing && !target) highlight(-1);
      (target ?? input).focus({preventScroll:true});
    }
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
    clearTimeout(elapsedTimer);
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
    clearTimeout(elapsedTimer);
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
