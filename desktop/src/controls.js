import { bindText } from "./i18n.js";

const icons = {
  add: "+", close: "×", refresh: "↻", more: "⋯", terminal: "›_", codex: "",
  editor: "✎", skills: "◇", plugins: "", recent: "◷", folder: "",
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

export function installIconHints() {
  const tip = document.createElement("div");
  tip.className = "icon-hint";
  tip.hidden = true;
  tip.setAttribute("aria-hidden", "true");
  document.body.append(tip);
  let button;
  let title;
  function hide() {
    if (button && title) button.title = title;
    button = undefined;
    tip.hidden = true;
  }
  function show(event) {
    const target = event.target.closest?.(".icon-only");
    if (!target || active || (event.type === "focusin" && !target.matches(":focus-visible"))) return;
    if (button === target) return;
    hide();
    button = target;
    title = button.title;
    button.removeAttribute("title");
    tip.textContent = title || button.getAttribute("aria-label");
    tip.hidden = false;
    const rect = target.getBoundingClientRect();
    const x = Math.max(6, Math.min(rect.left, innerWidth - tip.offsetWidth - 6));
    const below = rect.bottom + 5;
    const y = below + tip.offsetHeight < innerHeight ? below : rect.top - tip.offsetHeight - 5;
    tip.style.inset = `${Math.max(6, y)}px auto auto ${x}px`;
  }
  document.addEventListener("pointerover", show);
  document.addEventListener("focusin", show);
  document.addEventListener("pointerout", (event) => {
    if (button?.contains(event.target) && !button.contains(event.relatedTarget)) hide();
  });
  document.addEventListener("focusout", (event) => {
    if (button?.contains(event.target)) hide();
  });
  document.addEventListener("pointerdown", hide);
  document.addEventListener("scroll", hide, true);
  window.addEventListener("resize", hide);
}

let active;
export function closeActionMenu() {
  active?.hidePopover();
}

export function createActionMenu(label, { icon, name } = {}) {
  const container = document.createElement("div");
  container.className = "action-control";
  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.className = "action-trigger";
  if (icon) decorateButton(trigger, icon, name || label);
  else bindText(trigger, label);
  trigger.setAttribute("aria-expanded", "false");

  const popover = document.createElement("div");
  popover.className = "action-popover";
  popover.setAttribute("popover", "auto");
  popover.setAttribute("role", "group");
  bindText(popover, name || label, "aria-label");
  container.append(trigger, popover);

  function position() {
    const anchor = trigger.getBoundingClientRect();
    const { width, height } = popover.getBoundingClientRect();
    const padding = 8;
    const x = Math.max(padding, Math.min(anchor.right - width, innerWidth - width - padding));
    const below = anchor.bottom + 5;
    const y = below + height <= innerHeight - padding ? below
      : Math.max(padding, anchor.top - height - 5);
    popover.style.left = `${x}px`;
    popover.style.top = `${y}px`;
  }

  popover.addEventListener("beforetoggle", (event) => {
    const open = event.newState === "open";
    trigger.setAttribute("aria-expanded", String(open));
    if (open) {
      active = popover;
      window.addEventListener("resize", position);
      document.addEventListener("scroll", position, true);
    } else {
      window.removeEventListener("resize", position);
      document.removeEventListener("scroll", position, true);
      if (active === popover) active = undefined;
    }
  });
  trigger.addEventListener("click", () => {
    if (trigger.disabled) return;
    if (popover.matches(":popover-open")) {
      popover.hidePopover();
      trigger.focus();
      return;
    }
    closeActionMenu();
    popover.showPopover({ source: trigger });
    position();
    popover.querySelector("button:not(:disabled)")?.focus();
  });
  popover.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    popover.hidePopover();
    trigger.focus();
  });
  popover.addEventListener("click", (event) => {
    if (!event.target.closest("button:not(:disabled)")) return;
    popover.hidePopover();
    trigger.focus();
  }, true);
  return { container, trigger, popover };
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
