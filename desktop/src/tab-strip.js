export function bindMiddleClickClose(row, onClose) {
  let pressed = false;
  row.addEventListener("mousedown", event => {
    pressed = event.button === 1;
    if (pressed) event.preventDefault();
  });
  const close = event => {
    if (event.button !== 1) return;
    event.preventDefault();
    onClose();
  };
  if ("onauxclick" in row) {
    row.addEventListener("auxclick", close);
    return;
  }
  // Older WebKit versions need a press and release inside the same tab.
  row.addEventListener("mouseleave", () => { pressed = false; });
  row.addEventListener("mouseup", event => {
    if (pressed) close(event);
    pressed = false;
  });
}

export function bindNewTerminalGesture(bar, tabs, gap, getWorkspace, newTerminal) {
  bar.addEventListener("dblclick", event => {
    if (event.button !== 0 || (event.target !== tabs && event.target !== gap)) return;
    const workspace = getWorkspace();
    if (workspace) void newTerminal(workspace);
  });
}

export function bindPaneZoom(tab, toggle) {
  tab.addEventListener("dblclick", event => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    toggle();
  });
}

function savedFile(item) {
  return (item.kind === "editor" || item.kind === "viewer") &&
    !item.pinned && !item.dirty() && !item.busy();
}

export function otherSavedFiles(pane, keep) {
  if (!pane.items.includes(keep)) return [];
  return pane.items.filter(item => item !== keep && savedFile(item));
}

export async function closeSavedFiles(pane, keep, targets, close) {
  // Never add a new tab to an already displayed menu's set of candidates.
  for (const item of targets) {
    if (!pane.items.includes(keep)) break;
    if (item === keep || !pane.items.includes(item) || !savedFile(item)) continue;
    item.lockPath(true);
    try {
      await close(item);
    } finally {
      if (pane.items.includes(item)) item.lockPath(false);
    }
  }
}
