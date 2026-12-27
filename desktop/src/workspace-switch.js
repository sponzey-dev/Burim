import { activateOnEnter, decorateButton, fileTool } from "./controls.js";
import { t } from "./i18n.js";

const searchKey = text => text.normalize("NFC").toLowerCase();

export function matchWorkspaces(workspaces, input) {
  const query = searchKey(input.trim());
  return workspaces.filter(w => !query || searchKey(w.name).includes(query) || searchKey(w.path).includes(query))
    .sort((a,b) => Number(!!b.searchPinned) - Number(!!a.searchPinned) ||
      (b.lastVisit ?? 0) - (a.lastVisit ?? 0));
}

export function bindWorkspaceSwitch(trigger, dialog, ordered, allowed, select) {
  const input = dialog.querySelector("input");
  const list = dialog.querySelector("ul");
  const status = dialog.querySelector("[role=status]");
  const close = decorateButton(dialog.querySelector("button"), "close", () => t("ui.cancel"));
  let origin, composing, index, matches;

  function cancel() {
    if (composing) return;
    dialog.close();
    if (origin?.isConnected) origin.focus({preventScroll:true});
  }
  function choose(workspace) {
    if (!dialog.open || composing || !workspace) return;
    if (!ordered().includes(workspace)) return cancel();
    dialog.close();
    select(workspace);
  }
  function highlight(next) {
    list.children[index]?.removeAttribute("data-selected");
    index = next;
    const row = list.children[index];
    if (row) {
      row.setAttribute("data-selected", "");
      row.scrollIntoView({block:"nearest"});
      status.textContent = matches[index].path;
    } else status.textContent = t("workspace_search.empty");
    status.classList.toggle("visually-hidden", Boolean(row));
  }

  function render(keep) {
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

  input.oncompositionstart = () => { composing = true; };
  input.oncompositionend = () => { composing = false; render(); };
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
      highlight((index + (event.key === "ArrowDown" ? 1 : -1) + matches.length) % matches.length);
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
    render();
  };
}
