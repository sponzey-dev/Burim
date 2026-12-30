import { bindMessage } from "./i18n.js";

const minimumListHeight = 48;
const keyboardStep = 16;
const settingsKey = "burim.sidebar.layout.v1";

export function updateWorkspaceCount(heading, workspaces) {
  const count = workspaces.size;
  const badge = heading.lastElementChild;
  if (badge.textContent === String(count)) return;
  badge.textContent = String(count);
  bindMessage(heading, "ui.open_project_count", { count }, "aria-label");
}

export function mergedWeights(weights) {
  if (!Number.isFinite(weights?.agents) || weights.agents < 0) return weights;
  const { agents, workspaces, explorer } = weights;
  return { workspaces: (Number.isFinite(workspaces) && workspaces >= 0 ? workspaces : 1) + agents, explorer };
}

export function setupSidebar(container, layout, widthHandle) {
  let saved = {};
  try {
    const value = JSON.parse(localStorage.getItem(settingsKey));
    if (value && typeof value === "object" && !Array.isArray(value)) saved = value;
  } catch {
    // The splitters still work when preferences are unavailable.
  }
  function save(change) {
    Object.assign(saved, change);
    try {
      localStorage.setItem(settingsKey, JSON.stringify(saved));
    } catch {
      // Keep the live layout even if storage is unavailable.
    }
  }
  setupSidebarLayout(container, mergedWeights(saved.weights), weights => save({ weights }));
  setupSidebarWidth(layout, widthHandle, saved.width, width => save({ width }));
}

export function sidebarWidth(windowWidth, preferred = Math.min(226, windowWidth * 0.22)) {
  const min = 164;
  const max = Math.max(min, Math.min(Math.floor(windowWidth / 2), windowWidth - 320));
  return { min, max, current: Math.round(Math.max(min, Math.min(max, preferred))) };
}

export function setupSidebarWidth(layout, handle, initialWidth, save = () => {}) {
  let preferred = Number.isFinite(initialWidth) && initialWidth > 0 ? initialWidth : undefined;
  let drag;
  const width = () => sidebarWidth(layout.clientWidth, preferred);

  function render() {
    const { min, max, current } = width();
    layout.style.setProperty("--sidebar-width", `${current}px`);
    handle.setAttribute("aria-valuemin", min);
    handle.setAttribute("aria-valuemax", max);
    handle.setAttribute("aria-valuenow", current);
  }

  function adjust(target) {
    const next = sidebarWidth(layout.clientWidth, target).current;
    if (next === width().current) return false;
    preferred = next;
    render();
    return true;
  }

  function finish(cancel) {
    if (!drag) return;
    const { pointerId, original } = drag;
    drag = undefined;
    handle.removeAttribute("data-dragging");
    if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId);
    if (cancel) {
      preferred = original;
      render();
    } else if (preferred !== original) save(preferred);
  }

  handle.addEventListener("pointerdown", event => {
    if (!event.isPrimary || event.button !== 0 || drag) return;
    event.preventDefault();
    handle.setPointerCapture(event.pointerId);
    drag = { pointerId: event.pointerId, origin: event.clientX, width: width().current, original: preferred };
    handle.setAttribute("data-dragging", "");
  });
  handle.addEventListener("pointermove", event => {
    if (drag?.pointerId === event.pointerId) adjust(drag.width + event.clientX - drag.origin);
  });
  handle.addEventListener("pointerup", event => {
    if (drag?.pointerId === event.pointerId) finish(false);
  });
  for (const type of ["pointercancel", "lostpointercapture"]) {
    handle.addEventListener(type, event => {
      if (drag?.pointerId === event.pointerId) finish(true);
    });
  }
  handle.addEventListener("keydown", event => {
    if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey || drag) return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    if (adjust(width().current + (event.key === "ArrowLeft" ? -keyboardStep : keyboardStep))) save(preferred);
  });

  new ResizeObserver(render).observe(layout);
  render();
}

