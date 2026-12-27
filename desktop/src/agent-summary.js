import { agentBuckets, agentChoice } from "./agent-state.js";
import { activateOnEnter, decorateButton, describeButton, fileTool } from "./controls.js";
import { t } from "./i18n.js";

export function createAgentPicker(dialog, isOpen, select) {
  const heading = dialog.querySelector("strong");
  const list = dialog.querySelector("div");
  const close = decorateButton(dialog.querySelector("button"), "close", () => t("ui.cancel"));
  close.onclick = () => dialog.close();
  let choices = [];

  function refresh() {
    if (!dialog.open) return;
    // Never replace a stale row under a click or implicitly open the last survivor.
    for (const {button, valid} of choices) {
      if (!valid()) button.disabled = true;
    }
    if (choices.every(choice => choice.button.disabled)) dialog.close();
  }

  dialog.onclose = () => {
    if (!dialog.open) {
      choices = [];
      list.replaceChildren();
    }
  };
  dialog.onkeydown = event => {
    if (event.isComposing || event.keyCode === 229 || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    const rows = choices.map(c => c.button).filter(button => !button.disabled);
    const i = rows.indexOf(document.activeElement);
    rows[(i + (event.key === "ArrowUp" ? -1 : 1) + rows.length) % rows.length]?.focus();
  };

  function open(workspace, kind, title) {
    const items = agentBuckets(workspace.items)[kind];
    if (!isOpen(workspace) || !items.length) return;
    if (items.length === 1) return select(workspace, items[0]);
    heading.textContent = title;
    list.replaceChildren();
    choices = items.map(item => {
      const current = agentChoice(item, kind);
      const valid = () => isOpen(workspace) && current(workspace.items);
      const button = document.createElement("button");
      const label = document.createElement("strong");
      const details = document.createElement("small");
      label.textContent = item.name();
      const reason = item.agentStatus.reason;
      details.textContent = [item.agent.name, t("ui.terminal") + " " + item.number,
        reason && t("ui.agent_" + reason)].filter(Boolean).join(" · ");
      button.append(label, details);
      button.onkeydown = activateOnEnter;
      button.onclick = () => {
        if (!dialog.open || !valid()) return refresh();
        dialog.close();
        select(workspace, item);
      };
      list.append(button);
      return {button, valid};
    });
    dialog.showModal();
    choices[0].button.focus();
  }
  return { open, refresh };
}

export function createAgentSummary(workspace, picker, allowed) {
  const strip = document.createElement("div");
  strip.className = "agent-counts";
  strip.hidden = true;
  workspace.agents.before(strip);
  const buttons = ["working", "blocked", "done"].map(kind => {
    const button = document.createElement("button");
    const count = document.createElement("span");
    fileTool(button, kind, "");
    button.append(count);
    button.onkeydown = activateOnEnter;
    button.onclick = () => {
      if (allowed()) picker.open(workspace, kind, button.getAttribute("aria-label"));
    };
    strip.append(button);
    return {kind, button, count};
  });
  return groups => {
    for (const {kind, button, count} of buttons) {
      const total = groups[kind].length;
      if (!total && document.activeElement === button) workspace.button.focus({preventScroll:true});
      button.hidden = !total;
      if (!total) continue;
      count.textContent = String(total);
      const state = t(kind === "done" ? "ui.agent_unread" : "ui.agent_" + kind);
      describeButton(button, t("ui.agent_counts", {state, count:total, path:workspace.path}));
      if (total > 1) button.setAttribute("aria-haspopup", "dialog");
      else button.removeAttribute("aria-haspopup");
    }
    strip.hidden = buttons.every(({button}) => button.hidden);
  };
}
