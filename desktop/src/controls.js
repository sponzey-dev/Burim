import { bindText, t } from "./i18n.js";

const fileIcons = {
  pin: "M8 3h8v2l-1 1v5l3 3v1H6v-1l3-3V6L8 5ZM12 15v6",
  working: "M8 4a9 9 0 1 1-4 4M4 4v5h5M12 8v5l3 2",
  blocked: "M3 4h18v13H11l-5 4v-4H3ZM12 7v4m0 3v.1",
  done: "M21 12a9 9 0 1 1-9-9 9 9 0 0 1 9 9ZM8 12l3 3 5-6",
  filter: "M3 4H21L14 12V18L10 20V12Z",
  up: "M5 15L12 8L19 15",
  down: "M5 9L12 16L19 9",
  foldAgents: "M6 4L12 10L18 4M6 20L12 14L18 20",
  restoreAgents: "M6 9L12 3L18 9M6 15L12 21L18 15",
  previousFile: "M8 7L3 12L8 17M3 12H15M10 8V3H16L21 8V21H10V16M16 3V8H21",
  nextFile: "M16 7L21 12L16 17M21 12H9M14 8L9 3H3V21H14V16M9 3V8H14",
  auto: "M3 8V4H7M17 4H21V8M21 16V20H17M7 20H3V16M8 17L12 7L16 17M10 14H14",
  unified: "M3 4H21V20H3ZM7 9H17M7 15H17",
  split: "M3 4H21V20H3ZM12 4V20",
  file: "M13 21H4V3H13L19 9V12M13 3V9H19M15 17H23M19 13V21",
  folder: "M12 20H2V5H10L12 8H22V12M15 17H23M19 13V21",
  refresh: "M20 4V10H14M20 10A8.5 8.5 0 1 0 20 15",
  collapse: "M4 16V4H16M8 8H21V21H8ZM11 14.5H18",
  search: "M17 10A7 7 0 1 1 3 10A7 7 0 1 1 17 10M15 15L21 21",
  branch: "M6 3V15M9 18A3 3 0 1 1 3 18A3 3 0 1 1 9 18M21 6A3 3 0 1 1 15 6A3 3 0 1 1 21 6M18 9C18 16 9 12 8 16",
  start: "M7 4 20 12 7 20Z",
  finish: "M5 5H19V19H5Z",
  pending: "M6 3H18M6 21H18M7 3V7L17 17V21M17 3V7L7 17V21",
  diff: "M8 17H4V3H14V6M9 7H20V21H9ZM12 12H17M14.5 9.5V14.5M12 17H17",
  history: "M3 5V10H8M3 10A9 9 0 1 1 4 16M12 7V12L16 14",
};

// Activate once, including in WebKit when Return would otherwise reach the PTY.
export function activateOnEnter(event) {
  if (event.key !== "Enter" || event.isComposing || event.keyCode === 229 ||
      event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
  event.preventDefault();
  event.stopPropagation();
  if (!event.repeat) event.currentTarget.click();
}

export function addDocumentRefresh(toolbar, refresh) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "document-refresh";
  fileTool(button, "refresh", () => t("editor.refresh_document"));
  button.onclick = () => refresh();
  button.onkeydown = activateOnEnter;
  toolbar.append(button);
}

export function fileTool(button, icon, label) {
  if (button.dataset.icon === icon) return;
  button.dataset.icon = icon;
  button.classList.add("icon-only", "file-tool");
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", fileIcons[icon]);
  svg.append(path);
  button.replaceChildren(svg);
  describeButton(button, label);
}

const icons = {
  split: "◫", zoom: "⛶", restore: "❐", balance: "⊞",
  add: "+", close: "×", refresh: "↻", more: "⋯", terminal: "›_", codex: "",
  git: "±", review: "±", viewer: "▧", editor: "✎", skills: "◇", plugins: "", recent: "◷", folder: "", update: "↑", search: "",
};

export function decorateButton(button, icon, label, shortcut = "") {
  const symbol = document.createElement("span");
  symbol.className = `control-symbol symbol-${icon}`;
  symbol.setAttribute("aria-hidden", "true");
  symbol.textContent = icons[icon];
  button.classList.add("with-icon");
  if (label) {
    button.classList.add("icon-only");
    describeButton(button, label, shortcut);
    button.replaceChildren(symbol);
  } else {
    button.prepend(symbol);
  }
  return button;
}

export function describeButton(button, label, shortcut = "") {
  const title = (text) => shortcut ? `${text} (${shortcut})` : text;
  if (typeof label === "function") {
    bindText(button, label, "aria-label");
    bindText(button, () => title(label()), "title");
  } else {
    button.setAttribute("aria-label", label);
    button.title = title(label);
  }
}