export function paneHeights(available, weights, minimums, headers = minimums.map(() => 0)) {
  const totalMinimum = minimums.reduce((sum, height) => sum + height, 0);
  const totalHeaders = headers.reduce((sum, height) => sum + height, 0);
  const totalWeight = weights.reduce((sum, weight) => sum + weight, 0);
  const extra = Math.max(0, available - totalMinimum);
  const listFraction = totalMinimum > totalHeaders
    ? Math.max(0, Math.min(1, (available - totalHeaders) / (totalMinimum - totalHeaders))) : 1;
  let used = 0;
  return weights.map((weight, index) => {
    const header = headers[index];
    const fraction = totalWeight ? weight / totalWeight : 1 / weights.length;
    const height = header + (minimums[index] - header) * listFraction + extra * fraction;
    const previous = Math.round(used);
    used += height;
    return Math.round(used) - previous;
  });
}

export function moveBoundary(heights, minimums, upper, delta) {
  const lower = upper + 1;
  const movement = Math.max(minimums[upper] - heights[upper],
    Math.min(heights[lower] - minimums[lower], delta));
  const next = [...heights];
  next[upper] += movement;
  next[lower] -= movement;
  return next;
}

export function setupSidebarLayout(container, weights, save = () => {}) {
  const panes = Array.from(container.querySelectorAll("[data-sidebar-pane]"), element => {
    const toggle = element.querySelector(":scope > [aria-expanded], :scope > .side-section-header > [aria-expanded]");
    const weight = weights?.[element.id];
    return {
      element, toggle,
      header: toggle?.parentElement === element ? toggle : toggle?.parentElement,
      handle: element.previousElementSibling,
      weight: Number.isFinite(weight) && weight >= 0 ? weight : Number(element.dataset.sidebarPane),
    };
  });
  let layout;
  let drag;
  const saveWeights = () => save(Object.fromEntries(panes.map(pane => [pane.element.id, pane.weight])));

  function render() {
    const visible = panes.filter(({ element }) => element.getClientRects().length);
    const open = visible.filter(({ toggle }) => toggle?.getAttribute("aria-expanded") !== "false");
    const boundaries = new Set(open.slice(1).map(({ handle }) => handle));
    for (const pane of panes) {
      if (pane.handle) pane.handle.hidden = !boundaries.has(pane.handle);
    }

    const fixedHeight = visible.filter(pane => !open.includes(pane))
      .reduce((sum, pane) => sum + pane.element.offsetHeight, 0);
    const dividerHeight = [...boundaries].reduce((sum, handle) => sum + handle.offsetHeight, 0);
    const headers = open.map(({ header }) => (header ? header.offsetHeight + 1 : 0));
    const minimums = headers.map(height => height + minimumListHeight);
    // If the panes cannot fit, scroll the sidebar rather than clipping a section.
    const room = container.clientHeight - fixedHeight - dividerHeight;
    const available = Math.max(room, minimums.reduce((sum, minimum) => sum + minimum, 0));
    container.toggleAttribute("data-overflow", available > room);
    if (drag && (drag.available !== available || drag.open.length !== open.length ||
        drag.open.some((pane, index) => pane !== open[index]))) {
      finishDrag(true);
      return;
    }
    const heights = paneHeights(available, open.map(({ weight }) => weight), minimums);
    layout = { open, available, minimums, heights };

    open.forEach((pane, index) => {
      pane.element.style.setProperty("--pane-height", `${heights[index]}px`);
      if (index === 0) return;
      const preceding = open[index - 1].element;
      const handle = pane.handle;
      const label = preceding.dataset.resizeLabel;
      if (handle.dataset.label !== label) {
        bindMessage(handle, label, undefined, "aria-label");
        handle.dataset.label = label;
      }
      handle.setAttribute("aria-controls", preceding.id);
      handle.setAttribute("aria-valuemin", minimums[index - 1]);
      handle.setAttribute("aria-valuemax", heights[index - 1] + heights[index] - minimums[index]);
      handle.setAttribute("aria-valuenow", heights[index - 1]);
    });
  }

  function adjust(start, upper, delta) {
    if (upper < 0 || start.open.length < 2) return false;
    const next = moveBoundary(start.heights, start.minimums, upper, delta);
    if (next[upper] === start.heights[upper] && (!drag || !drag.moved)) return false;
    const totalExtra = next.reduce((sum, height, index) => sum + height - start.minimums[index], 0);
    if (totalExtra <= 0) return false;
    if (drag) drag.moved = true;
    const totalWeight = start.open.reduce((sum, pane) => sum + pane.weight, 0) || start.open.length;
    start.open.forEach((pane, index) => {
      pane.weight = totalWeight * (next[index] - start.minimums[index]) / totalExtra;
    });
    render();
    return true;
  }

  function finishDrag(cancel = false) {
    if (!drag) return;
    const { handle, pointerId, open, weights, moved } = drag;
    drag = undefined;
    if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId);
    if (cancel) {
      open.forEach((pane, index) => { pane.weight = weights[index]; });
      render();
    } else if (moved) saveWeights();
  }

  for (const pane of panes) {
    const handle = pane.handle;
    if (!handle) continue;
    handle.addEventListener("pointerdown", event => {
      if (!event.isPrimary || event.button !== 0 || drag) return;
      render();
      if (!layout.open.includes(pane) || handle.hidden) return;
      event.preventDefault();
      event.stopPropagation();
      handle.setPointerCapture(event.pointerId);
      drag = {
        ...layout, handle, pointerId: event.pointerId, origin: event.clientY,
        upper: layout.open.indexOf(pane) - 1, weights: layout.open.map(item => item.weight),
        moved: false,
      };
    });
    handle.addEventListener("pointermove", event => {
      if (drag?.pointerId === event.pointerId) {
        adjust(drag, drag.upper, Math.round(event.clientY - drag.origin));
      }
    });
    handle.addEventListener("pointerup", event => {
      if (drag?.pointerId === event.pointerId) finishDrag();
    });
    handle.addEventListener("lostpointercapture", event => {
      if (drag?.pointerId === event.pointerId) finishDrag(true);
    });
    handle.addEventListener("pointercancel", event => {
      if (drag?.pointerId === event.pointerId) finishDrag(true);
    });
    handle.addEventListener("keydown", event => {
      if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey || drag) return;
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      render();
      if (adjust(layout, layout.open.indexOf(pane) - 1, event.key === "ArrowUp" ? -keyboardStep : keyboardStep)) {
        saveWeights();
      }
    });
  }

  const resize = new ResizeObserver(render);
  resize.observe(container);
  const visibility = new MutationObserver(render);
  for (const { element, header, toggle } of panes) {
    resize.observe(element);
    visibility.observe(element, {
      attributes: true, attributeFilter: ["hidden"], childList: !header,
    });
    if (header) resize.observe(header);
    if (toggle) visibility.observe(toggle, { attributes: true, attributeFilter: ["aria-expanded"] });
  }
  render();
}

