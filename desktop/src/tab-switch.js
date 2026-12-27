// Recency is local to this window. A snapshot freezes order, not ownership.
export function tabSwitch(entries) {
  const recent = new Set();
  let order = [], candidate, origin;
  function cancel() {
    order = [];
    candidate = origin = undefined;
  }
  function visit(item) {
    recent.delete(item);
    recent.add(item);
  }
  function forget(item) {
    recent.delete(item);
    if (candidate?.item === item || origin === item) cancel();
    else order = order.filter(entry => entry.item !== item);
  }
  function step(current, direction) {
    if (!order.length) {
      const open = new Map(entries().map(entry => [entry.item, entry]));
      if (open.size < 2 && open.has(current)) return;
      origin = current;
      const items = new Set([current, ...Array.from(recent).reverse(), ...open.keys()]);
      order = Array.from(items, item => open.get(item)).filter(Boolean);
      candidate = open.get(current);
    }
    const index = candidate ? order.indexOf(candidate) : direction > 0 ? -1 : 0;
    if (order.length) candidate = order[(index + direction + order.length) % order.length];
    return candidate;
  }
  function finish(current) {
    const target = candidate;
    const same = current === origin;
    cancel();
    if (same && target && target.item !== current && entries().some(entry =>
      entry.workspace === target.workspace && entry.item === target.item)) return target;
  }
  return { visit, forget, step, finish, cancel, get order() { return order; }, get candidate() { return candidate; } };
}

export function tabDetails({workspace, item}, t) {
  const path = item.path ?? item.key?.path;
  let location = path ? workspace.path.replace(/\/$/, "") + "/" + path : workspace.path;
  let state = item.dirty?.() ? t("editor.modified") : "";
  if (item.kind === "terminal") {
    location += " · " + t("ui.terminal") + " " + item.number;
    if (item.agent && item.running() && item.agent.terminalId === item.terminalId()) {
      const status = item.agentStatus;
      const reason = status?.blocked ? status.reason ?? "blocked" : status?.state ?? "unknown";
      state = item.agent.name + " · " + t("ui.agent_" + reason);
    }
  }
  return { location, state };
}

export function renderSwitch(panel, history, t) {
  const list = panel.querySelector("ul");
  panel.hidden = !history.candidate;
  list.replaceChildren();
  if (panel.hidden) return;
  let active;
  for (const entry of history.order) {
    const row = document.createElement("li");
    const title = document.createElement("strong");
    const status = document.createElement("span");
    const path = document.createElement("small");
    const {location, state} = tabDetails(entry, t);
    title.textContent = entry.workspace.name + "  ·  " + entry.item.name();
    status.textContent = state;
    path.textContent = location;
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", String(entry === history.candidate));
    row.append(title, status, path);
    list.append(row);
    if (entry === history.candidate) active = row;
  }
  active.scrollIntoView({block:"nearest"});
  panel.querySelector("[role=status]").textContent =
    Array.from(active.children, child => child.textContent).filter(Boolean).join(", ");
}

// Capture ahead of xterm and the editor. Never shift DOM focus during preview.
export function bindSwitchKeys(host, allowed, step, commit, dismiss) {
  let held = false;
  function cancel() {
    if (!held) return;
    held = false;
    dismiss();
  }
  function consume(event) {
    event.preventDefault();
    event.stopImmediatePropagation();
  }
  host.addEventListener("keydown", event => {
    if (event.isComposing || event.keyCode === 229 || event.metaKey || event.altKey || !event.ctrlKey) {
      cancel();
      return;
    }
    if (!allowed()) return cancel();
    if (event.key === "Tab") {
      consume(event);
      held = true;
      step(event.shiftKey ? -1 : 1);
    } else if (held && event.key === "Escape") {
      consume(event);
      cancel();
    } else if (held && !["Shift", "Control"].includes(event.key)) {
      cancel();
    }
  }, true);
  host.addEventListener("keyup", event => {
    if (!held) return;
    if (event.key === "Tab") consume(event);
    if (event.key !== "Control" || event.ctrlKey) return;
    if (!allowed() || event.isComposing) return cancel();
    held = false;
    commit();
  }, true);
  for (const type of ["blur", "pointerdown", "compositionstart"]) {
    host.addEventListener(type, cancel, type !== "blur");
  }
  return cancel;
}