export function visibleFileTools(available, size, count) {
  const slots = Math.floor(available / size);
  return slots >= count ? count : Math.max(0, slots - 1);
}

// Move the original buttons so shortcuts, pressed state and focus targets stay unique.
export function fitFileTools(title, pinned, tools, more) {
  const buttons = [...tools.children];
  const menu = createActionMenu(more, { icon: "more" });
  // WebKit restores focus on close. Restoring an old tree row would reselect it.
  menu.trigger.addEventListener("click", () => menu.trigger.focus(), true);
  const group = document.createElement("div");
  group.className = "action-group";
  menu.popover.append(group);
  tools.append(menu.container);
  const header = title.parentElement;
  const label = title.firstElementChild;
  function arrange() {
    if (!pinned.offsetWidth) return;
    const titleWidth = Math.ceil(label.getBoundingClientRect().width);
    const available = header.clientWidth - pinned.offsetWidth - titleWidth;
    const count = buttons.filter(button => !button.hidden).length;
    const limit = visibleFileTools(available, pinned.firstChild.offsetWidth, count);
    const focus = document.activeElement;
    let inlineNext = menu.container;
    let menuNext = null;
    for (let index = buttons.length - 1; index >= 0; index--) {
      const button = buttons[index];
      const inline = index < limit || button.hidden;
      button.classList.toggle("icon-only", inline);
      const parent = inline ? tools : group;
      const next = inline ? inlineNext : menuNext;
      if (button.parentNode !== parent) parent.insertBefore(button, next);
      if (inline) inlineNext = button;
      else menuNext = button;
    }
    menu.container.hidden = limit === count;
    if (menu.container.hidden && menu.popover.matches(":popover-open")) menu.popover.hidePopover();
    if (menu.container.hidden && focus === menu.trigger) buttons.find(b => !b.hidden)?.focus();
    else if (buttons.includes(focus) && focus !== document.activeElement) {
      (focus.getClientRects().length ? focus : menu.trigger).focus();
    }
  }
  const observer = new ResizeObserver(arrange);
  observer.observe(header);
  observer.observe(pinned);
  document.addEventListener("burim-language-changed", arrange);
  const visibility = new MutationObserver(arrange);
  for (const button of buttons) visibility.observe(button, {attributes:true, attributeFilter:["hidden"]});
}