// Snapshot only across a synchronous repaint. A later frame could undo a
// newer wheel gesture. Agent rows are reused by tab ID, even after a rename.
export function rememberWorkspacePosition(list, foldingAll = false) {
  const before = list.scrollTop;
  if (before <= 0) return;
  const start = list.getBoundingClientRect().top + list.clientTop;
  const end = start + list.clientHeight;
  const anchors = [];
  for (const row of list.querySelectorAll(".workspace-title, .agent-row, .external-activity")) {
    const box = row.getBoundingClientRect();
    if (!box.height || box.bottom <= start) continue;
    if (foldingAll && !anchors.length) {
      // The topmost agent may disappear along with every other visible row.
      const title = row.closest("li")?.querySelector(".workspace-title");
      if (title && title !== row) anchors.push({row: title, offset: 0});
    }
    anchors.push({row, offset:box.top - start});
    if (box.bottom >= end) break;
  }
  return () => {
    const origin = list.getBoundingClientRect().top + list.clientTop;
    let target = before;
    for (const {row, offset} of anchors) {
      const box = row.getBoundingClientRect();
      if (!box.height) continue;
      target = list.scrollTop + (box.top - origin - offset);
      break;
    }
    const top = Math.max(0, Math.min(target, list.scrollHeight - list.clientHeight));
    if (top !== list.scrollTop) list.scrollTop = top;
  };
}

// A direct jump has one destination. Never scroll an ancestor of the list.
export function revealWorkspaceTarget(list, title, agent) {
  const row = agent?.getBoundingClientRect();
  const target = row?.height ? row : title.getBoundingClientRect();
  if (!target.height) return;
  const top = list.getBoundingClientRect().top + list.clientTop;
  const bottom = top + list.clientHeight;
  if (target.top < top && target.bottom > bottom) return;
  if (target.top < top) list.scrollTop += target.top - top;
  else if (target.bottom > bottom) list.scrollTop += target.bottom - bottom;
}
