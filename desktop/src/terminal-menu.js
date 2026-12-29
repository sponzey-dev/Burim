import { activateOnEnter, addActionGroup, createActionMenu } from "./controls.js";
import { bindMessage, t } from "./i18n.js";
import { codexPromptSelection } from "./terminal-prompt.js";

export async function pasteTerminalText(terminal, current, read) {
  if (!current()) return;
  const text = await read();
  if (!text || !current()) return;
  // Without bracketed paste a newline is indistinguishable from pressing Enter.
  if (!terminal.modes.bracketedPasteMode && /[\r\n]/.test(text)) {
    throw { key: "terminal.paste_unsafe" };
  }
  terminal.paste(text);
}

export function bindTerminalMenu(host, terminal, { session, prompt, ime, cut, copy, read, report }) {
  const { textarea } = terminal;
  // WebKit opens the menu on press and would auto-dismiss it on the same release.
  const menu = createActionMenu(() => t("terminal.edit"), {
    contextTarget: textarea, dismissOnOutsidePointerDown: true,
  });
  const { popover } = menu;
  popover.classList.add("terminal-menu");
  host.after(menu.container);
  const buttons = ["tree.cut", "tree.copy", "tree.paste", "ui.select_all"].map((key, i) => {
    const button = document.createElement("button");
    const label = document.createElement("span");
    bindMessage(label, key);
    const shortcut = document.createElement("kbd");
    shortcut.textContent = "⌘" + "XCVA"[i];
    button.type = "button";
    button.onkeydown = activateOnEnter;
    button.append(label, shortcut);
    return button;
  });
  addActionGroup(popover, null, ...buttons);
  popover.onkeydown = event => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    event.stopPropagation();
    const enabled = buttons.filter(b => !b.disabled);
    const step = event.key === "ArrowDown" ? 1 : -1;
    enabled[(enabled.indexOf(document.activeElement) + enabled.length + step) % enabled.length]?.focus();
  };
  popover.addEventListener("toggle", () => {
    if (!popover.matches(":popover-open")) for (const button of buttons) button.onclick = null;
  });

  // Do not let xterm report a secondary press to the CLI or select another word.
  function mouse(event) {
    if (event.button !== 2 && !(event.button === 0 && event.ctrlKey)) return;
    event.preventDefault();
    event.stopPropagation();
  }
  function open(event) {
    event.preventDefault();
    event.stopPropagation();
    if (ime.hasPendingInput()) return;
    if (popover.matches(":popover-open")) popover.hidePopover();
    const run = session();
    if (!run) return;
    terminal.focus();
    const current = () => session() === run && document.activeElement === textarea &&
      document.hasFocus() && !ime.hasPendingInput();
    const output = terminal.hasSelection();
    const edit = run.live && !output;
    const actions = [
      cut.prepare(),
      copy.prepare(),
      edit && (async () => {
        let cancelled = false;
        const cancel = () => { cancelled = true; };
        textarea.addEventListener("blur", cancel);
        const input = terminal.onData(cancel);
        try {
          await pasteTerminalText(terminal, () => !cancelled && current() && run.live, read);
        } catch (error) {
          if (!cancelled && current()) report(error);
        } finally {
          input.dispose();
          textarea.removeEventListener("blur", cancel);
        }
      }),
      edit && prompt.canEdit() && codexPromptSelection(terminal) && (() => prompt.selectAll(false)),
    ];
    buttons.forEach((button, index) => {
      button.disabled = !actions[index];
      // createActionMenu closes the popover and restores textarea focus first.
      button.onclick = () => { if (current()) void actions[index]?.(); };
    });
    menu.open(event);
  }
  for (const type of ["mousedown","mouseup"]) host.addEventListener(type, mouse, true);
  host.addEventListener("contextmenu", open, true);
  return () => {
    for (const type of ["mousedown","mouseup"]) host.removeEventListener(type, mouse, true);
    host.removeEventListener("contextmenu", open, true);
    if (popover.matches(":popover-open")) popover.hidePopover();
    menu.container.remove();
  };
}
