import { bindMessage } from "./i18n.js";

const minimumListHeight = 48;
const keyboardStep = 16;

export function sidebarWidth(windowWidth, preferred = Math.min(226, windowWidth * 0.22)) {
  const min = 164;
  const max = Math.max(min, Math.min(Math.floor(windowWidth / 2), windowWidth - 320));
  return { min, max, current: Math.round(Math.max(min, Math.min(max, preferred))) };
}

export function setupSidebarWidth(layout, handle) {
  let preferred;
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
    if (next === width().current) return;
    preferred = next;
    render();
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
    }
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
    adjust(width().current + (event.key === "ArrowLeft" ? -keyboardStep : keyboardStep));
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

export function setupSidebarLayout(container) {
  const panes = Array.from(container.querySelectorAll("[data-sidebar-pane]"), element => ({
    element,
    header: element.querySelector(":scope > [aria-expanded]"),
    handle: element.previousElementSibling,
    weight: Number(element.dataset.sidebarPane),
  }));
  let layout;
  let drag;

  function render() {
    const visible = panes.filter(({ element }) => element.getClientRects().length);
    const open = visible.filter(({ header }) => header?.getAttribute("aria-expanded") !== "false");
    const boundaries = new Set(open.slice(1).map(({ handle }) => handle));
    for (const pane of panes) {
      if (pane.handle) pane.handle.hidden = !boundaries.has(pane.handle);
    }

    const fixedHeight = visible.filter(pane => !open.includes(pane))
      .reduce((sum, pane) => sum + pane.element.offsetHeight, 0);
    const dividerHeight = [...boundaries].reduce((sum, handle) => sum + handle.offsetHeight, 0);
    const available = Math.max(0, container.clientHeight - fixedHeight - dividerHeight);
    const headers = open.map(({ header }) => (header ? header.offsetHeight + 1 : 0));
    const minimums = headers.map(height => height + minimumListHeight);
    const heights = paneHeights(available, open.map(({ weight }) => weight), minimums, headers);
    // At the minimum window height, prioritize the headings when room is tight.
    const limits = minimums.map((minimum, index) => Math.min(minimum, heights[index]));
    if (drag && (drag.available !== available || drag.open.length !== open.length ||
        drag.open.some((pane, index) => pane !== open[index]))) {
      finishDrag();
    }
    layout = { open, available, minimums: limits, heights };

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
      handle.setAttribute("aria-valuemin", limits[index - 1]);
      handle.setAttribute("aria-valuemax", heights[index - 1] + heights[index] - limits[index]);
      handle.setAttribute("aria-valuenow", heights[index - 1]);
    });
  }

  function adjust(start, upper, delta) {
    if (upper < 0 || start.open.length < 2) return;
    const next = moveBoundary(start.heights, start.minimums, upper, delta);
    if (next[upper] === start.heights[upper] && (!drag || !drag.moved)) return;
    if (drag) drag.moved = true;
    const totalExtra = next.reduce((sum, height, index) => sum + height - start.minimums[index], 0);
    if (totalExtra <= 0) return;
    const totalWeight = start.open.reduce((sum, pane) => sum + pane.weight, 0) || start.open.length;
    start.open.forEach((pane, index) => {
      pane.weight = totalWeight * (next[index] - start.minimums[index]) / totalExtra;
    });
    render();
  }

  function finishDrag(cancel = false) {
    if (!drag) return;
    const { handle, pointerId, open, weights } = drag;
    drag = undefined;
    if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId);
    if (cancel) {
      open.forEach((pane, index) => { pane.weight = weights[index]; });
      render();
    }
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
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      render();
      adjust(layout, layout.open.indexOf(pane) - 1, event.key === "ArrowUp" ? -keyboardStep : keyboardStep);
    });
  }

  new ResizeObserver(render).observe(container);
  const visibility = new MutationObserver(render);
  for (const { element, header } of panes) {
    visibility.observe(element, {
      attributes: true, attributeFilter: ["hidden"], childList: !header,
    });
    if (header) visibility.observe(header, { attributes: true, attributeFilter: ["aria-expanded"] });
  }
  render();
}