export function installIconHints() {
  const tip = document.createElement("div");
  tip.className = "icon-hint";
  tip.hidden = true;
  tip.setAttribute("aria-hidden", "true");
  document.body.append(tip);
  let button;
  let title;
  function hide() {
    if (button && title && !button.title) button.title = title;
    button = undefined;
    tip.hidden = true;
  }
  function show(event) {
    const target = event.target.closest?.(".icon-only, [data-sidebar-hint]");
    if (event.type === "focusin" && target !== button) hide();
    if (!target || active || event.buttons || (event.type === "focusin" && !target.matches(":focus-visible"))) return;
    if (button === target) return;
    hide();
    button = target;
    title = button.title;
    button.removeAttribute("title");
    tip.classList.toggle("sidebar-hint", Boolean(button.dataset.sidebarHint));
    tip.textContent = button.dataset.sidebarHint || title || button.getAttribute("aria-label");
    tip.hidden = false;
    const rect = target.getBoundingClientRect();
    const right = rect.right + 6;
    if (button.dataset.sidebarHint && right + tip.offsetWidth <= innerWidth - 6) {
      const y = Math.max(6, Math.min(rect.top, innerHeight - tip.offsetHeight - 6));
      tip.style.inset = `${y}px auto auto ${right}px`;
      return;
    }
    const x = Math.max(6, Math.min(rect.left, innerWidth - tip.offsetWidth - 6));
    const below = rect.bottom + 5;
    const y = below + tip.offsetHeight < innerHeight ? below : rect.top - tip.offsetHeight - 5;
    tip.style.inset = `${Math.max(6, y)}px auto auto ${x}px`;
  }
  document.addEventListener("burim-language-changed", hide);
  document.addEventListener("pointerover", show);
  document.addEventListener("focusin", show);
  document.addEventListener("pointerout", (event) => {
    if (button?.contains(event.target) && !button.contains(event.relatedTarget)) hide();
  });
  document.addEventListener("focusout", (event) => {
    if (button?.contains(event.target)) hide();
  });
  document.addEventListener("pointerdown", hide);
  document.addEventListener("contextmenu", hide);
  document.addEventListener("beforetoggle", event => {
    if (event.newState === "open") hide();
  }, true);
  document.addEventListener("dragstart", hide);
  window.addEventListener("blur", hide);
  window.addEventListener("keydown", event => {
    if (!button?.dataset.sidebarHint || event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    hide();
  }, true);
  document.addEventListener("scroll", hide, true);
  window.addEventListener("resize", hide);
  return {
    refresh() {
      if (button?.dataset.sidebarHint && (!button.isConnected || button.closest("[hidden]") ||
          button.dataset.sidebarHint !== tip.textContent)) hide();
    },
  };
}

let active;
export function closeActionMenu() {
  active?.hidePopover();
}

const menuPadding = 8;

// clientX/Y and the fixed popover share viewport coordinates, even inside a scrolled tree.
export function contextMenuOffset(point, size, viewport) {
  const limit = viewport - size - menuPadding;
  if (point <= limit) return Math.max(menuPadding, point);
  if (point - size >= menuPadding) return point - size;
  return Math.max(menuPadding, limit);
}

export function createActionMenu(label, { icon, name, contextTarget, dismissOnOutsidePointerDown = false } = {}) {
  const container = document.createElement("div");
  container.className = "action-control";
  const trigger = contextTarget ?? document.createElement("button");
  if (!contextTarget) {
    trigger.type = "button";
    trigger.className = "action-trigger";
    if (icon) decorateButton(trigger, icon, name || label);
    else bindText(trigger, label);
    trigger.setAttribute("aria-expanded", "false");
    container.append(trigger);
  }

  const popover = document.createElement("div");
  popover.className = "action-popover";
  popover.setAttribute("popover", dismissOnOutsidePointerDown ? "manual" : "auto");
  popover.setAttribute("role", "group");
  bindText(popover, name || label, "aria-label");
  container.append(popover);
  const escapeTarget = dismissOnOutsidePointerDown ? document : popover;
  let pointer;

  function position() {
    const { width, height } = popover.getBoundingClientRect();
    if (pointer) {
      popover.style.left = `${contextMenuOffset(pointer.x, width, innerWidth)}px`;
      popover.style.top = `${contextMenuOffset(pointer.y, height, innerHeight)}px`;
      return;
    }
    const anchor = trigger.getBoundingClientRect();
    const padding = menuPadding;
    const x = Math.max(padding, Math.min(anchor.right - width, innerWidth - width - padding));
    const below = anchor.bottom + 5;
    const y = below + height <= innerHeight - padding ? below
      : Math.max(padding, anchor.top - height - 5);
    popover.style.left = `${x}px`;
    popover.style.top = `${y}px`;
  }

  function dismissOutside(event) {
    if (!container.contains(event.target)) popover.hidePopover();
  }

  function dismissWithEscape(event) {
    if (event.key !== "Escape" || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    const restoreFocus = popover.contains(event.target);
    popover.hidePopover();
    if (restoreFocus) trigger.focus();
  }

  function open(event) {
    if (trigger.disabled) return;
    pointer = event?.type === "contextmenu" ? { x: event.clientX, y: event.clientY } : undefined;
    if (popover.matches(":popover-open")) return position();
    closeActionMenu();
    popover.showPopover({ source: trigger });
    position();
    popover.querySelector("button:not(:disabled)")?.focus();
  }

  popover.addEventListener("beforetoggle", (event) => {
    const open = event.newState === "open";
    if (!contextTarget) trigger.setAttribute("aria-expanded", String(open));
    if (open) {
      active = popover;
      window.addEventListener("resize", position);
      document.addEventListener("scroll", position, true);
      escapeTarget.addEventListener("keydown", dismissWithEscape, dismissOnOutsidePointerDown);
      // The context menu can open before the button-up event of the same click.
      if (dismissOnOutsidePointerDown) document.addEventListener("pointerdown", dismissOutside, true);
    } else {
      window.removeEventListener("resize", position);
      document.removeEventListener("scroll", position, true);
      escapeTarget.removeEventListener("keydown", dismissWithEscape, dismissOnOutsidePointerDown);
      document.removeEventListener("pointerdown", dismissOutside, true);
      if (active === popover) active = undefined;
    }
  });
  if (!contextTarget) trigger.addEventListener("click", () => {
    if (trigger.disabled) return;
    if (popover.matches(":popover-open")) {
      popover.hidePopover();
      trigger.focus();
      return;
    }
    open();
  });
  popover.addEventListener("click", (event) => {
    if (!event.target.closest("button:not(:disabled)")) return;
    popover.hidePopover();
    trigger.focus();
  }, true);
  return { container, trigger, popover, open };
}

export function addActionGroup(popover, title, ...entries) {
  if (!entries.length) return;
  const group = document.createElement("div");
  group.className = "action-group";
  if (title) {
    const heading = document.createElement("strong");
    bindText(heading, title);
    group.append(heading);
  }
  group.append(...entries);
  popover.append(group);
}
